//! The capability probe (AI_INTEGRATION §4.1): what a configured model can really do. Capability
//! varies by model even on runtimes that support a feature, so each model is tried once with three
//! constant requests that carry no household data (class D0):
//!
//! | Probe | Passes when |
//! |---|---|
//! | tools | the model calls `add` with a = 2 and b = 3 |
//! | json_schema | the answer is the JSON `{"sum": 5}` |
//! | images | the model names the colour of a solid red image |
//!
//! The context length comes from the provider's model list when it says, otherwise it is unknown
//! (`assumed`). Results go to `ai_model.caps_json`; every attempt is in the call log.

use std::time::Duration;

use serde_json::{Value, json};

use super::DataClass;
use super::ledger::{self, CallRecord};
use super::provider::{AiError, Cleared, Provider};
use super::providers::{self, ProviderFactory};
use super::secrets::SecretStore;
use super::types::*;
use crate::auth::Actor;
use crate::db::Pool;
use crate::{CoreError, CoreResult, time};

pub const PROBE_VERSION: u32 = 1;
const TIMEOUT: Duration = Duration::from_secs(90);
/// Thinking models spend tokens before they answer.
const MAX_TOKENS: u32 = 1024;

fn request(key: &str, model: &str, messages: Vec<Message>) -> ChatRequest {
    ChatRequest {
        meta: RequestMeta { prompt_key: key.into(), feature_key: "probe".into() },
        model: model.into(),
        system: None,
        messages,
        tools: vec![],
        output: OutputFormat::Text,
        max_tokens: MAX_TOKENS,
        timeout: TIMEOUT,
    }
}

/// A solid red 8×8 PNG.
pub(in crate::ai) fn red_png() -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, 8, 8);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        let mut w = e.write_header().expect("png header");
        w.write_image_data(&[255, 0, 0].repeat(64)).expect("png data");
    }
    out
}

fn tools_request(model: &str) -> ChatRequest {
    let mut r = request("probe.tools", model, vec![Message::user("Use the add tool to add 2 and 3.")]);
    r.tools = vec![ToolSpec {
        name: "add".into(),
        description: "Add two whole numbers.".into(),
        parameters: json!({
            "type": "object",
            "properties": { "a": { "type": "integer" }, "b": { "type": "integer" } },
            "required": ["a", "b"]
        }),
    }];
    r
}

fn json_request(model: &str) -> ChatRequest {
    let mut r = request("probe.json", model, vec![Message::user("What is 2 + 3? Answer as JSON with one field, sum.")]);
    r.output = OutputFormat::JsonSchema {
        name: "sum".into(),
        schema: json!({ "type": "object", "properties": { "sum": { "type": "integer" } }, "required": ["sum"] }),
    };
    r
}

fn image_request(model: &str) -> ChatRequest {
    request(
        "probe.image",
        model,
        vec![Message {
            role: Role::User,
            parts: vec![
                Part::Image { media_type: "image/png".into(), data: red_png() },
                Part::Text("Answer with one word: what colour is this image?".into()),
            ],
        }],
    )
}

fn tools_pass(r: &ChatResponse) -> bool {
    r.tool_calls.iter().any(|c| {
        c.name == "add"
            && c.arguments.as_ref().is_some_and(|a| a["a"].as_i64() == Some(2) && a["b"].as_i64() == Some(3))
    })
}

fn json_pass(r: &ChatResponse) -> bool {
    let t = r.text.trim().trim_start_matches("```json").trim_start_matches("```").trim_end_matches("```").trim();
    serde_json::from_str::<Value>(t).is_ok_and(|v| v == json!({ "sum": 5 }))
}

fn image_pass(r: &ChatResponse) -> bool {
    r.text.to_lowercase().contains("red")
}

type Load = (String, String, String);
/// A probe request and how to read its answer.
type Probe = (ChatRequest, fn(&ChatResponse) -> bool);

