//! Anthropic Messages API (AI_INTEGRATION §4.1), over raw HTTP (Rust has no official SDK). The
//! base URL is the origin (`https://api.anthropic.com`); local runtimes that expose a compatible
//! API work too.
//!
//! - `anthropic-version: 2026-10-21` for `api.anthropic.com`, `2023-06-01` elsewhere (local runtimes
//!   may know only that one). The request below is valid on both: no sampling parameters, no
//!   documents in assistant turns, no citations.
//! - Never sent: `temperature`, `top_p`, `top_k`, `thinking` and a forced `tool_choice` (current
//!   models reject them). Current models think by default; those tokens count against `max_tokens`
//!   and are never shown.
//! - Structured output: `output_config.format = {type: json_schema, schema}`. The API needs
//!   `additionalProperties: false` on every object and refuses numeric, string and array limits, so
//!   those are removed before sending; Hearth still validates the answer against the full schema.
//! - `stop_reason: "refusal"` arrives with HTTP 200 and becomes `AiError::Refused`.

use std::collections::BTreeMap;
use std::time::Duration;

use base64::Engine;
use serde_json::{Value, json};

use super::Locality;
use super::http::{self, IDLE, MAX_BODY};
use super::key::ApiKey;
use super::openai::Endpoint;
use super::provider::{AiError, Cleared, Provider, from_error_kind, guard};
use super::sse::SseDecoder;
use super::types::*;
use crate::CoreResult;

/// The current API version, for Anthropic's own API.
pub const CURRENT_VERSION: &str = "2026-10-21";
/// The version compatible local runtimes are known to accept.
pub const COMPAT_VERSION: &str = "2023-06-01";

pub struct Anthropic {
    ep: Endpoint,
    base: reqwest::Url,
    key: Option<ApiKey>,
    http: reqwest::Client,
    idle: Duration,
}

/// The `anthropic-version` to send to a base URL.
pub fn version_for(base: &reqwest::Url) -> &'static str {
    if http::host_of(base) == "api.anthropic.com" { CURRENT_VERSION } else { COMPAT_VERSION }
}

/// Make a JSON Schema acceptable to structured output: `additionalProperties: false` on every
/// object, and no numeric, string-length or array-size limits. The schema is walked by structure,
/// so a property *named* "maximum" is kept. `None` when it cannot be expressed: an object that
/// maps any key to a schema (`additionalProperties: {…}`) cannot be closed, so the schema is then
/// described in the system prompt instead.
pub(in crate::ai) fn clean_schema(v: &Value) -> Option<Value> {
    const DROP: [&str; 11] = [
        "minimum",
        "maximum",
        "exclusiveMinimum",
        "exclusiveMaximum",
        "multipleOf",
        "minLength",
        "maxLength",
        "minItems",
        "maxItems",
        "uniqueItems",
        "$schema",
    ];
    let Value::Object(m) = v else { return Some(v.clone()) };
    let mut out = serde_json::Map::new();
    for (k, x) in m {
        let k = k.as_str();
        if DROP.contains(&k) {
            continue;
        }
        let cleaned = match k {
            // Maps of name → schema: keep the names, clean each schema.
            "properties" | "$defs" | "definitions" | "patternProperties" => match x {
                Value::Object(props) => {
                    let mut p = serde_json::Map::new();
                    for (name, s) in props {
                        p.insert(name.clone(), clean_schema(s)?);
                    }
                    Value::Object(p)
                }
                other => other.clone(),
            },
            // One schema.
            "items" | "not" | "contains" | "if" | "then" | "else" | "propertyNames" => clean_schema(x)?,
            "additionalProperties" if x.is_object() => return None,
            // Lists of schemas.
            "anyOf" | "allOf" | "oneOf" | "prefixItems" => match x {
                Value::Array(a) => Value::Array(a.iter().map(clean_schema).collect::<Option<Vec<_>>>()?),
                other => other.clone(),
            },
            // Values, not schemas: enum, const, default, examples, type, required, description, …
            _ => x.clone(),
        };
        out.insert(k.to_string(), cleaned);
    }
    if out.get("type").and_then(Value::as_str) == Some("object") || out.contains_key("properties") {
        out.insert("additionalProperties".into(), Value::Bool(false));
    }
    Some(Value::Object(out))
}

