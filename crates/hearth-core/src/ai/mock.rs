//! A deterministic provider for tests (AI_INTEGRATION §4.4 "Evals"). Tests never call a real model.
//!
//! It answers by `prompt_key`: replies queued with [`MockProvider::on`] (in order; the last one
//! repeats), or a fixture file `fixtures/ai/mock/<prompt_key>.json` with `@` written as `_`.
//! A fixture may also pick its reply by what the request says (ADR-157):
//! `{"when":[{"contains":"just tell me","reply":<MockReply>}],"otherwise":<MockReply>}`, where
//! `contains` is matched case-insensitively against the text of the last user message only and the
//! first match wins.
//! An unknown key is a loud error, so a test cannot pass by accident. It can also act like a weak
//! model (`lacking`), send invalid JSON, time out, hang, refuse, or fail with an HTTP status.
//!
//! The mock is always compiled, like the Open Library fixture client, so other crates' tests can use
//! it. Production never selects it: `ai_provider.kind` allows only the two real adapters.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::provider::{AiError, Cleared, Provider, from_status, guard};
use super::types::*;
use super::{Cap, DataClass, Locality};

/// One scripted answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MockReply {
    Text(String),
    /// Streamed in these pieces (one delta each).
    Stream(Vec<String>),
    /// Valid JSON, sent as text.
    Json(Value),
    /// Text that is meant not to parse or validate.
    InvalidJson(String),
    /// Text cut off at the length limit.
    Truncated(String),
    ToolCall {
        name: String,
        args: Value,
    },
    Refusal(String),
    Timeout,
    /// The provider is down.
    Unreachable,
    /// Waits for the request's whole timeout, then times out.
    Hang,
    Http {
        status: u16,
        body: String,
    },
    /// The inner reply, with these token counts.
    Usage(Box<MockReply>, Usage),
}

/// A record of one request the mock received, with how it was sealed.
#[derive(Debug, Clone)]
pub struct Seen {
    pub request: ChatRequest,
    pub class: DataClass,
    pub locality: Locality,
}

pub struct MockProvider {
    id: String,
    locality: Locality,
    lacking: Vec<Cap>,
    context: Option<u32>,
    models: Vec<String>,
    rules: Mutex<HashMap<String, VecDeque<MockReply>>>,
    fixture_dir: Option<PathBuf>,
    seen: Mutex<Vec<Seen>>,
}

impl MockProvider {
    pub fn new(id: &str, locality: Locality) -> Self {
        MockProvider {
            id: id.into(),
            locality,
            lacking: vec![],
            context: None,
            models: vec!["mock-small".into()],
            rules: Mutex::new(HashMap::new()),
            fixture_dir: None,
            seen: Mutex::new(vec![]),
        }
    }

    /// Behave like a model without these capabilities: prose instead of a tool call or of
    /// schema-shaped output, and a 400 for images.
    pub fn lacking(mut self, caps: &[Cap]) -> Self {
        self.lacking = caps.to_vec();
        self
    }

    /// The context length `list_models` reports.
    pub fn context(mut self, tokens: Option<u32>) -> Self {
        self.context = tokens;
        self
    }

    pub fn models(mut self, names: &[&str]) -> Self {
        self.models = names.iter().map(|s| s.to_string()).collect();
        self
    }

    pub fn with_fixtures(mut self, dir: &Path) -> Self {
        self.fixture_dir = Some(dir.to_path_buf());
        self
    }

    /// Queue replies for a prompt key. They are used in order; the last one then repeats.
    pub fn on(self, prompt_key: &str, replies: impl IntoIterator<Item = MockReply>) -> Self {
        self.rules.lock().expect("mock rules").insert(prompt_key.into(), replies.into_iter().collect());
        self
    }

    /// Every request received, in order.
    pub fn requests(&self) -> Vec<ChatRequest> {
        self.seen.lock().expect("mock seen").iter().map(|s| s.request.clone()).collect()
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().expect("mock seen").clone()
    }