/// Probe one of the household's models (guardians only) and store what it can do.
pub async fn probe_model(
    pool: &Pool,
    secrets: &dyn SecretStore,
    factory: &dyn ProviderFactory,
    actor: &Actor,
    model_id: &str,
) -> CoreResult<Caps> {
    actor.require_guardian()?;
    probe_inner(pool, secrets, factory, &actor.household_id, &format!("user:{}", actor.user_id), model_id).await
}

/// The probe without the guardian check, for the gateway's probe on first use (AI_INTEGRATION
/// §4.1), which runs inside a call the policy already allowed.
pub(in crate::ai) async fn probe_inner(
    pool: &Pool,
    secrets: &dyn SecretStore,
    factory: &dyn ProviderFactory,
    household_id: &str,
    log_actor: &str,
    model_id: &str,
) -> CoreResult<Caps> {
    let (provider_id, name, _caps): Load = sqlx::query_as(
        "SELECT m.provider_id, m.name, m.caps_json FROM ai_model m JOIN ai_provider p ON p.id = m.provider_id
         WHERE m.id=? AND p.household_id=?",
    )
    .bind(model_id)
    .bind(household_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| CoreError::not_found("AI model"))?;
    let row = providers::get(pool, household_id, &provider_id).await?;
    let key = match &row.secret_ref {
        Some(r) => secrets.get(household_id, r).await?,
        None => None,
    };
    let provider = factory.open(&row, key).await?;
    let rec = CallRecord {
        household_id,
        actor: log_actor.to_string(),
        feature_key: Some("probe"),
        mcp_app_id: None,
        data_class: DataClass::D0,
        provider_id: Some(&row.id),
        model: Some(&name),
    };

    let mut caps = Caps { probe_version: PROBE_VERSION, ..Default::default() };
    let mut reached = false;
    let probes: [Probe; 3] =
        [(tools_request(&name), tools_pass), (json_request(&name), json_pass), (image_request(&name), image_pass)];
    for (i, (req, pass)) in probes.into_iter().enumerate() {
        let id = ledger::begin(pool, &rec).await?;
        let result = provider.chat(Cleared::new(req, DataClass::D0, row.locality), None).await;
        let ok = match &result {
            Ok(r) => {
                ledger::finish(pool, &id, "ok", r.usage).await?;
                pass(r)
            }
            Err(e) => {
                ledger::finish(pool, &id, e.outcome(), Usage::default()).await?;
                false
            }
        };
        reached |= !matches!(result, Err(AiError::Unreachable(_)));
        match i {
            0 => caps.tools = ok,
            1 => caps.json_schema = ok,
            _ => caps.images = ok,
        }
    }
    if !reached {
        return Err(CoreError::Unavailable(format!("{} could not be reached; check that it is running", row.label)));
    }
    match context_of(provider.as_ref(), &name).await {
        Some(n) => {
            caps.context_tokens = Some(n);
            caps.context_source = "metadata".into();
        }
        None => caps.context_source = "assumed".into(),
    }
    // Kept only while the provider is still at the address that answered (ADR-164): if its Edit
    // moved it during the probe, what the old server can do says nothing about the new one.
    let written = sqlx::query(
        "UPDATE ai_model SET caps_json=?, probed_at=? WHERE id=?
           AND provider_id IN (SELECT id FROM ai_provider WHERE id=? AND base_url=?)",
    )
    .bind(serde_json::to_string(&caps).map_err(CoreError::internal)?)
    .bind(time::now_iso())
    .bind(model_id)
    .bind(&row.id)
    .bind(&row.base_url)
    .execute(pool)
    .await?;
    if written.rows_affected() == 0 {
        return Err(moved(&row.label));
    }
    Ok(caps)
}

/// A probe or listing that finished after the provider's address changed (ADR-164).
fn moved(label: &str) -> CoreError {
    CoreError::Unavailable(format!("{label} moved to a new address while Hearth was checking it; check it again"))
}

async fn context_of(p: &dyn Provider, name: &str) -> Option<u32> {
    p.list_models().await.ok()?.into_iter().find(|m| m.name == name)?.context_tokens
}