impl Anthropic {
    pub fn new(ep: Endpoint, key: Option<ApiKey>) -> CoreResult<Self> {
        let base = ep.url()?;
        let http = http::client(ep.locality);
        Ok(Anthropic { ep, base, key, http, idle: IDLE })
    }

    /// [`Anthropic::new`] on a hosted Hearth: it reaches public addresses only, looking the host up
    /// through `resolver` on every connection (`http::public_client`).
    pub fn public_only(
        ep: Endpoint,
        key: Option<ApiKey>,
        resolver: std::sync::Arc<dyn crate::egress::Resolve>,
    ) -> CoreResult<Self> {
        let base = ep.url()?;
        let http = http::public_client(&base, resolver)?;
        Ok(Anthropic { ep, base, key, http, idle: IDLE })
    }

    #[cfg(test)]
    fn for_test(ep: Endpoint, key: Option<ApiKey>, idle: Duration) -> Self {
        let mut p = Anthropic::new(ep, key).unwrap();
        p.http = http::test_client();
        p.idle = idle;
        p
    }

    fn endpoint(&self, path: &str) -> String {
        let base = self.base.as_str().trim_end_matches('/');
        let base = base.strip_suffix("/v1").unwrap_or(base);
        format!("{base}/v1{path}")
    }

    fn headers(&self, b: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        let b = b.header("anthropic-version", version_for(&self.base));
        match &self.key {
            Some(k) => {
                let mut v = reqwest::header::HeaderValue::from_str(k.expose())
                    .unwrap_or_else(|_| reqwest::header::HeaderValue::from_static(""));
                v.set_sensitive(true);
                b.header("x-api-key", v)
            }
            None => b,
        }
    }

    pub(in crate::ai) fn body(&self, r: &ChatRequest) -> Value {
        let messages: Vec<Value> = r
            .messages
            .iter()
            .map(|m| {
                let role = match m.role {
                    Role::User => "user",
                    Role::Assistant => "assistant",
                };
                let content: Vec<Value> = m
                    .parts
                    .iter()
                    .map(|p| match p {
                        Part::Text(t) => json!({ "type": "text", "text": t }),
                        Part::Image { media_type, data } => json!({
                            "type": "image",
                            "source": { "type": "base64", "media_type": media_type, "data": base64::engine::general_purpose::STANDARD.encode(data) },
                        }),
                        Part::ToolUse { id, name, input } => json!({ "type": "tool_use", "id": id, "name": name, "input": input }),
                        Part::ToolResult { id, content, is_error } => {
                            json!({ "type": "tool_result", "tool_use_id": id, "content": content, "is_error": is_error })
                        }
                    })
                    .collect();
                json!({ "role": role, "content": content })
            })
            .collect();
        let mut body = json!({ "model": r.model, "max_tokens": r.max_tokens, "stream": true, "messages": messages });
        if let Some(s) = &r.system {
            body["system"] = json!(s);
        }
        if !r.tools.is_empty() {
            body["tools"] = r
                .tools
                .iter()
                .map(|t| json!({ "name": t.name, "description": t.description, "input_schema": t.parameters }))
                .collect();
        }
        if let OutputFormat::JsonSchema { schema, .. } = &r.output {
            match clean_schema(schema) {
                Some(s) => body["output_config"] = json!({ "format": { "type": "json_schema", "schema": s } }),
                None => {
                    let note = format!("Answer with JSON only, matching this JSON Schema:\n{schema}");
                    body["system"] = json!(match &r.system {
                        Some(s) => format!("{s}\n\n{note}"),
                        None => note,
                    });
                }
            }
        }
        body
    }

    async fn run(&self, r: &ChatRequest, sink: Option<&DeltaSink>) -> Result<ChatResponse, AiError> {
        self.read(r, sink).await.map_err(|e| http::redact_error(e, self.key.as_ref()))
    }

