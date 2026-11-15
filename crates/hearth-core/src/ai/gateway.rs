//! The model gateway (AI_INTEGRATION §4.2): the one way Hearth calls a model.
//!
//! ```text
//! feature request ─► policy (data class, settings, who is asking), per candidate model
//!                 ─► pick models (the guardian's pick → local → allowed cloud), probe a new one
//!                 ─► build the request, pseudonymize it, scan what is left (block on a hit)
//!                 ─► call the model (stream; timeout; logged), next model if down or busy
//!                 ─► post-check (a real name in the answer is a warning) ─► restore names
//! ```
//!
//! The gateway never writes household data. Features turn its answer into drafts the guardian
//! accepts (Phase 24); plugins get `{output}` and can only propose through `hearth_draft`.

use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Digest;

use super::DataClass;
use super::cache;
use super::features::FeatureRef;
use super::ledger::{self, CallRecord};
use super::policy::{self, Candidate, PolicyInput, Requester};
use super::prompts::PromptLibrary;
use super::provider::{AiError, Cleared};
use super::providers::{HttpProviderFactory, ProviderFactory};
use super::pseudo::{Pseudonymizer, Roster};
use super::router::{self, RouteRow};
use super::runs::{RunHub, RunSink};
use super::secrets::SecretStore;
use super::types::*;
use super::validate::{self, Fallback};
use crate::db::Pool;
use crate::{CoreError, CoreResult, household, time};

/// A model call's longest wait when the caller sets no deadline.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);

/// What to send.
#[derive(Debug, Clone)]
pub enum PromptInput {
    Messages {
        system: Option<String>,
        messages: Vec<Message>,
    },
    /// The feature's prompt template (`packs/ai/prompts/<feature>.md`) with this input. The
    /// template also sets the output schema, fallback and length. `images` (`Part::Image` only,
    /// for features that need `Cap::Images`) go in the same user message, before the text.
    /// `turns` follow that first message: the model's tool calls and Hearth's tool results so far
    /// (Ask Hearth, S340). Each turn is its own logged call through the gateway.
    Template {
        feature: String,
        input: Value,
        images: Vec<Part>,
        turns: Vec<Message>,
    },
}

/// What to get back.
#[derive(Debug, Clone)]
pub enum OutputSpec {
    Text,
    /// JSON matching this schema (sent natively to models that support it, otherwise described in
    /// the system prompt), checked, repaired once, then the fallback.
    Json {
        schema: Value,
        fallback: Fallback,
    },
}

/// One request to the gateway.
#[derive(Debug, Clone)]
pub struct AiCall {
    pub requester: Requester,
    pub feature: FeatureRef,
    /// The data class of what this call sends (raised to the feature's class, never lowered).
    pub class: DataClass,
    /// The students whose data is in the request.
    pub subjects: Vec<String>,
    pub prompt: PromptInput,
    pub output: OutputSpec,
    pub tools: Vec<ToolSpec>,
    pub max_tokens: u32,
    pub deadline: Option<Instant>,
    /// Probe a model nobody has checked yet before using it.
    pub allow_probe: bool,
    /// Show the answer as it arrives (prose features only).
    pub stream: bool,
    /// Put real names back in the answer. Off for a plugin that may not read students' names.
    pub restore: bool,
}

/// Where an answer came from (kept with drafts, AI_INTEGRATION §2 "Provenance").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Provenance {
    pub provider_id: String,
    pub model: String,
    pub prompt_version: Option<String>,
    pub input_hash: String,
    pub at: String,
    /// `possible_real_name`: the answer contains a household name although none was sent.
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiResult {
    /// Names restored. A string for text output, the JSON value for JSON output.
    pub output: Value,
    pub tool_calls: Vec<ToolCall>,
    pub provenance: Provenance,
    pub cached: bool,
    pub repaired: bool,
    /// The `ai_call_log` row of the answer (None for a saved copy), so a caller that refuses to
    /// show it can say why in the log (`ledger::set_outcome`, S350).
    pub log_id: Option<String>,
}

pub struct Gateway {
    pool: Pool,
    secrets: Arc<dyn SecretStore>,
    factory: RwLock<Arc<dyn ProviderFactory>>,
    hosted: bool,
    prompts: RwLock<Arc<PromptLibrary>>,
    /// Speech engines on this machine (S346): none until the app sets them.
    speech: RwLock<Arc<super::speech::SpeechEngines>>,
    pub runs: RunHub,
    /// Tests: change a request after masking, to prove the leak scanner blocks it.
    #[cfg(test)]
    pub(crate) tamper: RwLock<Option<fn(&mut ChatRequest)>>,
}

/// A feature's name in plain words ("weekly_digest" → "Weekly digest").
pub fn label(f: &FeatureRef) -> String {
    match f {
        FeatureRef::Plugin { .. } => "This plugin's AI request".into(),
        FeatureRef::Spec(s) => {
            let t = s.key.replace('_', " ");
            let mut c = t.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }
    }
}

/// The hash a result is cached and traced by: everything the model is sent, masked.
pub fn input_hash(
    feature_key: &str,
    prompt_version: Option<&str>,
    provider: (&str, &str),
    req: &ChatRequest,
) -> String {
    let canonical = json!({
        "feature": feature_key,
        "version": prompt_version,
        // The provider and its address: one moved by its Edit may serve other models under the
        // same names (ADR-164).
        "provider": [provider.0, provider.1],
        "model": req.model,
        "system": req.system,
        "messages": image_free(&req.messages),
        "tools": req.tools,
        "output": req.output,
        "maxTokens": req.max_tokens,
    });
    hex::encode(sha2::Sha256::digest(canonical.to_string().as_bytes()))
}

/// The input an image counts as in a cost estimate: about 1,600 tokens (a provider-typical upper
/// bound for one photo), whatever its byte size.
pub const IMAGE_ESTIMATE_CHARS: usize = 6_400;

/// Messages with each image's bytes replaced by their SHA-256, for everything that reads a request
/// as text: the pseudonymizer's source, the leak scan, the cache key and the cost estimate. The
/// model still gets the real bytes; a different photo still gives a different cache key.
fn image_free(messages: &[Message]) -> Vec<Message> {
    messages
        .iter()
        .map(|m| Message {
            role: m.role,
            parts: m
                .parts
                .iter()
                .map(|p| match p {
                    Part::Image { media_type, data } => Part::Image {
                        media_type: media_type.clone(),
                        data: hex::encode(sha2::Sha256::digest(data)).into_bytes(),
                    },
                    p => p.clone(),
                })
                .collect(),
        })
        .collect()
}

/// How many images a request carries.
fn images_in(messages: &[Message]) -> usize {
    messages.iter().flat_map(|m| &m.parts).filter(|p| matches!(p, Part::Image { .. })).count()
}

fn rec<'a>(
    household_id: &'a str,
    actor: &str,
    feature_key: &'a str,
    class: DataClass,
    provider_id: Option<&'a str>,
    model: Option<&'a str>,
) -> CallRecord<'a> {
    CallRecord {
        household_id,
        actor: actor.to_string(),
        feature_key: Some(feature_key),
        mcp_app_id: None,
        data_class: class,
        provider_id,
        model,
    }
}

impl Gateway {
    /// Log a request refused before it reached the policy step (a plugin asking to send sensitive
    /// notes), so the guardian sees the attempt in the AI log.
    pub async fn record_refusal(
        &self,
        household_id: &str,
        actor: String,
        feature_key: &str,
        class: DataClass,
        outcome: &str,
    ) -> crate::CoreResult<()> {
        let r = CallRecord {
            household_id,
            actor,
            feature_key: Some(feature_key),
            mcp_app_id: None,
            data_class: class,
            provider_id: None,
            model: None,
        };
        ledger::record(&self.pool, &r, outcome).await
    }

    pub fn new(pool: Pool, secrets: Arc<dyn SecretStore>, hosted: bool) -> Self {
        Gateway {
            runs: RunHub::new(pool.clone()),
            pool,
            secrets,
            factory: RwLock::new(Arc::new(HttpProviderFactory { hosted })),
            hosted,
            // The shipped templates are checked by tests; a broken one never takes Hearth down.
            prompts: RwLock::new(Arc::new(PromptLibrary::builtin().unwrap_or_default())),
            speech: RwLock::new(Arc::new(super::speech::SpeechEngines::none())),
            #[cfg(test)]
            tamper: RwLock::new(None),
        }
    }

    /// A hosted server: the policy sends no student work to a cloud model (§6).
    pub fn hosted(&self) -> bool {
        self.hosted
    }

    /// Open providers with another factory (tests use mocks).
    pub fn set_factory(&self, f: Arc<dyn ProviderFactory>) {
        *self.factory.write().expect("factory") = f;
    }

    /// Use another set of prompt templates (tests).
    pub fn set_prompts(&self, p: PromptLibrary) {
        *self.prompts.write().expect("prompts") = Arc::new(p);
    }

    /// Use these speech engines (the app sets them from `[speech]`; tests use fakes).
    pub fn set_speech(&self, s: Arc<super::speech::SpeechEngines>) {
        *self.speech.write().expect("speech") = s;
    }

    pub fn speech(&self) -> Arc<super::speech::SpeechEngines> {
        self.speech.read().expect("speech").clone()
    }

    /// Turn a recording into text on this machine (ADR-146): the feature's policy, then the engine,
    /// with one AI log row. A run's `sink` lets Stop close that row.
    pub async fn transcribe(
        &self,
        call: super::speech::SttCall,
        sink: Option<&RunSink>,
    ) -> CoreResult<super::speech::Heard> {
        let engines = self.speech();
        super::speech::run::transcribe(&self.pool, self.hosted, &engines, call, sink).await
    }

    /// Read text aloud on this machine (ADR-147): the feature's policy, then Kokoro, with one AI log
    /// row. The WAV comes back in the answer and is never stored.
    pub async fn synthesize(&self, call: super::speech::TtsCall) -> CoreResult<super::speech::Spoken> {
        let engines = self.speech();
        super::speech::run::synthesize(&self.pool, self.hosted, &engines, call).await
    }

