//! Running a feature: check who asks and that it may run ([`prepare`]), send it through the
//! gateway (in the background for the UI, [`start`]; to the end for scheduled runs and evals,
//! [`run_now`]), following any read tools the model calls first ([`follow_tools`], Ask Hearth),
//! then turn the checked answer into pending drafts ([`finish`]).

use std::collections::BTreeSet;
use std::time::Instant;

use hearth_core::ai::cache;
use hearth_core::ai::features::FeatureRef;
use hearth_core::ai::gateway::{self, AiCall, AiResult, OutputSpec, PromptInput};
use hearth_core::ai::policy::{self, Denial, Requester};
use hearth_core::ai::pseudo::leftover_label;
use hearth_core::ai::runs::RunSink;
use hearth_core::ai::speech::run::NOT_SET_UP;
use hearth_core::ai::speech::{Heard, SttCall};
use hearth_core::ai::types::{Message, Part, Role};
use hearth_core::ai::{DataClass, sensitive};
use hearth_core::auth::Actor;
use hearth_core::{CoreError, CoreResult, drafts};
use serde_json::{Map, Value, json};

use super::{AiFeature, Context, SpeechAudio, audience_allows, evidence, lookup, tools};
use crate::Ctx;
use crate::commands::proposals::{self, INBOX, Origin, Proposal};

/// A feature ready to send: its call and the context its answer is mapped with.
pub struct Prepared {
    pub feature: &'static dyn AiFeature,
    /// `None` when a recording must be heard first (the prompt needs the words), or when the
    /// feature asks no model (its answer is the speech engine's alone).
    pub call: Option<AiCall>,
    pub context: Context,
    /// The recording to hear first, taken out of the context (it is never kept with it).
    pub audio: Option<SpeechAudio>,
}

/// Everything checked before a model is called, in this order: a known feature, the audience
/// (before anything is read), a shipped template (an engine-only feature needs none), the feature
/// switched on (a refusal is logged), then the context, which is never D3, and, for a recording, a
/// speech engine that can hear it (a refusal is logged). `deadline`: `None` for UI runs (Stop
/// cancels them).
pub async fn prepare(ctx: &Ctx, key: &str, input: Value, deadline: Option<Instant>) -> CoreResult<Prepared> {
    let f = lookup(key).ok_or_else(|| CoreError::invalid("feature", "Unknown AI feature"))?;
    let spec = f.spec();
    let actor = ctx.actor()?.clone();
    audience_allows(&actor, spec)?;
    if f.asks_model() && ctx.app.ai.prompt_tag(f.template()).is_none() {
        return Err(CoreError::invalid("feature", "This AI feature isn't available yet"));
    }
    let setting = policy::load_setting(ctx.pool(), &actor.household_id, spec.key).await?;
    let who = Requester::User(actor.clone()).log_actor();
    if !setting.enabled {
        ctx.app.ai.record_refusal(&actor.household_id, who, spec.key, spec.class, Denial::FeatureOff.outcome()).await?;
        return Err(Denial::FeatureOff.into_core(&gateway::label(&FeatureRef::Spec(spec))));
    }
    let mut context = f.context(ctx, input).await?;
    if context.class == DataClass::D3 {
        return Err(CoreError::Internal("AI features never send sensitive notes".into()));
    }
    if !context.images.is_empty() && !spec.needs.contains(&hearth_core::ai::Cap::Images) {
        return Err(CoreError::Internal("Only a feature that needs images may send photos".into()));
    }
    if context.audio.is_some() && !f.listens() {
        return Err(CoreError::Internal("Only a feature that listens may send a recording".into()));
    }
    if context.audio.is_none() && !f.asks_model() {
        return Err(CoreError::Internal("A feature that asks no model needs a recording".into()));
    }
    // A run that can only fail is never started (the gateway checks again, after its policy).
    if context.audio.is_some() && ctx.app.ai.speech().stt_for(ctx.pool(), &actor.household_id).await.is_none() {
        let class = context.class.max(spec.class);
        ctx.app.ai.record_refusal(&actor.household_id, who, spec.key, class, "denied_no_speech").await?;
        return Err(CoreError::Unavailable(NOT_SET_UP.into()));
    }
    // The photos and the recording go with the call only; the context kept for the answer holds
    // neither.
    let images = std::mem::take(&mut context.images);
    let audio = context.audio.take();
    let call = (audio.is_none() && f.asks_model()).then(|| call_for(f, &actor, &context, images, deadline));
    Ok(Prepared { feature: f, call, context, audio })
}