    async fn read(&self, r: &ChatRequest, sink: Option<&DeltaSink>) -> Result<ChatResponse, AiError> {
        let req = self.headers(self.http.post(self.endpoint("/messages")).json(&self.body(r)));
        let mut res = req.send().await.map_err(http::send_error)?;
        if !res.status().is_success() {
            return Err(http::error_of(res, self.key.as_ref()).await);
        }
        let streaming = res
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("text/event-stream"));
        let mut acc = Acc { model: r.model.clone(), ..Default::default() };
        if !streaming {
            let buf = http::read_capped(&mut res, MAX_BODY, self.idle, true).await?;
            let v: Value =
                serde_json::from_slice(&buf).map_err(|_| AiError::Malformed("the reply is not JSON".into()))?;
            if v["type"] == "error" {
                acc.event(&v.to_string(), sink)?;
            }
            acc.whole(&v, sink);
            return acc.finish();
        }
        let mut sse = SseDecoder::default();
        let mut total = 0;
        'read: while let Some(c) = http::next_chunk(&mut res, self.idle).await? {
            total += c.len();
            if total > MAX_BODY {
                return Err(AiError::Malformed("the reply is too large".into()));
            }
            for ev in sse.push(&c) {
                acc.event(&ev.data, sink)?;
                if acc.stopped {
                    break 'read;
                }
            }
        }
        if let Some(ev) = sse.finish() {
            match acc.event(&ev.data, sink) {
                Ok(()) => {}
                Err(AiError::Malformed(_)) => return Err(AiError::Unreachable("the reply was cut off".into())),
                Err(e) => return Err(e),
            }
        }
        // Never pass part of an answer off as the whole of it.
        if !acc.stopped && acc.stop_reason.is_none() {
            return Err(AiError::Unreachable("the reply was cut off".into()));
        }
        acc.finish()
    }
}

/// A content block being streamed.
enum Block {
    Text,
    Tool {
        id: String,
        name: String,
        json: String,
    },
    /// Thinking and anything else Hearth does not use.
    Other,
}

#[derive(Default)]
struct Acc {
    text: String,
    blocks: BTreeMap<u64, Block>,
    calls: Vec<ToolCall>,
    stop_reason: Option<String>,
    refusal: Option<String>,
    usage: Usage,
    model: String,
    stopped: bool,
}

impl Acc {
    fn push_text(&mut self, t: &str, sink: Option<&DeltaSink>) {
        if t.is_empty() {
            return;
        }
        self.text.push_str(t);
        if let Some(s) = sink {
            let _ = s.send(Delta::Text(t.to_string()));
        }
    }

    fn event(&mut self, data: &str, sink: Option<&DeltaSink>) -> Result<(), AiError> {
        let v: Value =
            serde_json::from_str(data).map_err(|_| AiError::Malformed("a stream event is not JSON".into()))?;
        let index = v["index"].as_u64().unwrap_or(0);
        match v["type"].as_str().unwrap_or("") {
            "message_start" => {
                let m = &v["message"];
                if let Some(id) = m["model"].as_str() {
                    self.model = id.to_string();
                }
                if let Some(n) = m["usage"]["input_tokens"].as_u64() {
                    self.usage.input_tokens = Some(n as u32);
                }
            }
            "content_block_start" => {
                let b = &v["content_block"];
                let block = match b["type"].as_str().unwrap_or("") {
                    "text" => {
                        let t = b["text"].as_str().unwrap_or("").to_string();
                        self.push_text(&t, sink);
                        Block::Text
                    }
                    "tool_use" => Block::Tool {
                        id: b["id"].as_str().unwrap_or_default().into(),
                        name: b["name"].as_str().unwrap_or_default().into(),
                        json: String::new(),
                    },
                    _ => Block::Other,
                };
                self.blocks.insert(index, block);
            }
            "content_block_delta" => {
                let d = &v["delta"];
                match d["type"].as_str().unwrap_or("") {
                    "text_delta" => {
                        let t = d["text"].as_str().unwrap_or("").to_string();
                        self.push_text(&t, sink);
                    }
                    "input_json_delta" => {
                        if let Some(Block::Tool { json, .. }) = self.blocks.get_mut(&index) {
                            json.push_str(d["partial_json"].as_str().unwrap_or(""));
                        }
                    }
                    // thinking_delta, signature_delta: reasoning is never shown or kept.
                    _ => {}
                }
            }
            "content_block_stop" => {
                if let Some(Block::Tool { id, name, json }) = self.blocks.remove(&index) {
                    let raw = if json.trim().is_empty() { "{}".to_string() } else { json };
                    self.calls.push(ToolCall {
                        id,
                        name,
                        arguments: serde_json::from_str(&raw).ok(),
                        arguments_raw: raw,
                    });
                }
            }
            "message_delta" => {
                if let Some(s) = v["delta"]["stop_reason"].as_str() {
                    self.stop_reason = Some(s.to_string());
                    if s == "refusal" {
                        let why = v["delta"]["stop_details"]["explanation"]
                            .as_str()
                            .or(v["delta"]["stop_details"]["category"].as_str())
                            .unwrap_or("the model declined this request");
                        self.refusal = Some(why.chars().take(300).collect());
                    }
                }
                if let Some(n) = v["usage"]["output_tokens"].as_u64() {
                    self.usage.output_tokens = Some(n as u32);
                }
            }
            "message_stop" => self.stopped = true,
            "error" => {
                let e = &v["error"];
                let kind = e["type"].as_str().unwrap_or("");
                return Err(from_error_kind(kind, None, e["message"].as_str().unwrap_or("error")));
            }
            // ping and anything new.
            _ => {}
        }
        Ok(())
    }