/// Fetch a provider's model list and add the models Hearth does not know yet (unprobed).
pub async fn refresh_models(
    pool: &Pool,
    secrets: &dyn SecretStore,
    factory: &dyn ProviderFactory,
    actor: &Actor,
    provider_id: &str,
) -> CoreResult<Vec<String>> {
    actor.require_guardian()?;
    let row = providers::get(pool, &actor.household_id, provider_id).await?;
    let key = match &row.secret_ref {
        Some(r) => secrets.get(&actor.household_id, r).await?,
        None => None,
    };
    let provider = factory.open(&row, key).await?;
    let models = provider.list_models().await.map_err(CoreError::from)?;
    let mut names = vec![];
    for m in models {
        // As in the probe: a list from an address the provider has since left adds nothing.
        sqlx::query(
            "INSERT INTO ai_model (id, provider_id, name, caps_json)
             SELECT ?, ?, ?, '{}' WHERE NOT EXISTS (SELECT 1 FROM ai_model WHERE provider_id=? AND name=?)
               AND EXISTS (SELECT 1 FROM ai_provider WHERE id=? AND base_url=?)",
        )
        .bind(crate::ids::new_id())
        .bind(&row.id)
        .bind(&m.name)
        .bind(&row.id)
        .bind(&m.name)
        .bind(&row.id)
        .bind(&row.base_url)
        .execute(pool)
        .await?;
        names.push(m.name);
    }
    let now: Option<String> =
        sqlx::query_scalar("SELECT base_url FROM ai_provider WHERE id=?").bind(&row.id).fetch_optional(pool).await?;
    match now {
        None => Err(CoreError::not_found("AI provider")),
        Some(u) if u != row.base_url => Err(moved(&row.label)),
        Some(_) => Ok(names),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::ai::mock::{MockFactory, MockProvider, MockReply};
    use crate::ai::providers::{NewProvider, ProviderKind};
    use crate::ai::secrets::MemorySecrets;
    use crate::ai::{Cap, Locality};
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    pub(crate) fn good_replies(m: MockProvider) -> MockProvider {
        m.on("probe.tools", [MockReply::ToolCall { name: "add".into(), args: json!({ "a": 2, "b": 3 }) }])
            .on("probe.json", [MockReply::Json(json!({ "sum": 5 }))])
            .on("probe.image", [MockReply::Text("Red".into())])
    }

    struct Setup {
        pool: Pool,
        actor: Actor,
        secrets: MemorySecrets,
        model_id: String,
        provider_id: String,
    }

    async fn setup() -> Setup {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let secrets = MemorySecrets::default();
        let p = providers::add(
            &pool,
            &secrets,
            &w.actor,
            NewProvider {
                kind: ProviderKind::OpenaiCompat,
                label: "Ollama".into(),
                base_url: "http://localhost:11434/v1".into(),
                api_key: None,
            },
            false,
        )
        .await
        .unwrap();
        let model_id = crate::ids::new_id();
        sqlx::query("INSERT INTO ai_model (id, provider_id, name, caps_json) VALUES (?,?,?,'{}')")
            .bind(&model_id)
            .bind(&p.id)
            .bind("mock-small")
            .execute(&pool)
            .await
            .unwrap();
        Setup { pool, actor: w.actor, secrets, model_id, provider_id: p.id }
    }

    async fn probe(s: &Setup, m: MockProvider) -> (CoreResult<Caps>, Arc<MockProvider>) {
        let m = Arc::new(m);
        let f = MockFactory::one(&s.provider_id, m.clone());
        (probe_model(&s.pool, &s.secrets, &f, &s.actor, &s.model_id).await, m)
    }

    fn local() -> MockProvider {
        MockProvider::new("mock", Locality::Local)
    }

    #[tokio::test]
    async fn all_present_and_stored() {
        let s = setup().await;
        let (caps, _) = probe(&s, good_replies(local()).context(Some(131072))).await;
        let caps = caps.unwrap();
        assert!(caps.tools && caps.json_schema && caps.images);
        assert_eq!(
            (caps.context_tokens, caps.context_source.as_str(), caps.probe_version),
            (Some(131072), "metadata", 1)
        );
        let (json, at): (String, Option<String>) =
            sqlx::query_as("SELECT caps_json, probed_at FROM ai_model WHERE id=?")
                .bind(&s.model_id)
                .fetch_one(&s.pool)
                .await
                .unwrap();
        assert_eq!(serde_json::from_str::<Caps>(&json).unwrap(), caps);
        assert!(at.is_some());
    }

    #[tokio::test]
    async fn each_missing_capability_is_found() {
        for (lack, check) in [
            (Cap::Tools, (false, true, true)),
            (Cap::JsonSchema, (true, false, true)),
            (Cap::Images, (true, true, false)),
        ] {
            let s = setup().await;
            let (caps, _) = probe(&s, good_replies(local()).lacking(&[lack])).await;
            let c = caps.unwrap();
            assert_eq!((c.tools, c.json_schema, c.images), check, "{lack:?}");
        }
    }

    #[tokio::test]
    async fn context_from_metadata_vs_assumed() {
        let s = setup().await;
        let (caps, _) = probe(&s, good_replies(local())).await;
        let c = caps.unwrap();
        assert_eq!((c.context_tokens, c.context_source.as_str()), (None, "assumed"));
    }

    #[tokio::test]
    async fn unreachable_leaves_unprobed() {
        let s = setup().await;
        let down = local()
            .on("probe.tools", [MockReply::Unreachable])
            .on("probe.json", [MockReply::Unreachable])
            .on("probe.image", [MockReply::Unreachable]);
        let (r, _) = probe(&s, down).await;
        let e = r.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(ref m) if m.contains("could not be reached")), "{e:?}");
        let at: Option<String> = sqlx::query_scalar("SELECT probed_at FROM ai_model WHERE id=?")
            .bind(&s.model_id)
            .fetch_one(&s.pool)
            .await
            .unwrap();
        assert_eq!(at, None, "still unprobed");
        let outcomes: Vec<String> =
            sqlx::query_scalar("SELECT outcome FROM ai_call_log").fetch_all(&s.pool).await.unwrap();
        assert_eq!(outcomes, ["unreachable", "unreachable", "unreachable"]);
    }

    #[tokio::test]
    async fn each_attempt_logged_as_d0_probe() {
        let s = setup().await;
        let (caps, _) = probe(&s, good_replies(local()).lacking(&[Cap::Images])).await;
        caps.unwrap();
        let rows: Vec<(String, String, String, String)> =
            sqlx::query_as("SELECT feature_key, data_class, actor, outcome FROM ai_call_log ORDER BY rowid")
                .fetch_all(&s.pool)
                .await
                .unwrap();
        let actor = format!("user:{}", s.actor.user_id);
        assert_eq!(
            rows,
            [
                ("probe".into(), "D0".into(), actor.clone(), "ok".into()),
                ("probe".into(), "D0".into(), actor.clone(), "ok".into()),
                ("probe".into(), "D0".into(), actor, "bad_request".into()),
            ]
        );
    }

    #[tokio::test]
    async fn only_constant_prompts_sent() {
        let s = setup().await;
        let (caps, m) = probe(&s, good_replies(local())).await;
        caps.unwrap();
        let sent = m.seen_text();
        for private in ["Eli", "June", "Demo", "Carter", &s.actor.household_id] {
            assert!(!sent.contains(private), "{private} reached the model");
        }
        assert!(m.seen().iter().all(|x| x.class == DataClass::D0));
        assert_eq!(m.requests().len(), 3);
    }

    #[tokio::test]
    async fn non_guardian_refused() {
        let s = setup().await;
        let co = Actor { role: crate::auth::Role::Coteacher, ..s.actor.clone() };
        let f = MockFactory::one(&s.provider_id, Arc::new(good_replies(local())));
        assert!(matches!(probe_model(&s.pool, &s.secrets, &f, &co, &s.model_id).await, Err(CoreError::Forbidden(_))));
        assert!(matches!(
            refresh_models(&s.pool, &s.secrets, &f, &co, &s.provider_id).await,
            Err(CoreError::Forbidden(_))
        ));
    }

    #[tokio::test]
    async fn refresh_adds_new_models_once() {
        let s = setup().await;
        let f = MockFactory::one(&s.provider_id, Arc::new(local().models(&["mock-small", "llava:7b"])));
        let names = refresh_models(&s.pool, &s.secrets, &f, &s.actor, &s.provider_id).await.unwrap();
        assert_eq!(names, ["mock-small", "llava:7b"]);
        refresh_models(&s.pool, &s.secrets, &f, &s.actor, &s.provider_id).await.unwrap();
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_model").fetch_one(&s.pool).await.unwrap();
        assert_eq!(n, 2, "mock-small was already there; llava added once");
    }

    /// A provider whose Edit moves it to another address while it is answering (ADR-164).
    struct MovedMidway {
        inner: Arc<MockProvider>,
        pool: Pool,
        provider_id: String,
    }

    impl MovedMidway {
        async fn move_it(&self) {
            sqlx::query("UPDATE ai_provider SET base_url='http://192.168.1.20:11434/v1' WHERE id=?")
                .bind(&self.provider_id)
                .execute(&self.pool)
                .await
                .unwrap();
        }
    }

    #[async_trait::async_trait]
    impl Provider for MovedMidway {
        fn id(&self) -> &str {
            self.inner.id()
        }

        fn locality(&self) -> Locality {
            self.inner.locality()
        }

        async fn chat(&self, req: Cleared<ChatRequest>, sink: Option<&DeltaSink>) -> Result<ChatResponse, AiError> {
            self.move_it().await;
            self.inner.chat(req, sink).await
        }

        async fn list_models(&self) -> Result<Vec<ModelInfo>, AiError> {
            self.move_it().await;
            self.inner.list_models().await
        }
    }

    struct MovedFactory(Arc<MovedMidway>);

    #[async_trait::async_trait]
    impl ProviderFactory for MovedFactory {
        async fn open(
            &self,
            _row: &providers::ProviderRow,
            _key: Option<crate::ai::key::ApiKey>,
        ) -> CoreResult<Arc<dyn Provider>> {
            Ok(self.0.clone())
        }
    }

    fn moved_midway(s: &Setup, m: MockProvider) -> MovedFactory {
        MovedFactory(Arc::new(MovedMidway {
            inner: Arc::new(m),
            pool: s.pool.clone(),
            provider_id: s.provider_id.clone(),
        }))
    }

    /// A probe that was still running at the old address when the provider moved keeps nothing:
    /// the old server's answers say nothing about the new one, so the model stays unchecked.
    #[tokio::test]
    async fn a_probe_finished_after_a_move_is_not_kept() {
        let s = setup().await;
        let f = moved_midway(&s, good_replies(local()));
        let e = probe_model(&s.pool, &s.secrets, &f, &s.actor, &s.model_id).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(ref m) if m.contains("moved to a new address")), "{e:?}");
        let (caps, at): (String, Option<String>) =
            sqlx::query_as("SELECT caps_json, probed_at FROM ai_model WHERE id=?")
                .bind(&s.model_id)
                .fetch_one(&s.pool)
                .await
                .unwrap();
        assert_eq!((caps.as_str(), at), ("{}", None), "still unchecked");
    }

    /// Likewise a model list fetched from the old address adds none of its names.
    #[tokio::test]
    async fn a_listing_finished_after_a_move_adds_nothing() {
        let s = setup().await;
        let f = moved_midway(&s, local().models(&["mock-small", "llava:7b"]));
        let e = refresh_models(&s.pool, &s.secrets, &f, &s.actor, &s.provider_id).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(ref m) if m.contains("moved to a new address")), "{e:?}");
        let names: Vec<String> = sqlx::query_scalar("SELECT name FROM ai_model").fetch_all(&s.pool).await.unwrap();
        assert_eq!(names, ["mock-small"], "llava, from the old address, was not added");
    }

    #[test]
    fn the_probe_image_is_a_red_png() {
        let png = red_png();
        assert_eq!(&png[1..4], b"PNG");
    }
}