/// The model call for a feature's prompt (built after hearing, for a speech feature).
fn call_for(
    f: &'static dyn AiFeature,
    actor: &Actor,
    context: &Context,
    images: Vec<Part>,
    deadline: Option<Instant>,
) -> AiCall {
    AiCall {
        requester: Requester::User(actor.clone()),
        feature: FeatureRef::Spec(f.spec()),
        class: context.class,
        subjects: context.subjects.clone(),
        prompt: PromptInput::Template {
            feature: f.template().into(),
            input: context.prompt.clone(),
            images,
            turns: vec![],
        },
        // The template decides the output schema, fallback and length.
        output: OutputSpec::Text,
        tools: tools::specs(f.tools()),
        max_tokens: 0,
        deadline,
        allow_probe: true,
        // Every feature answers in JSON, which never streams (ADR-114).
        stream: false,
        restore: true,
    }
}

/// What an engine-only feature's run answers: the words heard, as a model's output would be.
fn engine_result(h: Heard) -> AiResult {
    AiResult {
        output: json!({ "text": h.transcript.text }),
        tool_calls: vec![],
        provenance: h.provenance,
        cached: false,
        repaired: false,
        log_id: None,
    }
}

/// Hear the recording on this machine (the gateway's policy, the engine and one AI log row, on the
/// run's sink so Stop cancels it), then hand the words to the feature. `Some`: the feature asks no
/// model, and this is its answer.
async fn hear(
    ctx: &Ctx,
    f: &'static dyn AiFeature,
    c: &mut Context,
    audio: SpeechAudio,
    sink: Option<&RunSink>,
) -> CoreResult<Option<AiResult>> {
    let call = SttCall {
        requester: Requester::User(ctx.actor()?.clone()),
        feature: f.spec(),
        class: c.class,
        subjects: c.subjects.clone(),
        audio: audio.pcm,
        options: audio.options,
        deadline: None,
    };
    let heard = ctx.app.ai.transcribe(call, sink).await?;
    f.heard(c, &heard)?;
    Ok((!f.asks_model()).then(|| engine_result(heard)))
}

/// `ai.run`: start a feature in the background; the UI follows it with `ai.run.poll`. Errors
/// found before the model is called come back from here, not through the run.
pub async fn start(ctx: Ctx, key: &str, input: Value) -> CoreResult<String> {
    let Prepared { feature, call, mut context, audio } = prepare(&ctx, key, input, None).await?;
    let gw = ctx.app.ai.clone();
    if let Some(call) = call {
        // Tool turns resend the call, so a feature with tools keeps a copy.
        let again = (!feature.tools().is_empty()).then(|| call.clone());
        return gw.start_with_sink(call, move |res, sink| async move {
            let res = follow_tools(&ctx, feature, &mut context, Some(&sink), again, res).await?;
            finish(&ctx, feature, &context, res).await
        });
    }
    // A speech feature: hear first, then (if it asks one) the model, all in one run.
    let actor = ctx.actor()?.clone();
    gw.start_task(&actor, move |sink| async move {
        if let Some(a) = audio
            && let Some(res) = hear(&ctx, feature, &mut context, a, Some(&sink)).await?
        {
            return finish(&ctx, feature, &context, res).await;
        }
        let call = call_for(feature, ctx.actor()?, &context, vec![], None);
        let again = (!feature.tools().is_empty()).then(|| call.clone());
        let res = ctx.app.ai.call(call, Some(&sink)).await?;
        let res = follow_tools(&ctx, feature, &mut context, Some(&sink), again, res).await?;
        finish(&ctx, feature, &context, res).await
    })
}