    /// A whole (non-streamed) message.
    fn whole(&mut self, v: &Value, sink: Option<&DeltaSink>) {
        if let Some(m) = v["model"].as_str() {
            self.model = m.to_string();
        }
        for b in v["content"].as_array().into_iter().flatten() {
            match b["type"].as_str().unwrap_or("") {
                "text" => {
                    let t = b["text"].as_str().unwrap_or("").to_string();
                    self.push_text(&t, sink);
                }
                "tool_use" => self.calls.push(ToolCall {
                    id: b["id"].as_str().unwrap_or_default().into(),
                    name: b["name"].as_str().unwrap_or_default().into(),
                    arguments_raw: b["input"].to_string(),
                    arguments: Some(b["input"].clone()),
                }),
                _ => {}
            }
        }
        self.stop_reason = v["stop_reason"].as_str().map(String::from);
        if self.stop_reason.as_deref() == Some("refusal") {
            self.refusal = Some("the model declined this request".into());
        }
        if let Some(n) = v["usage"]["input_tokens"].as_u64() {
            self.usage.input_tokens = Some(n as u32);
        }
        if let Some(n) = v["usage"]["output_tokens"].as_u64() {
            self.usage.output_tokens = Some(n as u32);
        }
        self.stopped = true;
    }

    fn finish(self) -> Result<ChatResponse, AiError> {
        if let Some(why) = self.refusal {
            return Err(AiError::Refused(why));
        }
        let stop = match self.stop_reason.as_deref() {
            Some("max_tokens") | Some("model_context_window_exceeded") => StopReason::MaxTokens,
            Some("tool_use") => StopReason::ToolUse,
            _ if !self.calls.is_empty() => StopReason::ToolUse,
            _ => StopReason::End,
        };
        Ok(ChatResponse { text: self.text, tool_calls: self.calls, stop, usage: self.usage, model: self.model })
    }
}

#[async_trait::async_trait]
impl Provider for Anthropic {
    fn id(&self) -> &str {
        &self.ep.id
    }

    fn locality(&self) -> Locality {
        self.ep.locality
    }

    async fn chat(&self, req: Cleared<ChatRequest>, sink: Option<&DeltaSink>) -> Result<ChatResponse, AiError> {
        guard(self, &req)?;
        let r = req.get();
        http::within(r.timeout, self.run(r, sink)).await
    }