    /// Everything "sent" to this provider, as one string, for "never contains" checks. The
    /// request's remaining `timeout` is zeroed first: it is a local deadline that no provider
    /// receives as text, and its nanoseconds would otherwise make a digit check like "47" flaky.
    pub fn seen_text(&self) -> String {
        self.requests()
            .into_iter()
            .map(|mut r| {
                r.timeout = std::time::Duration::ZERO;
                serde_json::to_string(&r).unwrap_or_default()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn reply_for(&self, key: &str, req: &ChatRequest) -> Result<MockReply, AiError> {
        if let Some(q) = self.rules.lock().expect("mock rules").get_mut(key) {
            let next = if q.len() > 1 { q.pop_front() } else { q.front().cloned() };
            if let Some(r) = next {
                return Ok(r);
            }
        }
        if let Some(dir) = &self.fixture_dir {
            let path = dir.join(format!("{}.json", key.replace('@', "_")));
            if let Ok(text) = std::fs::read_to_string(&path) {
                let bad = |e: serde_json::Error| AiError::Malformed(format!("mock fixture {}: {e}", path.display()));
                let v: Value = serde_json::from_str(&text).map_err(bad)?;
                if v.get("when").is_some() {
                    let f: WhenFixture = serde_json::from_value(v).map_err(bad)?;
                    return Ok(f.pick(&last_user_text(req)));
                }
                return serde_json::from_value(v).map_err(bad);
            }
        }
        Err(AiError::Malformed(format!("mock has no reply for {key}")))
    }
}

/// A fixture that picks its reply by what the last user message says.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WhenFixture {
    when: Vec<WhenCase>,
    otherwise: MockReply,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WhenCase {
    contains: String,
    reply: MockReply,
}

impl WhenFixture {
    /// The first case whose `contains` is in `text` (both lowercased), else `otherwise`.
    fn pick(self, text: &str) -> MockReply {
        let text = text.to_lowercase();
        self.when.into_iter().find(|c| text.contains(&c.contains.to_lowercase())).map_or(self.otherwise, |c| c.reply)
    }
}

/// The text parts of the request's last user message. Earlier messages are left out, so a later
/// request whose history still holds a matched phrase does not replay its reply.
fn last_user_text(req: &ChatRequest) -> String {
    req.messages
        .iter()
        .rev()
        .find(|m| m.role == Role::User)
        .map(|m| {
            m.parts
                .iter()
                .filter_map(|p| match p {
                    Part::Text(t) => Some(t.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn tokens(chars: usize) -> u32 {
    chars.div_ceil(4) as u32
}

/// The token count the mock reports for a request: a quarter of its characters, rounded up.
fn input_tokens(req: &ChatRequest) -> u32 {
    let mut n = req.system.as_deref().map_or(0, str::len);
    for m in &req.messages {
        for p in &m.parts {
            n += match p {
                Part::Text(t) => t.len(),
                Part::Image { data, .. } => data.len(),
                Part::ToolUse { input, .. } => input.to_string().len(),
                Part::ToolResult { content, .. } => content.len(),
            };
        }
    }
    tokens(n)
}

#[async_trait::async_trait]
impl Provider for MockProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn locality(&self) -> Locality {
        self.locality
    }

    async fn chat(&self, req: Cleared<ChatRequest>, sink: Option<&DeltaSink>) -> Result<ChatResponse, AiError> {
        guard(self, &req)?;
        self.seen.lock().expect("mock seen").push(Seen {
            request: req.get().clone(),
            class: req.class(),
            locality: req.locality(),
        });
        let r = req.get();
        let has_image = r.messages.iter().flat_map(|m| &m.parts).any(|p| matches!(p, Part::Image { .. }));
        let mut reply = if has_image && self.lacking.contains(&Cap::Images) {
            MockReply::Http { status: 400, body: "this model does not accept images".into() }
        } else {
            self.reply_for(&r.meta.prompt_key, r)?
        };
        // A weak model answers in prose instead.
        let wants_schema = matches!(r.output, OutputFormat::JsonSchema { .. });
        reply = match reply {
            MockReply::ToolCall { .. } if self.lacking.contains(&Cap::Tools) => {
                MockReply::Text("I would add the numbers.".into())
            }
            MockReply::Json(_) if wants_schema && self.lacking.contains(&Cap::JsonSchema) => {
                MockReply::Text("The answer is five.".into())
            }
            other => other,
        };
        let mut usage = None;
        if let MockReply::Usage(inner, u) = reply {
            usage = Some(u);
            reply = *inner;
        }
        let send = |piece: &str| {
            if let Some(s) = sink {
                let _ = s.send(Delta::Text(piece.to_string()));
            }
        };
        let (text, tool_calls, stop) = match reply {
            MockReply::Text(t) | MockReply::InvalidJson(t) => {
                send(&t);
                (t, vec![], StopReason::End)
            }
            MockReply::Truncated(t) => {
                send(&t);
                (t, vec![], StopReason::MaxTokens)
            }
            MockReply::Json(v) => {
                let t = v.to_string();
                send(&t);
                (t, vec![], StopReason::End)
            }
            MockReply::Stream(pieces) => {
                for p in &pieces {
                    send(p);
                }
                (pieces.concat(), vec![], StopReason::End)
            }
            MockReply::ToolCall { name, args } => {
                let call =
                    ToolCall { id: "call_1".into(), name, arguments_raw: args.to_string(), arguments: Some(args) };
                (String::new(), vec![call], StopReason::ToolUse)
            }
            MockReply::Refusal(why) => return Err(AiError::Refused(why)),
            MockReply::Timeout => return Err(AiError::Timeout),
            MockReply::Unreachable => return Err(AiError::Unreachable("could not connect".into())),
            MockReply::Hang => {
                tokio::time::sleep(r.timeout).await;
                return Err(AiError::Timeout);
            }
            MockReply::Http { status, body } => return Err(from_status(status, &body, None)),
            MockReply::Usage(..) => return Err(AiError::Malformed("nested mock usage".into())),
        };
        let usage = usage.unwrap_or(Usage {
            input_tokens: Some(input_tokens(r)),
            output_tokens: Some(tokens(text.len() + tool_calls.iter().map(|c| c.arguments_raw.len()).sum::<usize>())),
        });
        Ok(ChatResponse { text, tool_calls, stop, usage, model: r.model.clone() })
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, AiError> {
        Ok(self.models.iter().map(|n| ModelInfo { name: n.clone(), context_tokens: self.context }).collect())
    }
}

/// Opens mock providers by provider id, for tests of the probe and the gateway.
#[derive(Default)]
pub struct MockFactory(pub HashMap<String, std::sync::Arc<MockProvider>>);

impl MockFactory {
    pub fn one(provider_id: &str, m: std::sync::Arc<MockProvider>) -> Self {
        MockFactory::default().with(provider_id, m)
    }

    pub fn with(mut self, provider_id: &str, m: std::sync::Arc<MockProvider>) -> Self {
        self.0.insert(provider_id.to_string(), m);
        self
    }
}

#[async_trait::async_trait]
impl super::providers::ProviderFactory for MockFactory {
    async fn open(
        &self,
        row: &super::providers::ProviderRow,
        _key: Option<super::key::ApiKey>,
    ) -> crate::CoreResult<std::sync::Arc<dyn Provider>> {
        let m = self.0.get(&row.id).cloned().ok_or_else(|| crate::CoreError::not_found("mock provider"))?;
        Ok(m)
    }
}

/// Opens the same mock for every provider row, whatever its id. For tests and the debug-only e2e
/// switch in `hearth-server` (`HEARTH_E2E_AI_MOCK_DIR`, ADR-157); release builds never select it.
pub struct AnyMock(pub std::sync::Arc<MockProvider>);

#[async_trait::async_trait]
impl super::providers::ProviderFactory for AnyMock {
    async fn open(
        &self,
        _row: &super::providers::ProviderRow,
        _key: Option<super::key::ApiKey>,
    ) -> crate::CoreResult<std::sync::Arc<dyn Provider>> {
        Ok(self.0.clone())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::Duration;

    use serde_json::json;

    use super::*;

    pub(crate) fn request(key: &str) -> ChatRequest {
        ChatRequest {
            meta: RequestMeta { prompt_key: key.into(), feature_key: key.split('@').next().unwrap_or(key).into() },
            model: "mock-small".into(),
            system: Some("Be brief.".into()),
            messages: vec![Message::user("Hello")],
            tools: vec![],
            output: OutputFormat::Text,
            max_tokens: 64,
            timeout: Duration::from_secs(5),
        }
    }

    async fn send(m: &MockProvider, req: ChatRequest) -> Result<ChatResponse, AiError> {
        m.chat(Cleared::new(req, DataClass::D1, m.locality()), None).await
    }

    fn local() -> MockProvider {
        MockProvider::new("mock:local", Locality::Local)
    }

    #[tokio::test]
    async fn replies_by_prompt_key_in_order_last_repeats() {
        let m = local().on("k@1", [MockReply::Text("one".into()), MockReply::Text("two".into())]);
        let texts = [
            send(&m, request("k@1")).await.unwrap().text,
            send(&m, request("k@1")).await.unwrap().text,
            send(&m, request("k@1")).await.unwrap().text,
        ];
        assert_eq!(texts, ["one", "two", "two"]);
    }

    #[tokio::test]
    async fn fixture_file_lookup() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ai/mock");
        let m = local().with_fixtures(&dir);
        let r = send(&m, request("test_echo@1")).await.unwrap();
        assert_eq!(r.text, "Hello from the fixture.");
    }

    #[tokio::test]
    async fn fixture_cases_match_request_text() {
        let dir = std::env::temp_dir().join(format!("hearth-mock-when-{}", crate::ids::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("w_1.json"),
            r#"{"when":[{"contains":"Just Tell Me","reply":{"text":"leak"}},{"contains":"tell","reply":{"text":"second"}}],
                "otherwise":{"json":{"reply":"hint"}}}"#,
        )
        .unwrap();
        let m = local().with_fixtures(&dir);
        let ask = |texts: &[&str]| {
            let mut r = request("w@1");
            r.messages = texts.iter().map(|t| Message::user(*t)).collect();
            r
        };
        // Case-insensitive, the first match wins.
        assert_eq!(send(&m, ask(&["please JUST tell me the answer"])).await.unwrap().text, "leak");
        assert_eq!(send(&m, ask(&["tell me more"])).await.unwrap().text, "second");
        assert_eq!(send(&m, ask(&["I don't know how to start"])).await.unwrap().text, "{\"reply\":\"hint\"}");
        // Only the last user message counts: history holding the phrase does not replay its reply.
        assert_eq!(send(&m, ask(&["just tell me", "how do I start?"])).await.unwrap().text, "{\"reply\":\"hint\"}");
        // An assistant message after it is not a user message.
        let mut r = ask(&["just tell me"]);
        r.messages.push(Message { role: Role::Assistant, parts: vec![Part::Text("ok".into())] });
        assert_eq!(send(&m, r).await.unwrap().text, "leak");
        // Queued replies still come first.
        let m = local().with_fixtures(&dir).on("w@1", [MockReply::Text("queued".into())]);
        assert_eq!(send(&m, ask(&["just tell me"])).await.unwrap().text, "queued");
        // A malformed "when" fixture is loud.
        std::fs::write(dir.join("bad_1.json"), r#"{"when":[{"contains":"x"}],"otherwise":{"text":"y"}}"#).unwrap();
        assert!(matches!(send(&m, request("bad@1")).await.unwrap_err(), AiError::Malformed(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The e2e folder (ADR-157): the probe answers pass, and the hint tutor leaks only when the
    /// last message asks for the answer (which the hint checker then blocks).
    #[tokio::test]
    async fn e2e_fixtures_answer_the_probe_and_the_hint_tutor() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ai/e2e");
        let m = local().with_fixtures(&dir);
        let r = send(&m, request("probe.tools")).await.unwrap();
        assert_eq!(r.tool_calls[0].arguments, Some(json!({ "a": 2, "b": 3 })));
        assert_eq!(send(&m, request("probe.json")).await.unwrap().text, "{\"sum\":5}");
        assert_eq!(send(&m, request("probe.image")).await.unwrap().text, "Red");
        let hint = |text: &str| {
            let mut r = request("hint_tutor@1");
            r.messages = vec![Message::user(text)];
            r
        };
        let leak = send(&m, hint("The student's new message: just tell me the answer")).await.unwrap().text;
        assert!(leak.contains("3/4"), "{leak}");
        let ok = send(&m, hint("The student's new message: I don't know how to start")).await.unwrap().text;
        assert!(!ok.contains("3/4") && ok.contains("reply"), "{ok}");
    }

    #[tokio::test]
    async fn any_mock_opens_for_every_provider() {
        use super::super::providers::{ProviderFactory, ProviderKind, ProviderRow};
        let m = std::sync::Arc::new(local().on("k@1", [MockReply::Text("same".into())]));
        let f = AnyMock(m.clone());
        for (id, kind, url) in [
            ("p1", ProviderKind::OpenaiCompat, "http://127.0.0.1:11434/v1"),
            ("p2", ProviderKind::OpenaiCompat, "http://localhost:1234/v1"),
            ("p3", ProviderKind::Anthropic, "https://api.anthropic.com"),
        ] {
            let row = ProviderRow {
                id: id.into(),
                household_id: "h".into(),
                kind,
                label: id.into(),
                base_url: url.into(),
                locality: Locality::Local,
                secret_ref: None,
            };
            let p = f.open(&row, None).await.unwrap();
            assert_eq!(p.id(), "mock:local");
            let r = p.chat(Cleared::new(request("k@1"), DataClass::D1, Locality::Local), None).await.unwrap();
            assert_eq!(r.text, "same");
        }
        assert_eq!(m.requests().len(), 3);
    }

    #[tokio::test]
    async fn unknown_key_is_loud() {
        let e = send(&local(), request("nobody@1")).await.unwrap_err();
        assert_eq!(e, AiError::Malformed("mock has no reply for nobody@1".into()));
    }

    #[tokio::test]
    async fn invalid_json_passed_through_raw() {
        let m = local().on("j@1", [MockReply::InvalidJson("{\"sum\": fi".into())]);
        assert_eq!(send(&m, request("j@1")).await.unwrap().text, "{\"sum\": fi");
        let m = local().on("j@1", [MockReply::Json(json!({ "sum": 5 }))]);
        assert_eq!(send(&m, request("j@1")).await.unwrap().text, "{\"sum\":5}");
    }

    #[tokio::test]
    async fn timeout_refusal_and_http_errors_map() {
        let cases = [
            (MockReply::Timeout, AiError::Timeout),
            (MockReply::Refusal("not that".into()), AiError::Refused("not that".into())),
            (MockReply::Http { status: 503, body: String::new() }, AiError::Server { status: 503 }),
            (MockReply::Http { status: 401, body: "bad key".into() }, AiError::Auth),
            (MockReply::Http { status: 429, body: String::new() }, AiError::RateLimited { retry_after: None }),
            (MockReply::Http { status: 400, body: "nope".into() }, AiError::BadRequest("nope".into())),
        ];
        for (reply, want) in cases {
            let m = local().on("e@1", [reply]);
            assert_eq!(send(&m, request("e@1")).await.unwrap_err(), want);
        }
    }

    #[tokio::test]
    async fn hang_stops_at_request_timeout() {
        let m = local().on("h@1", [MockReply::Hang]);
        let mut req = request("h@1");
        req.timeout = Duration::from_millis(200);
        let start = std::time::Instant::now();
        assert_eq!(send(&m, req).await.unwrap_err(), AiError::Timeout);
        assert!(start.elapsed() >= Duration::from_millis(200) && start.elapsed() < Duration::from_secs(3));
    }

    #[tokio::test]
    async fn stream_deltas_join_to_text() {
        let m = local().on("s@1", [MockReply::Stream(vec!["Hel".into(), "lo".into(), " there".into()])]);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let r = m.chat(Cleared::new(request("s@1"), DataClass::D0, Locality::Local), Some(&tx)).await.unwrap();
        drop(tx);
        let mut pieces = vec![];
        while let Some(Delta::Text(t)) = rx.recv().await {
            pieces.push(t);
        }
        assert_eq!(pieces, ["Hel", "lo", " there"]);
        assert_eq!(r.text, "Hello there");
    }

    #[tokio::test]
    async fn usage_is_deterministic() {
        let m = local().on("u@1", [MockReply::Text("12345678".into())]);
        let r = send(&m, request("u@1")).await.unwrap();
        // "Be brief." (9) + "Hello" (5) = 14 characters → 4 tokens; 8 characters → 2 tokens.
        assert_eq!(r.usage, Usage { input_tokens: Some(4), output_tokens: Some(2) });
        let fixed = Usage { input_tokens: Some(100), output_tokens: Some(7) };
        let m = local().on("u@1", [MockReply::Usage(Box::new(MockReply::Text("x".into())), fixed)]);
        assert_eq!(send(&m, request("u@1")).await.unwrap().usage, fixed);
    }

    #[tokio::test]
    async fn records_requests_with_class_and_locality() {
        let m = MockProvider::new("mock:cloud", Locality::Cloud).on("r@1", [MockReply::Text("ok".into())]);
        m.chat(Cleared::new(request("r@1"), DataClass::D2, Locality::Cloud), None).await.unwrap();
        let seen = m.seen();
        assert_eq!(seen.len(), 1);
        assert_eq!((seen[0].class, seen[0].locality), (DataClass::D2, Locality::Cloud));
        assert!(m.seen_text().contains("Hello"));
        // The guard runs first: D3 to a cloud mock is refused and never recorded.
        let e = m.chat(Cleared::new(request("r@1"), DataClass::D3, Locality::Cloud), None).await.unwrap_err();
        assert!(matches!(e, AiError::Policy(_)));
        assert_eq!(m.requests().len(), 1);
    }

    #[tokio::test]
    async fn lacking_each_cap_degrades_like_a_weak_model() {
        let tool = MockReply::ToolCall { name: "add".into(), args: json!({ "a": 2, "b": 3 }) };
        let strong = local().on("t@1", [tool.clone()]);
        let r = send(&strong, request("t@1")).await.unwrap();
        assert_eq!((r.stop, r.tool_calls[0].arguments.clone()), (StopReason::ToolUse, Some(json!({ "a": 2, "b": 3 }))));
        let weak = local().lacking(&[Cap::Tools]).on("t@1", [tool]);
        let r = send(&weak, request("t@1")).await.unwrap();
        assert!(r.tool_calls.is_empty() && r.stop == StopReason::End);

        let mut schema = request("j@1");
        schema.output = OutputFormat::JsonSchema { name: "sum".into(), schema: json!({ "type": "object" }) };
        let weak = local().lacking(&[Cap::JsonSchema]).on("j@1", [MockReply::Json(json!({ "sum": 5 }))]);
        assert_eq!(send(&weak, schema).await.unwrap().text, "The answer is five.");

        let mut image = request("i@1");
        image.messages[0].parts.push(Part::Image { media_type: "image/png".into(), data: vec![1, 2, 3] });
        let weak = local().lacking(&[Cap::Images]).on("i@1", [MockReply::Text("red".into())]);
        assert!(matches!(send(&weak, image.clone()).await.unwrap_err(), AiError::BadRequest(_)));
        let strong = local().on("i@1", [MockReply::Text("red".into())]);
        assert_eq!(send(&strong, image).await.unwrap().text, "red");
    }

    #[tokio::test]
    async fn list_models_reports_names_and_context() {
        let m = local().models(&["a", "b"]).context(Some(8192));
        let models = m.list_models().await.unwrap();
        assert_eq!(
            models.iter().map(|x| (x.name.as_str(), x.context_tokens)).collect::<Vec<_>>(),
            [("a", Some(8192)), ("b", Some(8192))]
        );
    }
}