/// Run a feature to the end, with the gateway's usual timeout (scheduled runs and evals). A
/// recording is heard only in a run the UI follows (`start`): evals use typed words.
pub async fn run_now(ctx: &Ctx, key: &str, input: Value) -> CoreResult<Value> {
    let deadline = Some(Instant::now() + gateway::DEFAULT_TIMEOUT);
    let Prepared { feature, call, mut context, .. } = prepare(ctx, key, input, deadline).await?;
    let Some(call) = call else {
        return Err(CoreError::Internal("A recording is heard only in a run the UI follows".into()));
    };
    let again = (!feature.tools().is_empty()).then(|| call.clone());
    let res = ctx.app.ai.call(call, None).await?;
    let res = follow_tools(ctx, feature, &mut context, None, again, res).await?;
    finish(ctx, feature, &context, res).await
}

/// The model's lookups before it answers: each tool call it makes is run in-process
/// ([`tools::run`]: refs in, refs out), its result (or error) goes back as the next turn, and the
/// model is called again, at most [`tools::MAX_LOOKUPS`] times. Every turn is its own gateway call
/// (policy, masking, the leak scan, the budget and the AI log), on the run's sink so Stop closes
/// it. Tool results join `keep.evidence`, so numbers the answer takes from them are not flagged.
async fn follow_tools(
    ctx: &Ctx,
    f: &dyn AiFeature,
    c: &mut Context,
    sink: Option<&RunSink>,
    call: Option<AiCall>,
    mut res: AiResult,
) -> CoreResult<AiResult> {
    let Some(mut call) = call else { return Ok(res) };
    let mut turns = 0;
    while !res.tool_calls.is_empty() {
        turns += 1;
        if turns > tools::MAX_LOOKUPS {
            return Err(CoreError::Unavailable(format!(
                "{} needed too many lookups. Try a narrower question.",
                gateway::label(&FeatureRef::Spec(f.spec()))
            )));
        }
        let (mut uses, mut results) = (vec![], vec![]);
        for tc in &res.tool_calls {
            // The model's own arguments (refs) go back as it sent them; ids never do.
            let mut input = tc.arguments.clone().filter(|a| !a.is_null()).unwrap_or_else(|| json!({}));
            tools::sweep_ids(&mut input, &c.refs);
            uses.push(Part::ToolUse { id: tc.id.clone(), name: tc.name.clone(), input });
            let (content, is_error) = match tools::run(ctx, f.tools(), &mut c.refs, tc).await {
                Ok(v) => {
                    let text = v.to_string();
                    push_evidence(c, &text);
                    (text, false)
                }
                // The model may correct itself; nothing is stored.
                Err(e) => (tools::error_text(&e, &c.refs), true),
            };
            results.push(Part::ToolResult { id: tc.id.clone(), content, is_error });
        }
        let PromptInput::Template { turns: t, .. } = &mut call.prompt else {
            return Err(CoreError::Internal("Tool turns need a template prompt".into()));
        };
        t.push(Message { role: Role::Assistant, parts: uses });
        t.push(Message { role: Role::User, parts: results });
        res = ctx.app.ai.call(call.clone(), sink).await?;
    }
    Ok(res)
}

/// Add a tool result to `keep.evidence` (the numbers an answer may cite).
fn push_evidence(c: &mut Context, text: &str) {
    if !c.keep.is_object() {
        c.keep = json!({});
    }
    let list = c.keep.as_object_mut().expect("object").entry("evidence").or_insert_with(|| json!([]));
    if !list.is_array() {
        *list = json!([]);
    }
    if let Some(a) = list.as_array_mut() {
        a.push(json!(text));
    }
}