    /// `GET /v1/models`, following `has_more` / `last_id` (at most 20 pages). `max_input_tokens` is
    /// the context window.
    async fn list_models(&self) -> Result<Vec<ModelInfo>, AiError> {
        let mut out = vec![];
        let mut after: Option<String> = None;
        for _ in 0..20 {
            let mut url = self.endpoint("/models?limit=100");
            if let Some(a) = &after {
                url.push_str(&format!("&after_id={a}"));
            }
            let req = self.headers(self.http.get(url));
            let idle = self.idle;
            let body = http::within(Duration::from_secs(15), async {
                let mut res = req.send().await.map_err(http::send_error)?;
                if !res.status().is_success() {
                    return Err(http::error_of(res, self.key.as_ref()).await);
                }
                http::read_capped(&mut res, MAX_BODY, idle, true).await
            })
            .await?;
            let v: Value =
                serde_json::from_slice(&body).map_err(|_| AiError::Malformed("the model list is not JSON".into()))?;
            for m in v["data"].as_array().into_iter().flatten() {
                if let Some(id) = m["id"].as_str() {
                    let ctx = m["max_input_tokens"].as_u64().map(|n| n.min(u32::MAX as u64) as u32);
                    out.push(ModelInfo { name: id.to_string(), context_tokens: ctx });
                }
            }
            match (v["has_more"].as_bool(), v["last_id"].as_str()) {
                (Some(true), Some(last)) => after = Some(last.to_string()),
                _ => return Ok(out),
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::DataClass;
    use crate::ai::testing::{FakeServer, Mode, Reply};

    fn ep(base: &str, locality: Locality) -> Endpoint {
        Endpoint { id: "a1".into(), base_url: base.into(), locality }
    }

    fn req() -> ChatRequest {
        ChatRequest {
            meta: RequestMeta { prompt_key: "t".into(), feature_key: "test".into() },
            model: "claude-haiku-5-5".into(),
            system: Some("Be brief.".into()),
            messages: vec![Message::user("Hello")],
            tools: vec![],
            output: OutputFormat::Text,
            max_tokens: 1024,
            timeout: Duration::from_secs(10),
        }
    }

    fn client(s: &FakeServer, key: Option<&str>) -> Anthropic {
        Anthropic::for_test(ep(&s.base, Locality::Local), key.map(|k| ApiKey::new(k).unwrap()), Duration::from_secs(5))
    }

    async fn chat(p: &Anthropic, r: ChatRequest, sink: Option<&DeltaSink>) -> Result<ChatResponse, AiError> {
        p.chat(Cleared::new(r, DataClass::D1, p.locality()), sink).await
    }

    const MSG: &str = "POST /v1/messages";

    #[tokio::test]
    async fn headers_and_version_by_host() {
        let s = FakeServer::start(vec![(MSG, Reply::sse("anthropic/text_stream.sse"))]).await;
        chat(&client(&s, Some("sk-ant-test-1234567")), req(), None).await.unwrap();
        let got = s.last();
        assert_eq!(got.headers["anthropic-version"], COMPAT_VERSION);
        assert_eq!(got.headers["x-api-key"], "sk-ant-test-1234567");
        assert!(!got.headers.contains_key("authorization"));
        let official = reqwest::Url::parse("https://api.anthropic.com").unwrap();
        assert_eq!(version_for(&official), "2026-10-21");
        assert_eq!(version_for(&reqwest::Url::parse("http://localhost:8080").unwrap()), "2023-06-01");
        // Without a key, no key header.
        chat(&client(&s, None), req(), None).await.unwrap();
        assert!(!s.last().headers.contains_key("x-api-key"));
    }

    #[tokio::test]
    async fn no_sampling_thinking_or_tool_choice_sent() {
        let p = Anthropic::new(ep("https://api.anthropic.com", Locality::Cloud), None).unwrap();
        let mut r = req();
        r.tools =
            vec![ToolSpec { name: "add".into(), description: "Add".into(), parameters: json!({ "type": "object" }) }];
        let b = p.body(&r);
        for k in ["temperature", "top_p", "top_k", "thinking", "tool_choice", "output_format"] {
            assert!(b.get(k).is_none(), "{k} is never sent");
        }
        assert_eq!(b["system"], "Be brief.");
        assert_eq!(b["tools"][0]["input_schema"], json!({ "type": "object" }));
        assert_eq!(p.endpoint("/messages"), "https://api.anthropic.com/v1/messages");
        let p = Anthropic::new(ep("http://localhost:8080/v1/", Locality::Local), None).unwrap();
        assert_eq!(p.endpoint("/messages"), "http://localhost:8080/v1/messages", "a base with /v1 is accepted");
    }

    #[tokio::test]
    async fn output_config_schema_cleaned() {
        let s = FakeServer::start(vec![(MSG, Reply::sse("anthropic/json_stream.sse"))]).await;
        let mut r = req();
        r.output = OutputFormat::JsonSchema {
            name: "sum".into(),
            schema: json!({
                "$schema": "https://json-schema.org/draft/2020-12/schema",
                "type": "object",
                "properties": {
                    "sum": { "type": "integer", "minimum": 0, "maximum": 100 },
                    "steps": { "type": "array", "maxItems": 3, "items": { "type": "object", "properties": { "say": { "type": "string", "maxLength": 40 } } } }
                },
                "required": ["sum"],
                "additionalProperties": true
            }),
        };
        let out = chat(&client(&s, None), r, None).await.unwrap();
        assert_eq!(serde_json::from_str::<Value>(&out.text).unwrap(), json!({ "sum": 5 }));
        let golden: Value =
            serde_json::from_str(include_str!("../../../../fixtures/ai/anthropic/request_json.json")).unwrap();
        assert_eq!(s.last().json(), golden);
    }

    #[tokio::test]
    async fn image_block_shape() {
        let p = Anthropic::new(ep("http://localhost:8080", Locality::Local), None).unwrap();
        let mut r = req();
        r.messages = vec![Message {
            role: Role::User,
            parts: vec![
                Part::Image { media_type: "image/png".into(), data: vec![1, 2, 3] },
                Part::Text("Colour?".into()),
            ],
        }];
        assert_eq!(
            p.body(&r)["messages"][0]["content"],
            json!([
                { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "AQID" } },
                { "type": "text", "text": "Colour?" }
            ])
        );
    }

    #[tokio::test]
    async fn text_stream_ignores_thinking() {
        let s = FakeServer::start(vec![(MSG, Reply::sse("anthropic/text_stream.sse"))]).await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let r = chat(&client(&s, None), req(), Some(&tx)).await.unwrap();
        drop(tx);
        let mut pieces = vec![];
        while let Some(Delta::Text(t)) = rx.recv().await {
            pieces.push(t);
        }
        assert_eq!(r.text, "Hello, Student A!");
        assert_eq!(pieces.concat(), r.text, "no thinking text in the stream");
        assert_eq!((r.stop, r.usage), (StopReason::End, Usage { input_tokens: Some(18), output_tokens: Some(9) }));
        assert_eq!(r.model, "claude-haiku-5-5");
    }

    #[tokio::test]
    async fn input_json_delta_joins_at_block_stop() {
        let s = FakeServer::start(vec![(MSG, Reply::sse("anthropic/tool_use_stream.sse"))]).await;
        let r = chat(&client(&s, None), req(), None).await.unwrap();
        assert_eq!(r.stop, StopReason::ToolUse);
        assert_eq!(r.text, "Adding them.");
        assert_eq!(r.tool_calls.len(), 1);
        assert_eq!((r.tool_calls[0].id.as_str(), r.tool_calls[0].name.as_str()), ("toolu_01", "add"));
        assert_eq!(r.tool_calls[0].arguments, Some(json!({ "a": 2, "b": 3 })));
    }

    #[tokio::test]
    async fn refusal_stop_reason() {
        let s = FakeServer::start(vec![(MSG, Reply::sse("anthropic/refusal_stream.sse"))]).await;
        let e = chat(&client(&s, None), req(), None).await.unwrap_err();
        assert_eq!(e, AiError::Refused("This request was declined.".into()));
    }

    #[tokio::test]
    async fn overloaded_error_event_is_server_529() {
        let s = FakeServer::start(vec![(MSG, Reply::sse("anthropic/error_overloaded.sse"))]).await;
        let e = chat(&client(&s, None), req(), None).await.unwrap_err();
        assert_eq!(e, AiError::Server { status: 529 });
        assert!(e.try_next(), "another model may be tried");
    }

    #[tokio::test]
    async fn error_401_is_auth_and_message_has_no_key() {
        let s = FakeServer::start(vec![(MSG, Reply::json(401, "anthropic/error_401_echo.json"))]).await;
        let e = chat(&client(&s, Some("sk-test-SENTINEL-7f3a")), req(), None).await.unwrap_err();
        assert_eq!(e, AiError::Auth);
        let s = FakeServer::start(vec![(MSG, Reply::json(400, "anthropic/error_401_echo.json"))]).await;
        let AiError::BadRequest(m) = chat(&client(&s, Some("sk-test-SENTINEL-7f3a")), req(), None).await.unwrap_err()
        else {
            panic!()
        };
        assert!(!m.contains("SENTINEL") && m.contains("[redacted]"), "{m}");
    }

    #[tokio::test]
    async fn cut_off_stream_is_an_error() {
        let s =
            FakeServer::start(vec![(MSG, Reply::sse("anthropic/text_stream.sse").mode(Mode::CloseMidStream))]).await;
        assert_eq!(
            chat(&client(&s, None), req(), None).await.unwrap_err(),
            AiError::Unreachable("the reply was cut off".into())
        );
    }

    #[tokio::test]
    async fn models_paginate_and_read_max_input_tokens() {
        let s = FakeServer::start(vec![
            ("GET /v1/models?limit=100", Reply::json(200, "anthropic/models_page1.json")),
            ("GET /v1/models?limit=100&after_id=claude-sonnet-5-5", Reply::json(200, "anthropic/models_page2.json")),
        ])
        .await;
        let models = client(&s, None).list_models().await.unwrap();
        let got: Vec<(&str, Option<u32>)> = models.iter().map(|m| (m.name.as_str(), m.context_tokens)).collect();
        assert_eq!(
            got,
            [
                ("claude-opus-5-5", Some(1_000_000)),
                ("claude-sonnet-5-5", Some(1_000_000)),
                ("claude-haiku-4-5", Some(200_000))
            ]
        );
        assert_eq!(s.requests().len(), 2);
    }

    #[tokio::test]
    async fn d3_to_cloud_refused_by_adapter() {
        let s = FakeServer::start(vec![(MSG, Reply::sse("anthropic/text_stream.sse"))]).await;
        let p = Anthropic::for_test(ep(&s.base, Locality::Cloud), None, Duration::from_secs(5));
        let e = p.chat(Cleared::new(req(), DataClass::D3, Locality::Cloud), None).await.unwrap_err();
        assert!(matches!(e, AiError::Policy(_)));
        assert!(s.requests().is_empty());
    }

    // ---- privacy review (S295)

    #[test]
    fn schema_cleaning_walks_the_structure() {
        // A property named like a dropped keyword is kept; limits are dropped from the schemas.
        let s = json!({ "type": "object", "properties": {
            "score": { "type": "integer", "minimum": 0 },
            "maximum": { "type": "integer" },
            "level": { "enum": ["minimum", "maximum"] }
        }, "required": ["score", "maximum"] });
        let c = clean_schema(&s).unwrap();
        assert_eq!(c["properties"]["maximum"], json!({ "type": "integer" }));
        assert_eq!(c["properties"]["score"], json!({ "type": "integer" }));
        assert_eq!(c["properties"]["level"]["enum"], json!(["minimum", "maximum"]));
        assert_eq!(c["additionalProperties"], json!(false));
        // A map-typed object cannot be closed: the schema goes in the system prompt instead.
        let map = json!({ "type": "object", "properties": { "scores": { "type": "object", "additionalProperties": { "type": "integer" } } } });
        assert_eq!(clean_schema(&map), None);
        let p = Anthropic::new(ep("http://localhost:8080", Locality::Local), None).unwrap();
        let mut r = req();
        r.output = OutputFormat::JsonSchema { name: "x".into(), schema: map };
        let b = p.body(&r);
        assert!(b.get("output_config").is_none());
        assert!(b["system"].as_str().unwrap().contains("Answer with JSON only"));
    }

    #[tokio::test]
    async fn error_events_are_redacted_and_classified() {
        let body = "event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"invalid_request_error\",\"message\":\"bad x-api-key: sk-test-SENTINEL-7f3a\"}}\n\n";
        let s = FakeServer::start(vec![(MSG, Reply::inline(200, "text/event-stream", body))]).await;
        let e = chat(&client(&s, Some("sk-test-SENTINEL-7f3a")), req(), None).await.unwrap_err();
        let AiError::BadRequest(m) = e else { panic!("{e:?}") };
        assert!(!m.contains("SENTINEL"), "{m}");
        let body =
            "event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"something_new\",\"message\":\"x\"}}\n\n";
        let s = FakeServer::start(vec![(MSG, Reply::inline(200, "text/event-stream", body))]).await;
        assert_eq!(chat(&client(&s, None), req(), None).await.unwrap_err(), AiError::Server { status: 500 });
    }
}