    /// "Try it" for a Kokoro voice (guardians): a fixed phrase, logged like a probe, so it works
    /// before Read-aloud is turned on.
    pub async fn try_voice(
        &self,
        actor: &crate::auth::Actor,
        voice: Option<&str>,
    ) -> CoreResult<super::speech::Spoken> {
        let engines = self.speech();
        super::speech::run::try_voice(&self.pool, &engines, actor, voice).await
    }

    fn prompts(&self) -> Arc<PromptLibrary> {
        self.prompts.read().expect("prompts").clone()
    }

    /// The version tag (`feature@N`) of the template this gateway would use for `feature`, or
    /// `None` when no template ships for it. AI features use it to know whether they can run.
    pub fn prompt_tag(&self, feature: &str) -> Option<String> {
        self.prompts().get(feature).map(|t| t.version_tag())
    }

    /// How providers are opened (tests use mocks).
    pub fn factory(&self) -> Arc<dyn ProviderFactory> {
        self.factory.read().expect("factory").clone()
    }

    /// Run one call to the end.
    pub async fn call(&self, call: AiCall, sink: Option<&RunSink>) -> CoreResult<AiResult> {
        let actor = call.requester.actor().clone();
        let h = actor.household_id.clone();
        let spec = call.feature.spec();
        let label = label(&call.feature);
        let class = call.class.max(spec.class);
        let setting_key = call.feature.setting_key();
        let log_actor = call.requester.log_actor();
        let record = |provider: Option<&'static str>, model: Option<&'static str>| {
            rec(&h, &log_actor, &setting_key, class, provider, model)
        };

        // Policy, per candidate model.
        let setting = policy::load_setting(&self.pool, &h, &setting_key).await?;
        let student_on = match (actor.is_student(), &actor.student_id) {
            (true, Some(s)) => policy::student_enabled(&self.pool, s, spec.key).await?,
            _ => false,
        };
        let base = PolicyInput {
            spec,
            class,
            setting: &setting,
            requester: &call.requester,
            student_enabled: student_on,
            subjects: &call.subjects,
            hosted: self.hosted,
            feature_plugin: match &call.feature {
                FeatureRef::Plugin { plugin_id } => Some(plugin_id.as_str()),
                FeatureRef::Spec(_) => None,
            },
            candidate: Candidate { model_id: "", locality: super::Locality::Local, caps: None, chosen: false },
        };
        let mut rows = router::load_routes(&self.pool, &h).await?;
        if rows.is_empty() {
            let (outcome, err) = if !setting.enabled {
                (policy::Denial::FeatureOff.outcome(), policy::Denial::FeatureOff.into_core(&label))
            } else {
                ("denied_no_model", CoreError::Unavailable("No AI model is set up. Add one in Settings → AI.".into()))
            };
            ledger::record(&self.pool, &record(None, None), outcome).await?;
            return Err(err);
        }
        let (mut allowed, mut why) = router::candidates(&rows, &base);
        if allowed.is_empty()
            && let Some((policy::Denial::Unprobed, best)) = &why
            && call.allow_probe
        {
            let model_id = best.model_id.clone();
            let factory = self.factory();
            super::probe::probe_inner(&self.pool, self.secrets.as_ref(), factory.as_ref(), &h, &log_actor, &model_id)
                .await?;
            rows = router::load_routes(&self.pool, &h).await?;
            (allowed, why) = router::candidates(&rows, &base);
        }
        if allowed.is_empty() {
            let denial = why.map(|(d, _)| d).unwrap_or(policy::Denial::FeatureOff);
            ledger::record(&self.pool, &record(None, None), denial.outcome()).await?;
            return Err(denial.into_core(&label));
        }
        let routes: Vec<RouteRow> = allowed.into_iter().cloned().collect();

        // The request, unmasked, for the pseudonymizer to know what labels are taken.
        // The prompt: as given, or rendered from the feature's template.
        let (system, messages, output, max_tokens, version) = match &call.prompt {
            PromptInput::Messages { system, messages } => {
                (system.clone(), messages.clone(), call.output.clone(), call.max_tokens, None)
            }
            PromptInput::Template { feature, input, images, turns } => {
                let lib = self.prompts();
                let t =
                    lib.get(feature).ok_or_else(|| CoreError::invalid("prompt", format!("No prompt for {feature}")))?;
                let plugin = matches!(call.feature, FeatureRef::Plugin { .. });
                if (plugin && !t.plugins) || (!plugin && t.feature != spec.key) {
                    return Err(CoreError::invalid("prompt", format!("The {feature} prompt is not for this request")));
                }
                let output = match &t.output_schema {
                    Some(schema) => OutputSpec::Json { schema: schema.clone(), fallback: t.fallback.clone() },
                    None => OutputSpec::Text,
                };
                if !images.is_empty() && !spec.needs.contains(&super::Cap::Images) {
                    return Err(CoreError::invalid("images", format!("The {feature} prompt doesn't take photos")));
                }
                let mut parts = Vec::with_capacity(images.len() + 1);
                for p in images {
                    if !matches!(p, Part::Image { .. }) {
                        return Err(CoreError::invalid("images", "Only images go with a template"));
                    }
                    parts.push(p.clone());
                }
                parts.push(Part::Text(t.render(input)?));
                let mut messages = vec![Message { role: Role::User, parts }];
                if turns.iter().flat_map(|m| &m.parts).any(|p| matches!(p, Part::Image { .. })) {
                    return Err(CoreError::invalid("turns", "Tool turns carry no photos"));
                }
                messages.extend(turns.iter().cloned());
                (None, messages, output, t.max_tokens, Some(t.version_tag()))
            }
        };
        let (system, messages) = (&system, &messages);
        let source = serde_json::to_string(&(system, image_free(messages), &call.tools)).unwrap_or_default();
        let tz = household::get(&self.pool, &h).await?.tz();
        let roster = Roster::load(&self.pool, &h, time::today(tz)).await?;
        let pseudo = Pseudonymizer::new(&roster, &source);
        // A structured answer's schema is checked before any call.
        let validator = match &output {
            OutputSpec::Json { schema, .. } => Some(validate::compile(schema)?),
            OutputSpec::Text => None,
        };
        let c = Attempt {
            h: &h,
            log_actor: &log_actor,
            setting_key: &setting_key,
            class,
            deadline: call.deadline,
            pseudo: &pseudo,
            prompt_key: version.clone().unwrap_or_else(|| format!("{}@0", spec.key)),
            prompt_version: version.clone(),
            cacheable: spec.cacheable,
            feature_label: label.clone(),
            feature_budget_cents: setting.monthly_budget_cents,
            tz,
            restore: call.restore,
        };
        let stream_to = sink.filter(|_| spec.stream && call.stream && matches!(output, OutputSpec::Text));

        let mut last: Option<AiError> = None;
        for route in &routes {
            let schema = match &output {
                OutputSpec::Json { schema, .. } => Some(schema),
                OutputSpec::Text => None,
            };
            let req = c.request(route, system, messages, &call.tools, schema, max_tokens);
            let (id, result, hash) = match self.send(&c, route, req.clone(), stream_to, sink).await? {
                Sent::Expired => {
                    last = Some(AiError::Timeout);
                    break;
                }
                Sent::Done(id, result, hash) => (id, result, hash),
                Sent::Cached(hit) => {
                    let mut out = hit.masked_output.clone();
                    if call.restore {
                        pseudo.unmask_value(&mut out);
                    }
                    return Ok(AiResult {
                        output: out,
                        tool_calls: vec![],
                        provenance: hit.provenance,
                        cached: true,
                        repaired: false,
                        log_id: None,
                    });
                }
            };
            let r = match result {
                Ok(r) => r,
                Err(e) => {
                    ledger::finish(&self.pool, &id, e.outcome(), Usage::default()).await?;
                    let next = e.try_next();
                    last = Some(e);
                    if next {
                        continue;
                    }
                    break;
                }
            };
            // A tool turn: the model asks Hearth to look something up before it answers. The
            // schema is for the final answer, so it isn't checked here, and nothing is cached
            // (`answer` never caches a result with tool calls).
            if !call.tools.is_empty() && !r.tool_calls.is_empty() {
                ledger::finish(&self.pool, &id, "ok", r.usage).await?;
                return self.answer(&c, route, &id, r, Value::Null, hash, false).await;
            }
            let (OutputSpec::Json { fallback, .. }, Some(v)) = (&output, &validator) else {
                ledger::finish(&self.pool, &id, "ok", r.usage).await?;
                let text = Value::String(r.text.clone());
                return self.answer(&c, route, &id, r, text, hash, false).await;
            };
            let errors = match judge(&r, v) {
                Ok(value) => {
                    ledger::finish(&self.pool, &id, "ok", r.usage).await?;
                    return self.answer(&c, route, &id, r, value, hash, false).await;
                }
                Err(errors) => errors,
            };
            // One repair attempt: the errors and the answer, as a new user turn.
            ledger::finish(&self.pool, &id, "invalid_output", r.usage).await?;
            let mut again = req.clone();
            again.messages.push(validate::repair_message(&r.text, &errors));
            let (id2, r2) = match self.send(&c, route, again, None, sink).await? {
                Sent::Expired | Sent::Cached(_) => return Err(AiError::Timeout.into()),
                Sent::Done(id2, Err(e), _) => {
                    ledger::finish(&self.pool, &id2, e.outcome(), Usage::default()).await?;
                    return Err(e.into());
                }
                Sent::Done(id2, Ok(r2), _) => (id2, r2),
            };
            if let Ok(value) = judge(&r2, v) {
                ledger::finish(&self.pool, &id2, "repaired", r2.usage).await?;
                return self.answer(&c, route, &id2, r2, value, hash, true).await;
            }
            // Still wrong: the feature's fallback.
            match fallback {
                Fallback::Fail => {
                    ledger::finish(&self.pool, &id2, "invalid_output", r2.usage).await?;
                    return Err(unusable());
                }
                Fallback::Text => {
                    ledger::finish(&self.pool, &id2, "fallback_text", r2.usage).await?;
                    let value = json!({ "text": r2.text.clone(), "unstructured": true });
                    return self.answer(&c, route, &id2, r2, value, hash, true).await;
                }
                Fallback::Schema(simple) => {
                    ledger::finish(&self.pool, &id2, "invalid_output", r2.usage).await?;
                    let v3 = validate::compile(simple)?;
                    let req3 = c.request(route, system, messages, &call.tools, Some(simple), max_tokens);
                    match self.send(&c, route, req3, None, sink).await? {
                        Sent::Expired | Sent::Cached(_) => return Err(AiError::Timeout.into()),
                        Sent::Done(id3, Err(e), _) => {
                            ledger::finish(&self.pool, &id3, e.outcome(), Usage::default()).await?;
                            return Err(e.into());
                        }
                        Sent::Done(id3, Ok(r3), _) => match judge(&r3, &v3) {
                            Ok(value) => {
                                ledger::finish(&self.pool, &id3, "fallback_schema", r3.usage).await?;
                                return self.answer(&c, route, &id3, r3, value, hash, true).await;
                            }
                            Err(_) => {
                                ledger::finish(&self.pool, &id3, "invalid_output", r3.usage).await?;
                                return Err(unusable());
                            }
                        },
                    }
                }
            }
        }
        Err(last.map(CoreError::from).unwrap_or_else(|| CoreError::Unavailable("No AI model answered.".into())))
    }