/// Every string in a JSON value.
fn strings(v: &Value) -> Vec<&str> {
    let mut out = vec![];
    fn walk<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
        match v {
            Value::String(s) => out.push(s),
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            Value::Object(m) => m.values().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    walk(v, &mut out);
    out
}

/// What the run returns: a guardian gets the drafts' ids and a summary; anyone else learns only
/// that drafts are waiting in the guardian's inbox.
fn outcome(actor: &Actor, ids: Vec<String>, summary: &str) -> Value {
    if actor.is_guardian() {
        json!({ "draftIds": ids, "status": "pending", "where": INBOX, "summary": summary })
    } else {
        json!({ "status": "pending", "where": INBOX, "count": ids.len() })
    }
}

/// The answer → pending drafts, stored all-or-none. A cacheable feature's cached answer is
/// forgotten when it cannot become drafts (or only came back as plain text), so "Try again" asks
/// the model again.
pub async fn finish(ctx: &Ctx, f: &'static dyn AiFeature, c: &Context, res: AiResult) -> CoreResult<Value> {
    let spec = f.spec();
    let actor = ctx.actor()?.clone();
    let h = actor.household_id.clone();
    let hash = res.provenance.input_hash.clone();
    let label = gateway::label(&FeatureRef::Spec(spec));
    let forget = || async { if spec.cacheable { cache::forget(ctx.pool(), &h, &hash).await } else { Ok(()) } };

    // 1–2. The plain-text fallback is one document; otherwise the feature maps its answer.
    let unstructured = res.output.get("unstructured") == Some(&Value::Bool(true));
    let mapped = if unstructured {
        let text = res.output["text"].as_str().unwrap_or("");
        let extra = match &c.keep["documentExtra"] {
            Value::Object(m) => Value::Object(m.clone()),
            _ => json!({}),
        };
        f.check_plain_text(c, text).map(|()| vec![Proposal::document(f.key(), &label, text, extra)])
    } else {
        f.drafts(ctx, c, &res.output).await
    };
    let mapped = match mapped {
        Ok(list) if list.is_empty() => Err(CoreError::Unavailable("The AI's answer had nothing to propose.".into())),
        Ok(list) => Ok(list),
        Err(CoreError::Invalid { field, message }) => Err(CoreError::Unavailable(format!(
            "The AI's answer couldn't be turned into a draft (output.{field}: {message}). Try again."
        ))),
        Err(e) => Err(e),
    };
    // 3. A refused answer is not kept.
    let mut list = match mapped {
        Ok(list) => list,
        Err(e) => {
            forget().await?;
            return Err(e);
        }
    };

    // 4. Numbers only from what the feature was given.
    let mut codes: Vec<String> = res.provenance.warnings.clone();
    let mut unsourced: Vec<String> = vec![];
    if f.numbers_from_evidence() {
        let mut given = c.prompt.to_string();
        for e in c.keep["evidence"].as_array().into_iter().flatten() {
            given.push('\n');
            given.push_str(&e.as_str().map(String::from).unwrap_or_else(|| e.to_string()));
        }
        for text in strings(&res.output) {
            for n in evidence::unsourced_numbers(text, &given) {
                if !unsourced.contains(&n) {
                    unsourced.push(n);
                }
            }
        }
        if !unsourced.is_empty() {
            codes.push("number_not_in_evidence".into());
        }
    }
    // 5. A placeholder label the model made up names nobody: "Check names".
    if strings(&res.output).into_iter().any(|t| leftover_label(t).is_some()) {
        codes.push("placeholder_name".into());
    }
    // 5b. The asker's own words looked like grades or behavior (D2) or health or learning details
    // (D3): the draft records the class, never the words (ADR-179). Warn-only: what was sent is
    // unchanged. About the request, so it stays on a draft whose answer was dropped.
    let typed = f.typed_fields().iter().filter_map(|k| c.prompt.get(*k).and_then(Value::as_str));
    let classes: BTreeSet<DataClass> = typed.flat_map(sensitive::classes).collect();
    codes.extend(classes.into_iter().filter_map(sensitive::warning_code).map(String::from));
    let n = list.len();
    let group = (n > 1).then(hearth_core::ids::new_id);
    let first_title = list.first().and_then(|p| p.data["title"].as_str()).unwrap_or(&label).to_string();
    for (i, p) in list.iter_mut().enumerate() {
        if !p.meta.is_object() {
            p.meta = json!({});
        }
        let meta: &mut Map<String, Value> = p.meta.as_object_mut().expect("object");
        // A draft whose text is all code's (the mapper dropped the model's words, `answerDropped`)
        // shows none of the answer's numbers or names, so it gets no "Check numbers"/"Check names".
        let dropped = meta.get("answerDropped") == Some(&Value::Bool(true));
        let mut warnings: Vec<String> = meta
            .get("warnings")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|w| w.as_str().map(String::from)).collect())
            .unwrap_or_default();
        for code in &codes {
            let about_the_answer = code == "number_not_in_evidence" || code == "placeholder_name";
            if !warnings.contains(code) && !(dropped && about_the_answer) {
                warnings.push(code.clone());
            }
        }
        if !warnings.is_empty() {
            meta.insert("warnings".into(), json!(warnings));
        }
        if !unsourced.is_empty() && !dropped {
            meta.insert("unsourced".into(), json!(unsourced));
        }
        if unstructured {
            meta.insert("unstructured".into(), json!(true));
        }
        if let Some(g) = &group {
            meta.insert("groupId".into(), json!(g));
            meta.insert("part".into(), json!(i + 1));
            meta.insert("of".into(), json!(n));
            meta.entry("summary").or_insert_with(|| json!(first_title));
        }
    }
    let summary =
        list.first().and_then(|p| p.meta.get("summary").and_then(Value::as_str)).unwrap_or(&first_title).to_string();

    // 6. The same cached answer, mapped to the same drafts: return the ones already waiting.
    if res.cached {
        let stored = drafts::pending_by_hash(ctx.pool(), &h, spec.key, &hash).await?;
        let same = stored.len() == list.len()
            && stored.iter().zip(&list).all(|((_, target, target_id, payload), p)| {
                target.as_deref() == Some(p.target_type)
                    && *target_id == p.target_id
                    && payload["op"] == json!(p.op)
                    && payload["data"] == p.data
            });
        if same {
            return Ok(outcome(&actor, stored.into_iter().map(|s| s.0).collect(), &summary));
        }
    }

    // 7. Store all or none.
    let origin = Origin::Feature { key: spec.key, provenance: res.provenance.clone() };
    let ids = match proposals::store(ctx, origin, list).await {
        Ok(ids) => ids,
        Err(e) => {
            forget().await?;
            return Err(e);
        }
    };
    if unstructured {
        forget().await?;
    }
    // 8.
    Ok(outcome(&actor, ids, &summary))
}

