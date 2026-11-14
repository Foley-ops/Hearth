//! Running a feature: check who asks and that it may run ([`prepare`]), send it through the
//! gateway (in the background for the UI, [`start`]; to the end for scheduled runs and evals,
//! [`run_now`]), following any read tools the model calls first ([`follow_tools`], Ask Hearth),
//! then turn the checked answer into pending drafts ([`finish`]).

use std::time::Instant;

use hearth_core::ai::cache;
use hearth_core::ai::features::FeatureRef;
use hearth_core::ai::gateway::{self, AiCall, AiResult, OutputSpec, PromptInput};
use hearth_core::ai::policy::{self, Denial, Requester};
use hearth_core::ai::pseudo::leftover_label;
use hearth_core::ai::runs::RunSink;
use hearth_core::ai::types::{Message, Part, Role};
use hearth_core::auth::Actor;
use hearth_core::{CoreError, CoreResult, drafts};
use serde_json::{Map, Value, json};

use super::{AiFeature, Context, audience_allows, evidence, lookup, tools};
use crate::Ctx;
use crate::commands::proposals::{self, INBOX, Origin, Proposal};

/// A feature ready to send: its call and the context its answer is mapped with.
pub struct Prepared {
    pub feature: &'static dyn AiFeature,
    pub call: AiCall,
    pub context: Context,
}

/// Everything checked before a model is called, in this order: a known feature, the audience
/// (before anything is read), a shipped template, the feature switched on (a refusal is logged),
/// then the context, which is never D3. `deadline`: `None` for UI runs (Stop cancels them).
pub async fn prepare(ctx: &Ctx, key: &str, input: Value, deadline: Option<Instant>) -> CoreResult<Prepared> {
    let f = lookup(key).ok_or_else(|| CoreError::invalid("feature", "Unknown AI feature"))?;
    let spec = f.spec();
    let actor = ctx.actor()?.clone();
    audience_allows(&actor, spec)?;
    if ctx.app.ai.prompt_tag(f.template()).is_none() {
        return Err(CoreError::invalid("feature", "This AI feature isn't available yet"));
    }
    let setting = policy::load_setting(ctx.pool(), &actor.household_id, spec.key).await?;
    if !setting.enabled {
        let who = Requester::User(actor.clone()).log_actor();
        ctx.app.ai.record_refusal(&actor.household_id, who, spec.key, spec.class, Denial::FeatureOff.outcome()).await?;
        return Err(Denial::FeatureOff.into_core(&gateway::label(&FeatureRef::Spec(spec))));
    }
    let mut context = f.context(ctx, input).await?;
    if context.class == hearth_core::ai::DataClass::D3 {
        return Err(CoreError::Internal("AI features never send sensitive notes".into()));
    }
    if !context.images.is_empty() && !spec.needs.contains(&hearth_core::ai::Cap::Images) {
        return Err(CoreError::Internal("Only a feature that needs images may send photos".into()));
    }
    // The photos go with the call only; the context kept for the answer doesn't hold them.
    let images = std::mem::take(&mut context.images);
    let call = AiCall {
        requester: Requester::User(actor),
        feature: FeatureRef::Spec(spec),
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
    };
    Ok(Prepared { feature: f, call, context })
}

/// `ai.run`: start a feature in the background; the UI follows it with `ai.run.poll`. Errors
/// found before the model is called come back from here, not through the run.
pub async fn start(ctx: Ctx, key: &str, input: Value) -> CoreResult<String> {
    let Prepared { feature, call, mut context } = prepare(&ctx, key, input, None).await?;
    let gw = ctx.app.ai.clone();
    // Tool turns resend the call, so a feature with tools keeps a copy.
    let again = (!feature.tools().is_empty()).then(|| call.clone());
    gw.start_with_sink(call, move |res, sink| async move {
        let res = follow_tools(&ctx, feature, &mut context, Some(&sink), again, res).await?;
        finish(&ctx, feature, &context, res).await
    })
}

/// Run a feature to the end, with the gateway's usual timeout (scheduled runs and evals).
pub async fn run_now(ctx: &Ctx, key: &str, input: Value) -> CoreResult<Value> {
    let deadline = Some(Instant::now() + gateway::DEFAULT_TIMEOUT);
    let Prepared { feature, call, mut context } = prepare(ctx, key, input, deadline).await?;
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
/// some model of the household can serve it). Students never reach this (`MinRole::Adult`).
pub async fn available(ctx: &Ctx) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let routes = hearth_core::ai::router::load_routes(ctx.pool(), &actor.household_id).await?;
    let mut out = vec![];
    for f in super::all() {
        let spec = f.spec();
        if audience_allows(&actor, spec).is_err() || ctx.app.ai.prompt_tag(f.template()).is_none() {
            continue;
        }
        // An unprobed model counts: the gateway checks it on first use.
        let servable = routes.iter().any(|r| r.caps.as_ref().is_none_or(|c| c.missing(spec.needs).is_empty()));
        if !servable || !policy::load_setting(ctx.pool(), &actor.household_id, spec.key).await?.enabled {
            continue;
        }
        out.push(json!({ "key": spec.key, "label": gateway::label(&FeatureRef::Spec(spec)) }));
    }
    Ok(json!({ "features": out, "inbox": actor.is_guardian() }))
}