    /// Run a call in the background; `finish` turns its answer into the run's result (for example a
    /// draft id). Returns the run id the UI polls.
    pub fn start<F, Fut>(self: &Arc<Self>, call: AiCall, finish: F) -> CoreResult<String>
    where
        F: FnOnce(AiResult) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = CoreResult<Value>> + Send + 'static,
    {
        self.start_with_sink(call, move |res, _| finish(res))
    }

    /// [`Gateway::start`], with the run's sink handed to `finish`, so further calls it makes (Ask
    /// Hearth's tool turns) belong to the same run: Stop then closes their log rows too.
    pub fn start_with_sink<F, Fut>(self: &Arc<Self>, call: AiCall, finish: F) -> CoreResult<String>
    where
        F: FnOnce(AiResult, RunSink) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = CoreResult<Value>> + Send + 'static,
    {
        let gw = self.clone();
        let actor = call.requester.actor().clone();
        self.start_task(&actor, move |run| async move {
            let res = gw.call(call, Some(&run)).await?;
            finish(res, run).await
        })
    }

    /// Run any background job as a run the UI polls (speech features, S348): the run hub's limits,
    /// owner-only poll and Stop (which aborts the job and closes the log row it set) apply.
    pub fn start_task<F, Fut>(&self, actor: &crate::auth::Actor, task: F) -> CoreResult<String>
    where
        F: FnOnce(RunSink) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = CoreResult<Value>> + Send + 'static,
    {
        let (id, sink) = self.runs.open(actor)?;
        let run = sink.clone();
        let handle = tokio::spawn(async move {
            let r = task(run.clone()).await;
            run.finish(r);
        });
        sink.set_abort(handle.abort_handle());
        Ok(id)
    }
}

fn unusable() -> CoreError {
    CoreError::Unavailable("The model's answer couldn't be used; try again or pick another model.".into())
}

/// A structured answer's JSON, or why it is not usable. An answer cut off at the length limit is
/// never accepted, even if it happens to parse.
fn judge(r: &ChatResponse, v: &jsonschema::Validator) -> Result<Value, Vec<String>> {
    if r.stop == StopReason::MaxTokens {
        return Err(vec!["the answer was cut off at the length limit; give a shorter answer".into()]);
    }
    let value = validate::extract_json(&r.text).map_err(|e| vec![e])?;
    validate::check(v, &value)?;
    Ok(value)
}

/// What one call needs to know about its request, for every attempt.
struct Attempt<'a> {
    h: &'a str,
    log_actor: &'a str,
    setting_key: &'a str,
    class: DataClass,
    deadline: Option<Instant>,
    pseudo: &'a Pseudonymizer,
    prompt_key: String,
    prompt_version: Option<String>,
    cacheable: bool,
    feature_label: String,
    feature_budget_cents: Option<i64>,
    tz: chrono_tz::Tz,
    restore: bool,
}

/// How an attempt went.
enum Sent {
    /// The deadline had passed; nothing was sent.
    Expired,
    Done(ledger::CallId, Result<ChatResponse, AiError>, String),
    /// The household asked this before; the answer is still masked.
    Cached(cache::Cached),
}

impl Attempt<'_> {
    fn record<'b>(&'b self, route: &'b RouteRow) -> CallRecord<'b> {
        rec(self.h, self.log_actor, self.setting_key, self.class, Some(&route.provider.id), Some(&route.model))
    }

    /// The unmasked request for a model. A schema goes natively to models that passed the probe's
    /// JSON test, otherwise into the system prompt. With tools, it always goes into the system
    /// prompt: a local server enforces a native schema with a grammar, which leaves the model no
    /// way to call a tool first.
    fn request(
        &self,
        route: &RouteRow,
        system: &Option<String>,
        messages: &[Message],
        tools: &[ToolSpec],
        schema: Option<&Value>,
        max_tokens: u32,
    ) -> ChatRequest {
        let caps = route.caps.clone().unwrap_or_default();
        let mut req = ChatRequest {
            meta: RequestMeta { prompt_key: self.prompt_key.clone(), feature_key: self.setting_key.to_string() },
            model: route.model.clone(),
            system: system.clone(),
            messages: messages.to_vec(),
            tools: tools.to_vec(),
            output: OutputFormat::Text,
            max_tokens,
            timeout: DEFAULT_TIMEOUT,
        };
        if let Some(schema) = schema {
            if caps.json_schema && tools.is_empty() {
                req.output = OutputFormat::JsonSchema { name: "output".into(), schema: schema.clone() };
            } else {
                let note = if tools.is_empty() {
                    format!("Answer with JSON only, matching this JSON Schema:\n{schema}")
                } else {
                    format!("When you have what you need, answer with JSON only, matching this JSON Schema:\n{schema}")
                };
                req.system = Some(match &req.system {
                    Some(s) => format!("{s}\n\n{note}"),
                    None => note,
                });
            }
        }
        req
    }

    fn result(&self, route: &RouteRow, r: ChatResponse, output: Value, hash: String, repaired: bool) -> AiResult {
        let mut warnings = vec![];
        if self.pseudo.scan(&r.text).is_some() {
            warnings.push("possible_real_name".to_string());
        }
        let tool_calls = r
            .tool_calls
            .into_iter()
            .map(|mut c| {
                if self.restore {
                    if let Some(a) = c.arguments.as_mut() {
                        self.pseudo.unmask_value(a);
                    }
                    c.arguments_raw = self.pseudo.unmask_text(&c.arguments_raw);
                }
                c
            })
            .collect();
        AiResult {
            output,
            tool_calls,
            provenance: Provenance {
                provider_id: route.provider.id.clone(),
                model: r.model,
                prompt_version: self.prompt_version.clone(),
                input_hash: hash,
                at: time::now_iso(),
                warnings,
            },
            cached: false,
            repaired,
            log_id: None,
        }
    }
}

impl Gateway {
    /// The answer, names restored, naming its log row `id`; a cacheable feature's masked answer is
    /// kept for next time.
    #[allow(clippy::too_many_arguments)]
    async fn answer(
        &self,
        c: &Attempt<'_>,
        route: &RouteRow,
        id: &ledger::CallId,
        r: ChatResponse,
        masked: Value,
        hash: String,
        repaired: bool,
    ) -> CoreResult<AiResult> {
        let mut out = masked.clone();
        if c.restore {
            c.pseudo.unmask_value(&mut out);
        }
        let mut result = c.result(route, r, out, hash, repaired);
        result.log_id = Some(id.as_str().to_string());
        if c.cacheable && result.tool_calls.is_empty() {
            let kept = cache::Cached { masked_output: masked, provenance: result.provenance.clone() };
            cache::put(&self.pool, c.h, c.setting_key, &result.provenance.input_hash, &kept).await?;
        }
        Ok(result)
    }

