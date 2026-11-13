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
use super::features::FeatureRef;
use super::ledger::{self, CallRecord};
use super::policy::{self, Candidate, PolicyInput, Requester};
use super::provider::{AiError, Cleared};
use super::providers::{HttpProviderFactory, ProviderFactory};
use super::pseudo::{Pseudonymizer, Roster};
use super::router::{self, RouteRow};
use super::runs::{RunHub, RunSink};
use super::secrets::SecretStore;
use super::types::*;
use crate::db::Pool;
use crate::{CoreError, CoreResult, household, time};

/// A model call's longest wait when the caller sets no deadline.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);

/// What to send.
#[derive(Debug, Clone)]
pub enum PromptInput {
    Messages { system: Option<String>, messages: Vec<Message> },
}

/// What to get back.
#[derive(Debug, Clone)]
pub enum OutputSpec {
    Text,
    /// JSON matching this schema (sent natively to models that support it, otherwise described in
    /// the system prompt).
    Json {
        schema: Value,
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
}

pub struct Gateway {
    pool: Pool,
    secrets: Arc<dyn SecretStore>,
    factory: RwLock<Arc<dyn ProviderFactory>>,
    hosted: bool,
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
pub fn input_hash(feature_key: &str, prompt_version: Option<&str>, provider_id: &str, req: &ChatRequest) -> String {
    let canonical = json!({
        "feature": feature_key,
        "version": prompt_version,
        "provider": provider_id,
        "model": req.model,
        "system": req.system,
        "messages": req.messages,
        "tools": req.tools,
        "output": req.output,
        "maxTokens": req.max_tokens,
    });
    hex::encode(sha2::Sha256::digest(canonical.to_string().as_bytes()))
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

fn strip_fences(t: &str) -> &str {
    let t = t.trim();
    let t = t.strip_prefix("```json").or_else(|| t.strip_prefix("```")).unwrap_or(t);
    t.strip_suffix("```").unwrap_or(t).trim()
}

impl Gateway {
    pub fn new(pool: Pool, secrets: Arc<dyn SecretStore>, hosted: bool) -> Self {
        Gateway {
            runs: RunHub::new(pool.clone()),
            pool,
            secrets,
            factory: RwLock::new(Arc::new(HttpProviderFactory)),
            hosted,
            #[cfg(test)]
            tamper: RwLock::new(None),
        }
    }

    /// Open providers with another factory (tests use mocks).
    pub fn set_factory(&self, f: Arc<dyn ProviderFactory>) {
        *self.factory.write().expect("factory") = f;
    }

    fn factory(&self) -> Arc<dyn ProviderFactory> {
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
        let PromptInput::Messages { system, messages } = &call.prompt;
        let source = serde_json::to_string(&(system, messages, &call.tools)).unwrap_or_default();
        let roster = Roster::load(&self.pool, &h, time::today(household::get(&self.pool, &h).await?.tz())).await?;
        let pseudo = Pseudonymizer::new(&roster, &source);

        let mut last: Option<AiError> = None;
        for route in &routes {
            let caps = route.caps.clone().unwrap_or_default();
            let mut req = ChatRequest {
                meta: RequestMeta { prompt_key: format!("{}@0", spec.key), feature_key: setting_key.clone() },
                model: route.model.clone(),
                system: system.clone(),
                messages: messages.clone(),
                tools: call.tools.clone(),
                output: OutputFormat::Text,
                max_tokens: call.max_tokens,
                timeout: DEFAULT_TIMEOUT,
            };
            if let OutputSpec::Json { schema } = &call.output {
                if caps.json_schema {
                    req.output = OutputFormat::JsonSchema { name: "output".into(), schema: schema.clone() };
                } else {
                    let note = format!("Answer with JSON only, matching this JSON Schema:\n{schema}");
                    req.system = Some(match &req.system {
                        Some(s) => format!("{s}\n\n{note}"),
                        None => note,
                    });
                }
            }
            pseudo.mask_request(&mut req);
            #[cfg(test)]
            if let Some(t) = *self.tamper.read().expect("tamper") {
                t(&mut req);
            }
            let masked = serde_json::to_string(&req).unwrap_or_default();
            if pseudo.scanner().find(&masked).is_some() {
                ledger::record(
                    &self.pool,
                    &rec(&h, &log_actor, &setting_key, class, Some(&route.provider.id), Some(&route.model)),
                    "blocked_pii",
                )
                .await?;
                return Err(CoreError::Unavailable(
                    "Hearth stopped this AI request because it still contained private details.".into(),
                ));
            }
            let hash = input_hash(&setting_key, None, &route.provider.id, &req);

            // The deadline, if any, bounds the whole call.
            let now = Instant::now();
            if let Some(d) = call.deadline {
                if d <= now {
                    last = Some(AiError::Timeout);
                    break;
                }
                req.timeout = req.timeout.min(d - now);
            }
            let id = ledger::begin(
                &self.pool,
                &rec(&h, &log_actor, &setting_key, class, Some(&route.provider.id), Some(&route.model)),
            )
            .await?;
            if let Some(s) = sink {
                s.set_call(Some(id.clone()));
            }
            let key = match &route.provider.secret_ref {
                Some(r) => self.secrets.get(&h, r).await?,
                None => None,
            };
            let provider = match self.factory().open(&route.provider, key).await {
                Ok(p) => p,
                Err(e) => {
                    ledger::finish(&self.pool, &id, "unreachable", Usage::default()).await?;
                    return Err(e);
                }
            };
            let sealed = Cleared::new(req, class, route.provider.locality);
            let stream_to = sink.filter(|_| spec.stream && call.stream && matches!(call.output, OutputSpec::Text));
            let result = match stream_to {
                Some(run) => {
                    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
                    let chat = async move {
                        let r = provider.chat(sealed, Some(&tx)).await;
                        drop(tx);
                        r
                    };
                    let forward = async {
                        let mut restore = pseudo.restorer();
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
            match result {
                Ok(r) => {
                    ledger::finish(&self.pool, &id, "ok", r.usage).await?;
                    let mut warnings = vec![];
                    if pseudo.scanner().find(&r.text).is_some() {
                        warnings.push("possible_real_name".to_string());
                    }
                    let text = pseudo.unmask_text(&r.text);
                    let output = match &call.output {
                        OutputSpec::Text => Value::String(text),
                        OutputSpec::Json { .. } => {
                            serde_json::from_str(strip_fences(&text)).unwrap_or(Value::String(text))
                        }
                    };
                    let tool_calls = r
                        .tool_calls
                        .into_iter()
                        .map(|mut c| {
                            if let Some(a) = c.arguments.as_mut() {
                                pseudo.unmask_value(a);
                            }
                            c.arguments_raw = pseudo.unmask_text(&c.arguments_raw);
                            c
                        })
                        .collect();
                    return Ok(AiResult {
                        output,
                        tool_calls,
                        provenance: Provenance {
                            provider_id: route.provider.id.clone(),
                            model: r.model,
                            prompt_version: None,
                            input_hash: hash,
                            at: time::now_iso(),
                            warnings,
                        },
                        cached: false,
                        repaired: false,
                    });
                }
                Err(e) => {
                    ledger::finish(&self.pool, &id, e.outcome(), Usage::default()).await?;
                    let next = e.try_next();
                    last = Some(e);
                    if !next {
                        break;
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
        let (id, sink) = self.runs.open(call.requester.actor())?;
        let gw = self.clone();
        let run = sink.clone();
        let task = tokio::spawn(async move {
            let r = match gw.call(call, Some(&run)).await {
                Ok(res) => finish(res).await,
                Err(e) => Err(e),
            };
            run.finish(r);
        });
        sink.set_abort(task.abort_handle());
        Ok(id)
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
        c.deadline = Some(Instant::now() + Duration::from_millis(300));
        let start = Instant::now();
        let e = g.gw.call(c, None).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(ref s) if s.contains("in time")), "{e:?}");
        assert!(start.elapsed() < Duration::from_secs(3));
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
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ai");
        for e in std::fs::read_dir(&dir).unwrap() {
            let path = e.unwrap().path();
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
}