/// `ai.features`: the features this person may run right now (shipped, on, for their role, and
/// some model of the household can serve it). Students never reach this (`MinRole::Adult`). An
/// engine-only feature needs no model but a ready speech engine; every feature that listens says
/// whether it can hear now (`listen`), so the UI offers the mic only where it works.
pub async fn available(ctx: &Ctx) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let routes = hearth_core::ai::router::load_routes(ctx.pool(), &actor.household_id).await?;
    let stt_ready = ctx.app.ai.speech().stt_for(ctx.pool(), &actor.household_id).await.is_some();
    let mut out = vec![];
    for f in super::all() {
        let spec = f.spec();
        let shipped = !f.asks_model() || ctx.app.ai.prompt_tag(f.template()).is_some();
        if audience_allows(&actor, spec).is_err() || !shipped {
            continue;
        }
        // An unprobed model counts: the gateway checks it on first use.
        let servable = if f.asks_model() {
            routes.iter().any(|r| r.caps.as_ref().is_none_or(|c| c.missing(spec.needs).is_empty()))
        } else {
            stt_ready
        };
        if !servable || !policy::load_setting(ctx.pool(), &actor.household_id, spec.key).await?.enabled {
            continue;
        }
        let mut row = json!({ "key": spec.key, "label": gateway::label(&FeatureRef::Spec(spec)) });
        if f.listens() {
            row["listen"] = json!(stt_ready);
        }
        out.push(row);
    }
    Ok(json!({ "features": out, "inbox": actor.is_guardian() }))
}