    /// Mask, scan, log and send one request to one model. The caller finishes the log row.
    async fn send(
        &self,
        c: &Attempt<'_>,
        route: &RouteRow,
        mut req: ChatRequest,
        stream_to: Option<&RunSink>,
        sink: Option<&RunSink>,
    ) -> CoreResult<Sent> {
        c.pseudo.mask_request(&mut req);
        #[cfg(test)]
        if let Some(t) = *self.tamper.read().expect("tamper") {
            t(&mut req);
        }
        // What the leak scan reads: the request as text, each image as its hash (V.4: text inside
        // a photo can't be scanned; D2 photos stay local unless the guardian allows cloud).
        let masked = serde_json::to_string(&ChatRequest { messages: image_free(&req.messages), ..req.clone() })
            .unwrap_or_default();
        if c.pseudo.scan(&masked).is_some() {
            ledger::record(&self.pool, &c.record(route), "blocked_pii").await?;
            return Err(CoreError::Unavailable(
                "Hearth stopped this AI request because it still contained private details.".into(),
            ));
        }
        let provider = (route.provider.id.as_str(), route.provider.base_url.as_str());
        let hash = input_hash(c.setting_key, c.prompt_version.as_deref(), provider, &req);
        if c.cacheable
            && let Some(hit) = cache::get(&self.pool, c.h, &hash).await?
        {
            ledger::record(&self.pool, &c.record(route), "cache_hit").await?;
            return Ok(Sent::Cached(hit));
        }
        // The deadline, if any, bounds the whole call.
        let now = Instant::now();
        if let Some(d) = c.deadline {
            if d <= now {
                return Ok(Sent::Expired);
            }
            req.timeout = req.timeout.min(d - now);
        }
        // A cloud call holds its most possible cost against the month's budgets.
        let cloud = route.provider.locality == super::Locality::Cloud;
        let budgeted = route.provider_budget_cents.is_some() || c.feature_budget_cents.is_some();
        let prices = route.price_in.zip(route.price_out);
        let id = match (cloud, budgeted, prices) {
            (true, true, None) => {
                ledger::record(&self.pool, &c.record(route), "denied_budget").await?;
                return Err(CoreError::Unavailable(format!(
                    "Set {}'s price in Settings → AI to use it with a budget.",
                    route.model
                )));
            }
            (true, true, Some((pi, po))) => {
                let chars = serde_json::to_string(&(&req.system, image_free(&req.messages), &req.tools))
                    .map(|s| s.len())
                    .unwrap_or(0)
                    + images_in(&req.messages) * IMAGE_ESTIMATE_CHARS;
                let (month_start_utc, resets_on) = ledger::month_start_utc(chrono::Utc::now(), c.tz);
                let res = ledger::Reservation {
                    provider_id: route.provider.id.clone(),
                    provider_label: route.provider.label.clone(),
                    provider_budget_cents: route.provider_budget_cents,
                    feature_key: c.setting_key.to_string(),
                    feature_label: c.feature_label.clone(),
                    feature_budget_cents: c.feature_budget_cents,
                    estimate_microcents: ledger::estimate_microcents(chars, req.max_tokens, pi, po),
                    month_start_utc,
                    resets_on,
                };
                match ledger::begin_reserved(&self.pool, &c.record(route), &res).await? {
                    Ok(id) => id,
                    Err(hit) => {
                        ledger::record(&self.pool, &c.record(route), "denied_budget").await?;
                        return Err(CoreError::Unavailable(hit.message()));
                    }
                }
            }
            _ => ledger::begin(&self.pool, &c.record(route)).await?,
        };
        if let Some(s) = sink {
            s.set_call(Some(id.clone()));
        }
        let key = match &route.provider.secret_ref {
            Some(r) => self.secrets.get(c.h, r).await?,
            None => None,
        };
        let provider = match self.factory().open(&route.provider, key).await {
            Ok(p) => p,
            Err(e) => {
                ledger::finish(&self.pool, &id, "unreachable", Usage::default()).await?;
                return Err(e);
            }
        };
        let sealed = Cleared::new(req, c.class, route.provider.locality);
        let result = match stream_to {
            Some(run) => {
                let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
                let chat = async move {
                    let r = provider.chat(sealed, Some(&tx)).await;
                    drop(tx);
                    r
                };
                let forward = async {
                    let mut restore = c.pseudo.restorer();
                    while let Some(Delta::Text(t)) = rx.recv().await {
                        run.set_text(restore.push(&t));
                    }
                    // The stream is over: show what was held back as a possible label.
                    run.set_text(restore.finish());
                };
                tokio::join!(chat, forward).0
            }
            None => provider.chat(sealed, None).await,
        };
        if let Some(s) = sink {
            s.set_call(None);
        }
        // The real cost replaces the estimate (nothing is billed for a failed call).
        if cloud && let Some((pi, po)) = prices {
            let cost = match &result {
                Ok(r) => ledger::cost_microcents(r.usage, Some(pi), Some(po)).unwrap_or(0),
                Err(_) => 0,
            };
            ledger::set_cost(&self.pool, &id, cost).await?;
        }
        Ok(Sent::Done(id, result, hash))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::ai::Locality;
    use crate::ai::features::lookup;
    use crate::ai::mock::{MockFactory, MockProvider, MockReply};
    use crate::ai::policy::{FeatureSetting, save_setting};
    use crate::ai::providers::{self, NewProvider, ProviderKind};
    use crate::ai::secrets::MemorySecrets;
    use crate::auth::Actor;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    pub(crate) struct G {
        pub gw: Arc<Gateway>,
        pub pool: Pool,
        pub actor: Actor,
        pub eli: String,
    }

    pub(crate) fn caps_all() -> Caps {
        Caps { tools: true, json_schema: true, images: true, probe_version: 1, ..Default::default() }
    }

    /// A provider with one model; `caps` None leaves it unprobed. Returns (provider id, model id).
    pub(crate) async fn model(g: &G, url: &str, name: &str, caps: Option<Caps>) -> (String, String) {
        let secrets = MemorySecrets::default();
        let p = providers::add(
            &g.pool,
            &secrets,
            &g.actor,
            NewProvider { kind: ProviderKind::OpenaiCompat, label: name.into(), base_url: url.into(), api_key: None },
            false,
        )
        .await
        .unwrap();
        let id = crate::ids::new_id();
        sqlx::query(
            "INSERT INTO ai_model (id, provider_id, name, tier, caps_json, probed_at) VALUES (?,?,?,'small',?,?)",
        )
        .bind(&id)
        .bind(&p.id)
        .bind(name)
        .bind(serde_json::to_string(&caps.clone().unwrap_or_default()).unwrap())
        .bind(caps.map(|_| "2026-11-13T00:00:00Z"))
        .execute(&g.pool)
        .await
        .unwrap();
        (p.id, id)
    }

    pub(crate) async fn setup() -> G {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let gw = Arc::new(Gateway::new(pool.clone(), Arc::new(MemorySecrets::default()), false));
        G { gw, pool, actor: w.actor, eli: w.eli }
    }

    pub(crate) async fn turn_on(g: &G, feature: &str, allow: Option<DataClass>, model_id: Option<String>) {
        let s = FeatureSetting { enabled: true, allow_cloud: allow, model_id, monthly_budget_cents: None };
        save_setting(&g.pool, &g.actor, feature, &s).await.unwrap();
    }

    pub(crate) fn call(g: &G, feature: &str, text: &str) -> AiCall {
        AiCall {
            requester: Requester::User(g.actor.clone()),
            feature: FeatureRef::Spec(lookup(feature).unwrap()),
            class: DataClass::D0,
            subjects: vec![],
            prompt: PromptInput::Messages { system: None, messages: vec![Message::user(text)] },
            output: OutputSpec::Text,
            tools: vec![],
            max_tokens: 256,
            deadline: None,
            allow_probe: true,
            stream: false,
            restore: true,
        }
    }

    async fn outcomes(pool: &Pool) -> Vec<String> {
        sqlx::query_scalar("SELECT outcome FROM ai_call_log ORDER BY rowid").fetch_all(pool).await.unwrap()
    }

    #[tokio::test]
    async fn local_preferred_then_fallback_on_unreachable_logs_both() {
        let g = setup().await;
        let (cloud_p, _) = model(&g, "https://api.example.com/v1", "cloud-m", Some(caps_all())).await;
        let (a, _) = model(&g, "http://localhost:1/v1", "local-a", Some(caps_all())).await;
        let (b, _) = model(&g, "http://localhost:2/v1", "local-b", Some(caps_all())).await;
        turn_on(&g, "test_echo", Some(DataClass::D1), None).await;
        let down = Arc::new(MockProvider::new("a", Locality::Local).on("test_echo@0", [MockReply::Unreachable]));
        let up = Arc::new(MockProvider::new("b", Locality::Local).on("test_echo@0", [MockReply::Text("Hi".into())]));
        let cloud =
            Arc::new(MockProvider::new("c", Locality::Cloud).on("test_echo@0", [MockReply::Text("cloud".into())]));
        g.gw.set_factory(Arc::new(
            MockFactory::default().with(&a, down.clone()).with(&b, up.clone()).with(&cloud_p, cloud.clone()),
        ));
        let r = g.gw.call(call(&g, "test_echo", "Hello"), None).await.unwrap();
        assert_eq!(r.output, json!("Hi"));
        assert_eq!((down.requests().len(), up.requests().len(), cloud.requests().len()), (1, 1, 0));
        assert_eq!(outcomes(&g.pool).await, ["unreachable", "ok"]);
        assert_eq!(r.provenance.provider_id, b);
        assert_eq!(r.provenance.input_hash.len(), 64);
    }

    #[tokio::test]
    async fn cloud_never_reached_without_choice_or_allowance() {
        let g = setup().await;
        let (cp, cm) = model(&g, "https://api.example.com/v1", "cloud-m", Some(caps_all())).await;
        let cloud =
            Arc::new(MockProvider::new("c", Locality::Cloud).on("test_echo@0", [MockReply::Text("cloud".into())]));
        g.gw.set_factory(Arc::new(MockFactory::one(&cp, cloud.clone())));
        // Chosen but not allowed for D1.
        turn_on(&g, "test_echo", None, Some(cm)).await;
        let e = g.gw.call(call(&g, "test_echo", "Hello"), None).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(ref m) if m.contains("cloud model")), "{e:?}");
        assert_eq!(cloud.requests().len(), 0);
        assert_eq!(outcomes(&g.pool).await, ["denied_cloud_not_allowed"]);
    }

    #[tokio::test]
    async fn timeout_falls_back_refusal_does_not() {
        let g = setup().await;
        let (a, _) = model(&g, "http://localhost:1/v1", "a", Some(caps_all())).await;
        let (b, _) = model(&g, "http://localhost:2/v1", "b", Some(caps_all())).await;
        turn_on(&g, "test_echo", None, None).await;
        let slow = Arc::new(MockProvider::new("a", Locality::Local).on("test_echo@0", [MockReply::Timeout]));
        let ok = Arc::new(MockProvider::new("b", Locality::Local).on("test_echo@0", [MockReply::Text("ok".into())]));
        g.gw.set_factory(Arc::new(MockFactory::default().with(&a, slow).with(&b, ok.clone())));
        assert_eq!(g.gw.call(call(&g, "test_echo", "x"), None).await.unwrap().output, json!("ok"));
        let no = Arc::new(MockProvider::new("a", Locality::Local).on("test_echo@0", [MockReply::Refusal("no".into())]));
        let ok2 = Arc::new(MockProvider::new("b", Locality::Local).on("test_echo@0", [MockReply::Text("ok".into())]));
        g.gw.set_factory(Arc::new(MockFactory::default().with(&a, no).with(&b, ok2.clone())));
        let e = g.gw.call(call(&g, "test_echo", "x"), None).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(ref m) if m.contains("declined")), "{e:?}");
        assert_eq!(ok2.requests().len(), 0, "a refusal is not retried elsewhere");
    }

    #[tokio::test]
    async fn d3_with_cloud_choice_denied_and_logged() {
        let g = setup().await;
        let (cp, cm) = model(&g, "https://api.example.com/v1", "cloud-m", Some(caps_all())).await;
        let cloud = Arc::new(MockProvider::new("c", Locality::Cloud).on("test_d3@0", [MockReply::Text("x".into())]));
        g.gw.set_factory(Arc::new(MockFactory::one(&cp, cloud.clone())));
        turn_on(&g, "test_d3", Some(DataClass::D2), Some(cm)).await;
        let e = g.gw.call(call(&g, "test_d3", "notes"), None).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(ref m) if m.contains("never go to a cloud")), "{e:?}");
        assert_eq!(cloud.requests().len(), 0);
        assert_eq!(outcomes(&g.pool).await, ["denied_d3_never_cloud"]);
    }

    #[tokio::test]
    async fn feature_off_denied_logged() {
        let g = setup().await;
        let (p, _) = model(&g, "http://localhost:1/v1", "a", Some(caps_all())).await;
        let m = Arc::new(MockProvider::new("a", Locality::Local).on("test_echo@0", [MockReply::Text("x".into())]));
        g.gw.set_factory(Arc::new(MockFactory::one(&p, m.clone())));
        let e = g.gw.call(call(&g, "test_echo", "x"), None).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(ref s) if s.contains("turned off")), "{e:?}");
        assert_eq!(m.requests().len(), 0);
        assert_eq!(outcomes(&g.pool).await, ["denied_feature_off"]);
    }

    #[tokio::test]
    async fn no_model_is_a_clear_message() {
        let g = setup().await;
        turn_on(&g, "test_echo", None, None).await;
        let e = g.gw.call(call(&g, "test_echo", "x"), None).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(ref s) if s.contains("No AI model is set up")), "{e:?}");
        assert_eq!(outcomes(&g.pool).await, ["denied_no_model"]);
    }

    #[tokio::test]
    async fn blocked_pii_never_calls_provider() {
        let g = setup().await;
        let (p, _) = model(&g, "http://localhost:1/v1", "a", Some(caps_all())).await;
        let m = Arc::new(MockProvider::new("a", Locality::Local).on("test_echo@0", [MockReply::Text("x".into())]));
        g.gw.set_factory(Arc::new(MockFactory::one(&p, m.clone())));
        turn_on(&g, "test_echo", None, None).await;
        fn inject(r: &mut ChatRequest) {
            r.messages.push(Message::user("Eli"));
        }
        *g.gw.tamper.write().unwrap() = Some(inject);
        let e = g.gw.call(call(&g, "test_echo", "x"), None).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(ref s) if s.contains("private details")), "{e:?}");
        assert_eq!(m.requests().len(), 0);
        assert_eq!(outcomes(&g.pool).await, ["blocked_pii"]);
    }

    #[tokio::test]
    async fn no_real_name_through_gateway() {
        let g = setup().await;
        let (p, _) = model(&g, "http://localhost:1/v1", "a", Some(caps_all())).await;
        let m = Arc::new(
            MockProvider::new("a", Locality::Local).on("test_echo@0", [MockReply::Text("Student A did well.".into())]),
        );
        g.gw.set_factory(Arc::new(MockFactory::one(&p, m.clone())));
        turn_on(&g, "test_echo", None, None).await;
        let mut c = call(&g, "test_echo", "How did Eli do? June helped.");
        c.subjects = vec![g.eli.clone()];
        let r = g.gw.call(c, None).await.unwrap();
        let sent = m.seen_text();
        assert!(!sent.contains("Eli") && !sent.contains("June"), "{sent}");
        assert_eq!(r.output, json!("Eli did well."));
        assert!(r.provenance.warnings.is_empty());
    }

    /// S350: an answer names its log row, so a caller that withholds it can say why there; a
    /// repaired answer names the row of the call that answered.
    #[tokio::test]
    async fn result_names_its_log_row() {
        let g = setup().await;
        let (p, _) = model(&g, "http://localhost:1/v1", "a", Some(caps_all())).await;
        let m = Arc::new(MockProvider::new("a", Locality::Local).on("test_echo@0", [MockReply::Text("x".into())]));
        g.gw.set_factory(Arc::new(MockFactory::one(&p, m)));
        turn_on(&g, "test_echo", None, None).await;
        let r = g.gw.call(call(&g, "test_echo", "x"), None).await.unwrap();
        let id = r.log_id.clone().expect("a log row");
        let outcome: String = sqlx::query_scalar("SELECT outcome FROM ai_call_log WHERE id=?")
            .bind(&id)
            .fetch_one(&g.pool)
            .await
            .unwrap();
        assert_eq!(outcome, "ok");
        assert!(ledger::set_outcome(&g.pool, &g.actor.household_id, &id, "blocked_answer").await.unwrap());
        assert_eq!(outcomes(&g.pool).await, ["blocked_answer"]);
        assert!(
            !ledger::set_outcome(&g.pool, "another-household", &id, "blocked_long").await.unwrap(),
            "only this household's row"
        );
        assert!(
            !ledger::set_outcome(&g.pool, &g.actor.household_id, &id, "blocked_long").await.unwrap(),
            "only an answer"
        );
        let (g, _) = json_setup(
            vec![MockReply::InvalidJson("{\"sum\": \"five\"}".into()), MockReply::Json(json!({ "sum": 5 }))],
            caps_all(),
            "test_json",
        )
        .await;
        let r = g.gw.call(json_call(&g, Fallback::Fail), None).await.unwrap();
        let outcome: String = sqlx::query_scalar("SELECT outcome FROM ai_call_log WHERE id=?")
            .bind(r.log_id.unwrap())
            .fetch_one(&g.pool)
            .await
            .unwrap();
        assert_eq!(outcome, "repaired");
    }

    #[tokio::test]
    async fn output_name_adds_warning() {
        let g = setup().await;
        let (p, _) = model(&g, "http://localhost:1/v1", "a", Some(caps_all())).await;
        let m = Arc::new(
            MockProvider::new("a", Locality::Local).on("test_echo@0", [MockReply::Text("June did well.".into())]),
        );
        g.gw.set_factory(Arc::new(MockFactory::one(&p, m)));
        turn_on(&g, "test_echo", None, None).await;
        let r = g.gw.call(call(&g, "test_echo", "How did they do?"), None).await.unwrap();
        assert_eq!(r.provenance.warnings, ["possible_real_name"]);
    }

    #[tokio::test]
    async fn inline_probe_on_first_use() {
        let g = setup().await;
        let (p, model_id) = model(&g, "http://localhost:1/v1", "mock-small", None).await;
        let m = Arc::new(
            crate::ai::probe::tests::good_replies(MockProvider::new("a", Locality::Local))
                .on("test_echo@0", [MockReply::Text("probed and answered".into())]),
        );
        g.gw.set_factory(Arc::new(MockFactory::one(&p, m.clone())));
        turn_on(&g, "test_echo", None, None).await;
        let r = g.gw.call(call(&g, "test_echo", "x"), None).await.unwrap();
        assert_eq!(r.output, json!("probed and answered"));
        let probed: Option<String> = sqlx::query_scalar("SELECT probed_at FROM ai_model WHERE id=?")
            .bind(&model_id)
            .fetch_one(&g.pool)
            .await
            .unwrap();
        assert!(probed.is_some());
        assert_eq!(m.requests().len(), 4, "three probe requests, then the call");
        // Without allow_probe, an unprobed model is refused.
        let g2 = setup().await;
        model(&g2, "http://localhost:1/v1", "mock-small", None).await;
        turn_on(&g2, "test_echo", None, None).await;
        let mut c = call(&g2, "test_echo", "x");
        c.allow_probe = false;
        assert!(
            matches!(g2.gw.call(c, None).await, Err(CoreError::Unavailable(ref s)) if s.contains("hasn't been checked"))
        );
    }

    #[tokio::test]
    async fn deadline_stops_hang() {
        let g = setup().await;
        let (p, _) = model(&g, "http://localhost:1/v1", "a", Some(caps_all())).await;
        let m = Arc::new(MockProvider::new("a", Locality::Local).on("test_echo@0", [MockReply::Hang]));
        g.gw.set_factory(Arc::new(MockFactory::one(&p, m)));
        turn_on(&g, "test_echo", None, None).await;
        let mut c = call(&g, "test_echo", "x");
        // Long enough that a loaded test run still reaches the send before the deadline (an
        // already-passed deadline sends nothing and logs nothing); the mock then hangs.
        c.deadline = Some(Instant::now() + Duration::from_millis(1500));
        let start = Instant::now();
        let e = g.gw.call(c, None).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(ref s) if s.contains("in time")), "{e:?}");
        assert!(start.elapsed() < Duration::from_secs(6));
        assert_eq!(outcomes(&g.pool).await, ["timeout"]);
    }

    #[tokio::test]
    async fn stream_deltas_restored() {
        let g = setup().await;
        let (p, _) = model(&g, "http://localhost:1/v1", "a", Some(caps_all())).await;
        let pieces = ["Hel", "lo Stu", "dent A"].map(String::from).to_vec();
        let m = Arc::new(MockProvider::new("a", Locality::Local).on("test_echo@0", [MockReply::Stream(pieces)]));
        g.gw.set_factory(Arc::new(MockFactory::one(&p, m)));
        turn_on(&g, "test_echo", None, None).await;
        let mut c = call(&g, "test_echo", "Say hello to Eli");
        c.stream = true;
        let id = g.gw.start(c, |r| async move { Ok(r.output) }).unwrap();
        let mut after = 0;
        let mut texts = vec![];
        loop {
            let s = g.gw.runs.poll(&g.actor, &id, after, Duration::from_secs(2)).await.unwrap();
            after = s.seq;
            texts.push(s.text.clone());
            if s.done {
                assert_eq!(s.result, Some(json!("Hello Eli")));
                break;
            }
        }
        assert!(texts.iter().all(|t| !t.contains("Stu")), "{texts:?}");
        assert!(texts.iter().any(|t| t == "Hello Eli"));
    }

    #[test]
    fn labels_in_plain_words() {
        assert_eq!(label(&FeatureRef::Spec(lookup("weekly_digest").unwrap())), "Weekly digest");
        assert_eq!(label(&FeatureRef::Plugin { plugin_id: "x".into() }), "This plugin's AI request");
    }

    /// Only the gateway and the probe seal requests (outside tests).
    #[test]
    fn only_the_gateway_and_probe_seal_requests() {
        // Every file under src/ai, sub-modules (speech/) included.
        let mut files = vec![];
        let mut dirs = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ai")];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(&d).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() { dirs.push(p) } else { files.push(p) }
            }
        }
        assert!(files.iter().any(|p| p.ends_with("speech/run.rs") || p.ends_with("speech\\run.rs")));
        for path in files {
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            let text = std::fs::read_to_string(&path).unwrap();
            let code = text.split("#[cfg(test)]\nmod tests").next().unwrap();
            let code = code.split("#[cfg(test)]\npub(crate) mod tests").next().unwrap();
            let sealing =
                code.lines().filter(|l| l.contains("Cleared::new(") && !l.trim_start().starts_with("//")).count();
            let allowed = matches!(name.as_str(), "gateway.rs" | "probe.rs" | "provider.rs");
            assert!(sealing == 0 || allowed, "{name} seals a request");
        }
    }

    // ---- S296: validation and repair

    fn sum_schema() -> Value {
        json!({ "type": "object", "properties": { "sum": { "type": "integer" } }, "required": ["sum"] })
    }

    fn json_call(g: &G, fallback: Fallback) -> AiCall {
        let mut c = call(g, "test_json", "What is 2 + 3?");
        c.output = OutputSpec::Json { schema: sum_schema(), fallback };
        c
    }

    async fn json_setup(replies: Vec<MockReply>, caps: Caps, feature: &str) -> (G, Arc<MockProvider>) {
        let g = setup().await;
        let (p, _) = model(&g, "http://localhost:1/v1", "a", Some(caps)).await;
        let m = Arc::new(MockProvider::new("a", Locality::Local).on(&format!("{feature}@0"), replies));
        g.gw.set_factory(Arc::new(MockFactory::one(&p, m.clone())));
        turn_on(&g, feature, None, None).await;
        (g, m)
    }

    fn last_user_text(r: &ChatRequest) -> String {
        match r.messages.last().unwrap().parts.last().unwrap() {
            Part::Text(t) => t.clone(),
            _ => String::new(),
        }
    }

    #[tokio::test]
    async fn invalid_then_valid_repaired() {
        let (g, m) = json_setup(
            vec![MockReply::InvalidJson("{\"sum\": \"five\"}".into()), MockReply::Json(json!({ "sum": 5 }))],
            caps_all(),
            "test_json",
        )
        .await;
        let r = g.gw.call(json_call(&g, Fallback::Fail), None).await.unwrap();
        assert_eq!((r.output.clone(), r.repaired), (json!({ "sum": 5 }), true));
        let reqs = m.requests();
        assert_eq!(reqs.len(), 2);
        let repair = last_user_text(&reqs[1]);
        assert!(repair.contains("/sum") && repair.contains("{\"sum\": \"five\"}"), "{repair}");
        assert_eq!(reqs[1].messages.last().unwrap().role, Role::User, "a user turn, never a prefilled answer");
        assert_eq!(outcomes(&g.pool).await, ["invalid_output", "repaired"]);
    }

    #[tokio::test]
    async fn twice_invalid_fail() {
        let (g, m) = json_setup(vec![MockReply::InvalidJson("nope".into())], caps_all(), "test_json").await;
        let e = g.gw.call(json_call(&g, Fallback::Fail), None).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(ref s) if s.contains("couldn't be used")), "{e:?}");
        assert_eq!(m.requests().len(), 2, "no third call");
        assert_eq!(outcomes(&g.pool).await, ["invalid_output", "invalid_output"]);
    }

    #[tokio::test]
    async fn twice_invalid_text() {
        let (g, _) =
            json_setup(vec![MockReply::InvalidJson("The sum is five, Student A.".into())], caps_all(), "test_json")
                .await;
        let mut c = json_call(&g, Fallback::Text);
        c.prompt = PromptInput::Messages { system: None, messages: vec![Message::user("Eli asks: what is 2 + 3?")] };
        let r = g.gw.call(c, None).await.unwrap();
        assert_eq!(r.output, json!({ "text": "The sum is five, Eli.", "unstructured": true }));
        assert_eq!(outcomes(&g.pool).await, ["invalid_output", "fallback_text"]);
    }

    #[tokio::test]
    async fn twice_invalid_simpler_schema() {
        let simple =
            json!({ "type": "object", "properties": { "answer": { "type": "string" } }, "required": ["answer"] });
        let (g, m) = json_setup(
            vec![
                MockReply::InvalidJson("nope".into()),
                MockReply::InvalidJson("still nope".into()),
                MockReply::Json(json!({ "answer": "5" })),
            ],
            caps_all(),
            "test_json",
        )
        .await;
        let r = g.gw.call(json_call(&g, Fallback::Schema(simple.clone())), None).await.unwrap();
        assert_eq!(r.output, json!({ "answer": "5" }));
        let reqs = m.requests();
        assert_eq!(reqs.len(), 3);
        assert_eq!(reqs[2].output, OutputFormat::JsonSchema { name: "output".into(), schema: simple });
        assert_eq!(outcomes(&g.pool).await, ["invalid_output", "invalid_output", "fallback_schema"]);
    }

    #[tokio::test]
    async fn fenced_json_accepted() {
        let (g, m) =
            json_setup(vec![MockReply::Text("```json\n{\"sum\": 5}\n```".into())], caps_all(), "test_json").await;
        let r = g.gw.call(json_call(&g, Fallback::Fail), None).await.unwrap();
        assert_eq!((r.output, r.repaired), (json!({ "sum": 5 }), false));
        assert_eq!(m.requests().len(), 1);
    }

    #[tokio::test]
    async fn bad_schema_invalid_before_any_call() {
        let (g, m) = json_setup(vec![MockReply::Json(json!({ "sum": 5 }))], caps_all(), "test_json").await;
        let mut c = json_call(&g, Fallback::Fail);
        c.output = OutputSpec::Json { schema: json!({ "type": 12 }), fallback: Fallback::Fail };
        assert!(matches!(g.gw.call(c, None).await, Err(CoreError::Invalid { .. })));
        assert_eq!(m.requests().len(), 0);
    }

    #[tokio::test]
    async fn refusal_never_repaired() {
        let (g, m) = json_setup(vec![MockReply::Refusal("no".into())], caps_all(), "test_json").await;
        assert!(g.gw.call(json_call(&g, Fallback::Text), None).await.is_err());
        assert_eq!(m.requests().len(), 1);
        assert_eq!(outcomes(&g.pool).await, ["refused"]);
    }

    #[tokio::test]
    async fn max_tokens_with_schema_counts_invalid() {
        let (g, m) = json_setup(
            vec![MockReply::Truncated("{\"sum\": 5}".into()), MockReply::Json(json!({ "sum": 5 }))],
            caps_all(),
            "test_json",
        )
        .await;
        let r = g.gw.call(json_call(&g, Fallback::Fail), None).await.unwrap();
        assert!(r.repaired);
        assert!(last_user_text(&m.requests()[1]).contains("length limit"));
    }

    #[tokio::test]
    async fn schema_in_prompt_when_model_lacks_json_schema() {
        let weak = Caps { json_schema: false, ..caps_all() };
        let (g, m) = json_setup(vec![MockReply::Json(json!({ "sum": 5 }))], weak, "test_echo").await;
        let mut c = call(&g, "test_echo", "What is 2 + 3?");
        c.output = OutputSpec::Json { schema: sum_schema(), fallback: Fallback::Fail };
        assert_eq!(g.gw.call(c, None).await.unwrap().output, json!({ "sum": 5 }));
        let sent = &m.requests()[0];
        assert_eq!(sent.output, OutputFormat::Text);
        assert!(sent.system.as_deref().unwrap().contains("JSON Schema"));
    }

    // ---- S297: prompt templates

    fn library() -> PromptLibrary {
        PromptLibrary::from_dir(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ai/prompts/good"),
        )
        .unwrap()
    }

    fn template_call(g: &G, input: Value) -> AiCall {
        let mut c = call(g, "test_json", "");
        c.prompt = PromptInput::Template { feature: "test_json".into(), input, images: vec![], turns: vec![] };
        c
    }

    #[tokio::test]
    async fn a_template_renders_with_its_schema_and_version() {
        let (g, m) = json_setup(vec![MockReply::Json(json!({ "sum": 5 }))], caps_all(), "test_json").await;
        let m2 =
            Arc::new(MockProvider::new("a", Locality::Local).on("test_json@2", [MockReply::Json(json!({ "sum": 5 }))]));
        let p = sqlx::query_scalar::<_, String>("SELECT id FROM ai_provider").fetch_one(&g.pool).await.unwrap();
        g.gw.set_factory(Arc::new(MockFactory::one(&p, m2.clone())));
        drop(m);
        g.gw.set_prompts(library());
        let input = json!({ "grade_label": "5th grade", "problem": { "a": 2, "b": 3 }, "notes": "Eli likes trains" });
        let r = g.gw.call(template_call(&g, input), None).await.unwrap();
        assert_eq!(r.output, json!({ "sum": 5 }));
        assert_eq!(r.provenance.prompt_version.as_deref(), Some("test_json@2"));
        let sent = &m2.requests()[0];
        assert_eq!(sent.max_tokens, 512);
        assert!(matches!(sent.output, OutputFormat::JsonSchema { .. }));
        let text = last_user_text(sent);
        assert!(text.contains("<data>\nStudent A likes trains\n</data>"), "rendered, then masked: {text}");
    }

    /// S340: a tool call is a turn of its own (logged, never schema-checked, never cached); the
    /// next call carries the tool turns after the template's message, and with tools the schema
    /// goes in the system note, never as a native format (a grammar would block the tool call).
    #[tokio::test]
    async fn tool_turn_skips_the_schema_and_is_never_cached() {
        let (g, m) = json_setup(vec![], caps_all(), "test_json").await;
        let m2 = Arc::new(MockProvider::new("a", Locality::Local).on(
            "test_json@2",
            [MockReply::ToolCall { name: "add".into(), args: json!({ "a": 1 }) }, MockReply::Json(json!({ "sum": 5 }))],
        ));
        let p = sqlx::query_scalar::<_, String>("SELECT id FROM ai_provider").fetch_one(&g.pool).await.unwrap();
        g.gw.set_factory(Arc::new(MockFactory::one(&p, m2.clone())));
        drop(m);
        g.gw.set_prompts(library());
        let input = json!({ "grade_label": "5th grade", "problem": { "a": 2, "b": 3 }, "notes": "none" });
        let mut c = template_call(&g, input);
        c.tools = vec![ToolSpec {
            name: "add".into(),
            description: "Add two numbers".into(),
            parameters: json!({ "type": "object", "properties": { "a": { "type": "integer" } } }),
        }];
        let r = g.gw.call(c.clone(), None).await.unwrap();
        assert_eq!((r.tool_calls.len(), r.output.clone(), r.cached), (1, Value::Null, false));
        assert_eq!(r.tool_calls[0].arguments, Some(json!({ "a": 1 })));
        assert_eq!(outcomes(&g.pool).await, ["ok"]);
        let cached: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_cache").fetch_one(&g.pool).await.unwrap();
        assert_eq!(cached, 0, "a tool turn is never cached");

        let PromptInput::Template { turns, .. } = &mut c.prompt else { unreachable!() };
        turns.push(Message {
            role: Role::Assistant,
            parts: vec![Part::ToolUse { id: "call_1".into(), name: "add".into(), input: json!({ "a": 1 }) }],
        });
        turns.push(Message {
            role: Role::User,
            parts: vec![Part::ToolResult { id: "call_1".into(), content: "5".into(), is_error: false }],
        });
        let r2 = g.gw.call(c, None).await.unwrap();
        assert_eq!(r2.output, json!({ "sum": 5 }), "the final turn is checked against the schema");
        assert_eq!(outcomes(&g.pool).await, ["ok", "ok"]);
        let reqs = m2.requests();
        assert_eq!(reqs.len(), 2);
        assert_eq!(reqs[1].messages.len(), 3, "the template's message, then the two tool turns");
        assert!(matches!(reqs[1].messages[1].parts[0], Part::ToolUse { .. }));
        assert!(matches!(reqs[1].messages[2].parts[0], Part::ToolResult { .. }));
        for req in &reqs {
            assert_eq!(req.output, OutputFormat::Text, "with tools, never a native schema");
            assert!(req.system.as_deref().unwrap().contains("When you have what you need, answer with JSON only"));
        }
    }

    #[tokio::test]
    async fn version_bump_changes_input_hash() {
        let req = ChatRequest {
            meta: RequestMeta { prompt_key: "k".into(), feature_key: "f".into() },
            model: "m".into(),
            system: None,
            messages: vec![Message::user("x")],
            tools: vec![],
            output: OutputFormat::Text,
            max_tokens: 10,
            timeout: Duration::from_secs(1),
        };
        let a = input_hash("f", Some("f@1"), ("p", "u"), &req);
        assert_ne!(a, input_hash("f", Some("f@2"), ("p", "u"), &req));
        assert_ne!(a, input_hash("f", Some("f@1"), ("p2", "u"), &req));
        assert_ne!(a, input_hash("f", Some("f@1"), ("p", "u2"), &req), "the same provider at another address");
        assert_ne!(a, input_hash("f", Some("f@1"), ("p", "u"), &ChatRequest { model: "m2".into(), ..req.clone() }));
        assert_eq!(a, input_hash("f", Some("f@1"), ("p", "u"), &req));
    }

    #[tokio::test]
    async fn a_template_must_match_the_feature_and_its_input_schema() {
        let (g, m) = json_setup(vec![MockReply::Json(json!({ "sum": 5 }))], caps_all(), "test_json").await;
        g.gw.set_prompts(library());
        let bad = json!({ "grade_label": 5 });
        assert!(matches!(g.gw.call(template_call(&g, bad), None).await, Err(CoreError::Invalid { .. })));
        turn_on(&g, "test_echo", None, None).await;
        let mut other = template_call(&g, json!({}));
        other.feature = FeatureRef::Spec(lookup("test_echo").unwrap());
        assert!(matches!(g.gw.call(other, None).await, Err(CoreError::Invalid { .. })));
        assert_eq!(m.requests().len(), 0);
    }

    // ---- S298: cache, budget, log

    /// A cloud model with prices (cents per million tokens) and an optional provider budget.
    async fn cloud_model(
        g: &G,
        price: Option<(i64, i64)>,
        provider_budget: Option<i64>,
        reply: MockReply,
    ) -> (String, Arc<MockProvider>) {
        let (p, m) = model(g, "https://api.example.com/v1", "Anthropic API", Some(caps_all())).await;
        sqlx::query("UPDATE ai_model SET price_in_cents_per_mtok=?, price_out_cents_per_mtok=? WHERE id=?")
            .bind(price.map(|x| x.0))
            .bind(price.map(|x| x.1))
            .bind(&m)
            .execute(&g.pool)
            .await
            .unwrap();
        sqlx::query("UPDATE ai_provider SET monthly_budget_cents=? WHERE id=?")
            .bind(provider_budget)
            .bind(&p)
            .execute(&g.pool)
            .await
            .unwrap();
        let mock = Arc::new(MockProvider::new("c", Locality::Cloud).on("test_echo@0", [reply]));
        g.gw.set_factory(Arc::new(MockFactory::one(&p, mock.clone())));
        turn_on(g, "test_echo", Some(DataClass::D1), None).await;
        (p, mock)
    }

    async fn spend(g: &G, provider: &str, feature: &str, microcents: i64) {
        sqlx::query(
            "INSERT INTO ai_call_log (id, at, household_id, actor, feature_key, data_class, provider_id, cost_microcents, outcome)
             VALUES (?, ?, ?, 'user:x', ?, 'D1', ?, ?, 'ok')",
        )
        .bind(crate::ids::new_id())
        .bind(time::now_iso())
        .bind(&g.actor.household_id)
        .bind(feature)
        .bind(provider)
        .bind(microcents)
        .execute(&g.pool)
        .await
        .unwrap();
    }

    /// S298 check: an exhausted budget is a clear "unavailable", and nothing is sent.
    #[tokio::test]
    async fn budget_exceeded_is_unavailable_with_clear_message() {
        let g = setup().await;
        let (p, mock) = cloud_model(&g, Some((300, 1500)), Some(5), MockReply::Text("hi".into())).await;
        spend(&g, &p, "test_echo", 5_000_000).await;
        let e = g.gw.call(call(&g, "test_echo", "Hello"), None).await.unwrap_err();
        let CoreError::Unavailable(m) = e else { panic!("{e:?}") };
        assert!(m.contains("Anthropic API") && m.contains("$0.05 of $0.05") && m.contains("It resets on"), "{m}");
        assert_eq!(mock.requests().len(), 0);
        let denied: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_call_log WHERE outcome='denied_budget'")
            .fetch_one(&g.pool)
            .await
            .unwrap();
        assert_eq!(denied, 1);
    }

    #[tokio::test]
    async fn feature_budget_same() {
        let g = setup().await;
        let (p, mock) = cloud_model(&g, Some((300, 1500)), None, MockReply::Text("hi".into())).await;
        let s = FeatureSetting {
            enabled: true,
            allow_cloud: Some(DataClass::D1),
            model_id: None,
            monthly_budget_cents: Some(2),
        };
        save_setting(&g.pool, &g.actor, "test_echo", &s).await.unwrap();
        spend(&g, &p, "test_echo", 2_000_000).await;
        let e = g.gw.call(call(&g, "test_echo", "Hello"), None).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(ref m) if m.contains("Test echo")), "{e:?}");
        assert_eq!(mock.requests().len(), 0);
    }

    #[tokio::test]
    async fn local_ignores_budget() {
        let g = setup().await;
        let (p, _) = model(&g, "http://localhost:1/v1", "a", Some(caps_all())).await;
        sqlx::query("UPDATE ai_provider SET monthly_budget_cents=0 WHERE id=?")
            .bind(&p)
            .execute(&g.pool)
            .await
            .unwrap();
        let m = Arc::new(MockProvider::new("a", Locality::Local).on("test_echo@0", [MockReply::Text("free".into())]));
        g.gw.set_factory(Arc::new(MockFactory::one(&p, m)));
        turn_on(&g, "test_echo", None, None).await;
        assert_eq!(g.gw.call(call(&g, "test_echo", "x"), None).await.unwrap().output, json!("free"));
    }

    #[tokio::test]
    async fn budget_without_price_refused() {
        let g = setup().await;
        let (_, mock) = cloud_model(&g, None, Some(500), MockReply::Text("hi".into())).await;
        let e = g.gw.call(call(&g, "test_echo", "Hello"), None).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(ref m) if m.contains("price")), "{e:?}");
        assert_eq!(mock.requests().len(), 0);
    }

    /// Ten calls at once against a budget that holds three: exactly three are sent.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ten_concurrent_calls_budget_for_three_sends_three() {
        let g = setup().await;
        // Each call can cost at most 256 tokens × 1200 = 307,200 microcents; the budget is 1¢.
        let (_, mock) = cloud_model(&g, Some((0, 1200)), Some(1), MockReply::Hang).await;
        let mut handles = vec![];
        for _ in 0..10 {
            let gw = g.gw.clone();
            let mut c = call(&g, "test_echo", "Hello");
            c.deadline = Some(Instant::now() + Duration::from_millis(500));
            handles.push(tokio::spawn(async move { gw.call(c, None).await }));
        }
        for h in handles {
            let _ = h.await.unwrap();
        }
        assert_eq!(mock.requests().len(), 3);
        let denied: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_call_log WHERE outcome='denied_budget'")
            .fetch_one(&g.pool)
            .await
            .unwrap();
        assert_eq!(denied, 7);
    }

    #[tokio::test]
    async fn actual_cost_replaces_estimate() {
        let g = setup().await;
        let usage = Usage { input_tokens: Some(1000), output_tokens: Some(100) };
        let (_, _) = cloud_model(
            &g,
            Some((300, 1500)),
            Some(100),
            MockReply::Usage(Box::new(MockReply::Text("hi".into())), usage),
        )
        .await;
        g.gw.call(call(&g, "test_echo", "Hello"), None).await.unwrap();
        let (cost, cents): (i64, i64) =
            sqlx::query_as("SELECT cost_microcents, cost_cents FROM ai_call_log WHERE outcome='ok'")
                .fetch_one(&g.pool)
                .await
                .unwrap();
        assert_eq!((cost, cents), (1000 * 300 + 100 * 1500, 1));
    }

    #[tokio::test]
    async fn cache_hit_skips_provider() {
        let g = setup().await;
        let (p, _) = model(&g, "http://localhost:1/v1", "a", Some(caps_all())).await;
        let m = Arc::new(
            MockProvider::new("a", Locality::Local).on("test_echo@0", [MockReply::Text("Student A, hello".into())]),
        );
        g.gw.set_factory(Arc::new(MockFactory::one(&p, m.clone())));
        turn_on(&g, "test_echo", None, None).await;
        let first = g.gw.call(call(&g, "test_echo", "Greet Eli"), None).await.unwrap();
        let again = g.gw.call(call(&g, "test_echo", "Greet Eli"), None).await.unwrap();
        assert_eq!((first.cached, again.cached), (false, true));
        assert_eq!(again.output, json!("Eli, hello"), "names restored from the masked copy");
        assert_eq!(m.requests().len(), 1);
        assert_eq!(outcomes(&g.pool).await, ["ok", "cache_hit"]);
        let kept: String = sqlx::query_scalar("SELECT output_json FROM ai_cache").fetch_one(&g.pool).await.unwrap();
        assert!(!kept.contains("Eli"), "the cache keeps the masked answer: {kept}");
        // The same provider moved to another address (its Edit, ADR-164) is asked again: the server
        // there may have other models under the same names.
        sqlx::query("UPDATE ai_provider SET base_url='http://192.168.1.20:11434/v1' WHERE id=?")
            .bind(&p)
            .execute(&g.pool)
            .await
            .unwrap();
        let moved = g.gw.call(call(&g, "test_echo", "Greet Eli"), None).await.unwrap();
        assert!(!moved.cached);
        assert_eq!(m.requests().len(), 2);
        // Student work (D2) is never cached.
        let m2 = Arc::new(MockProvider::new("a", Locality::Local).on("test_guardian@0", [MockReply::Text("x".into())]));
        g.gw.set_factory(Arc::new(MockFactory::one(&p, m2)));
        turn_on(&g, "test_guardian", None, None).await;
        g.gw.call(call(&g, "test_guardian", "y"), None).await.unwrap();
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_cache").fetch_one(&g.pool).await.unwrap();
        assert_eq!(n, 2, "the answers from both addresses, none for the student work");
    }

    #[tokio::test]
    async fn disabled_feature_gets_no_cache() {
        let g = setup().await;
        let (p, _) = model(&g, "http://localhost:1/v1", "a", Some(caps_all())).await;
        let m = Arc::new(MockProvider::new("a", Locality::Local).on("test_echo@0", [MockReply::Text("hi".into())]));
        g.gw.set_factory(Arc::new(MockFactory::one(&p, m)));
        turn_on(&g, "test_echo", None, None).await;
        g.gw.call(call(&g, "test_echo", "x"), None).await.unwrap();
        save_setting(&g.pool, &g.actor, "test_echo", &FeatureSetting::default()).await.unwrap();
        let e = g.gw.call(call(&g, "test_echo", "x"), None).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(ref s) if s.contains("turned off")), "{e:?}");
    }

    // ---- S335: images with templates

    const PNG: &[u8] = include_bytes!("../../../../fixtures/uploads/tiny.png");

    fn png(bytes: &[u8]) -> Part {
        Part::Image { media_type: "image/png".into(), data: bytes.to_vec() }
    }

    /// A code-built template for `test_vision` (D1, vision tier, needs images).
    fn vision_library() -> PromptLibrary {
        let mut lib = PromptLibrary::default();
        lib.insert(crate::ai::prompts::Template {
            feature: "test_vision".into(),
            version: 1,
            tier: crate::ai::Tier::Vision,
            data_class: DataClass::D1,
            input_schema: json!({ "type": "object", "additionalProperties": false, "required": ["what"],
                                  "properties": { "what": { "type": "string" } } }),
            output_schema: None,
            fallback: Fallback::Fail,
            max_tokens: 64,
            plugins: false,
            body: "Read {{what}} in the photo above.".into(),
        });
        lib.insert(crate::ai::prompts::Template {
            feature: "test_echo".into(),
            version: 1,
            tier: crate::ai::Tier::Small,
            data_class: DataClass::D1,
            input_schema: json!({ "type": "object", "additionalProperties": false, "required": ["what"],
                                  "properties": { "what": { "type": "string" } } }),
            output_schema: None,
            fallback: Fallback::Fail,
            max_tokens: 64,
            plugins: false,
            body: "Echo {{what}}.".into(),
        });
        lib
    }

    fn vision_call(g: &G, feature: &str, images: Vec<Part>) -> AiCall {
        let mut c = call(g, feature, "");
        c.prompt = PromptInput::Template {
            feature: feature.into(),
            input: json!({ "what": "the answer" }),
            images,
            turns: vec![],
        };
        c
    }

    /// A vision model (`url`), `test_vision` and `test_echo` on (cloud allowed up to D1), the code
    /// templates, and a mock answering "7/12".
    async fn vision_setup(url: &str, caps: Caps) -> (G, String, String, Arc<MockProvider>) {
        let g = setup().await;
        let (p, m) = model(&g, url, "vision-m", Some(caps)).await;
        let locality = if url.starts_with("https://") { Locality::Cloud } else { Locality::Local };
        let mock = Arc::new(
            MockProvider::new("v", locality)
                .on("test_vision@1", [MockReply::Text("7/12".into())])
                .on("test_echo@1", [MockReply::Text("7/12".into())]),
        );
        g.gw.set_factory(Arc::new(MockFactory::one(&p, mock.clone())));
        g.gw.set_prompts(vision_library());
        turn_on(&g, "test_vision", Some(DataClass::D1), None).await;
        turn_on(&g, "test_echo", Some(DataClass::D1), None).await;
        (g, p, m, mock)
    }

    #[tokio::test]
    async fn template_images_reach_the_model_before_the_text() {
        let (g, _, _, mock) = vision_setup("http://localhost:1/v1", caps_all()).await;
        let jpeg = Part::Image { media_type: "image/jpeg".into(), data: vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3] };
        let r = g.gw.call(vision_call(&g, "test_vision", vec![png(PNG), jpeg.clone()]), None).await.unwrap();
        assert_eq!(r.output, json!("7/12"));
        assert_eq!(r.provenance.prompt_version.as_deref(), Some("test_vision@1"));
        let sent = &mock.requests()[0];
        assert_eq!(sent.messages.len(), 1);
        assert_eq!(
            sent.messages[0].parts,
            vec![png(PNG), jpeg, Part::Text("Read the answer in the photo above.".into())],
            "the real bytes, in order, then the rendered text"
        );
    }

    #[tokio::test]
    async fn template_images_need_an_images_feature() {
        let (g, _, _, mock) = vision_setup("http://localhost:1/v1", caps_all()).await;
        let e = g.gw.call(vision_call(&g, "test_echo", vec![png(PNG)]), None).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "images"), "{e:?}");
        let text = Part::Text("not an image".into());
        let e = g.gw.call(vision_call(&g, "test_vision", vec![text]), None).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "images"), "{e:?}");
        assert!(mock.requests().is_empty(), "nothing was sent");
    }

    #[test]
    fn images_are_hashed_not_serialized() {
        let big: Vec<u8> = (0..1_000_000u32).map(|i| (i % 251) as u8).collect();
        let mut other = big.clone();
        other[500_000] ^= 1;
        let req = |bytes: &[u8]| ChatRequest {
            meta: RequestMeta { prompt_key: "k".into(), feature_key: "f".into() },
            model: "m".into(),
            system: None,
            messages: vec![Message { role: Role::User, parts: vec![png(bytes), Part::Text("Read it".into())] }],
            tools: vec![],
            output: OutputFormat::Text,
            max_tokens: 10,
            timeout: Duration::from_secs(1),
        };
        let a = input_hash("f", Some("f@1"), ("p", "u"), &req(&big));
        assert_eq!(a, input_hash("f", Some("f@1"), ("p", "u"), &req(&big)), "the same photo, the same hash");
        assert_ne!(a, input_hash("f", Some("f@1"), ("p", "u"), &req(&other)), "one byte changed, another hash");
        let scanned = serde_json::to_string(&image_free(&req(&big).messages)).unwrap();
        assert!(scanned.len() < 10_000, "the scan reads text, not a megabyte of numbers: {}", scanned.len());
        assert!(scanned.contains("Read it"));
        assert_eq!(images_in(&req(&big).messages), 1);
    }

    /// A 4 MB photo is estimated as one image, not as millions of characters: within a budget that
    /// holds the per-image estimate it is sent; below that estimate it is denied.
    #[tokio::test]
    async fn image_cost_is_estimated_per_image() {
        let photo: Vec<u8> = vec![7; 4 * 1024 * 1024];
        // 300¢ in / 1500¢ out per Mtok: (≈6,500 chars / 4) × 300 + 64 × 1500 ≈ 0.6¢ at most.
        let (g, p, m, mock) = vision_setup("https://api.example.com/v1", caps_all()).await;
        sqlx::query("UPDATE ai_model SET price_in_cents_per_mtok=300, price_out_cents_per_mtok=1500 WHERE id=?")
            .bind(&m)
            .execute(&g.pool)
            .await
            .unwrap();
        sqlx::query("UPDATE ai_provider SET monthly_budget_cents=1 WHERE id=?")
            .bind(&p)
            .execute(&g.pool)
            .await
            .unwrap();
        let r = g.gw.call(vision_call(&g, "test_vision", vec![png(&photo)]), None).await.unwrap();
        assert_eq!(r.output, json!("7/12"));
        assert_eq!(mock.requests().len(), 1);

        // Three photos are more than a cent's estimate.
        let e =
            g.gw.call(vision_call(&g, "test_vision", vec![png(&photo), png(&photo), png(&photo)]), None)
                .await
                .unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(_)), "{e:?}");
        assert_eq!(mock.requests().len(), 1, "nothing more was sent");
        assert_eq!(outcomes(&g.pool).await, ["ok", "denied_budget"]);
    }

    #[tokio::test]
    async fn missing_images_cap_is_refused() {
        let text_only = Caps { images: false, ..caps_all() };
        let (g, _, _, mock) = vision_setup("http://localhost:1/v1", text_only).await;
        let e = g.gw.call(vision_call(&g, "test_vision", vec![png(PNG)]), None).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(_)), "{e:?}");
        assert!(mock.requests().is_empty());
        assert_eq!(outcomes(&g.pool).await, ["denied_missing_caps"]);
    }
}
