//! OpenAI-compatible Chat Completions (AI_INTEGRATION §4.1): Ollama, llama.cpp `llama-server`,
//! LM Studio, vLLM, OpenAI and hosted compatible providers. The base URL includes `/v1`.
//!
//! Requests stream (`stream: true`, with usage in the last chunk). Tools are `function` tools,
//! structured output is `response_format: json_schema`, and images are data URLs. A server that
//! ignores `stream` and answers with one JSON body is read too.

use std::collections::BTreeMap;
use std::time::Duration;

use base64::Engine;
use serde_json::{Value, json};

use super::Locality;
use super::http::{self, IDLE, MAX_BODY};
use super::key::ApiKey;
use super::provider::{AiError, Cleared, Provider, from_error_kind, guard};
use super::sse::SseDecoder;
use super::types::*;
use crate::{CoreError, CoreResult};

/// Where a provider is: its id, base URL and locality.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub id: String,
    pub base_url: String,
    pub locality: Locality,
}

impl Endpoint {
    pub(in crate::ai) fn url(&self) -> CoreResult<reqwest::Url> {
        reqwest::Url::parse(self.base_url.trim_end_matches('/'))
            .map_err(|_| CoreError::invalid("baseUrl", "That is not a valid URL"))
    }
}

pub struct OpenAiCompat {
    ep: Endpoint,
    base: reqwest::Url,
    key: Option<ApiKey>,
    http: reqwest::Client,
    idle: Duration,
}

impl OpenAiCompat {
    pub fn new(ep: Endpoint, key: Option<ApiKey>) -> CoreResult<Self> {
        let base = ep.url()?;
        let http = http::client(ep.locality);
        Ok(OpenAiCompat { ep, base, key, http, idle: IDLE })
    }

    /// [`OpenAiCompat::new`] on a hosted Hearth: it reaches public addresses only, looking the host
    /// up through `resolver` on every connection (`http::public_client`).
    pub fn public_only(
        ep: Endpoint,
        key: Option<ApiKey>,
        resolver: std::sync::Arc<dyn crate::egress::Resolve>,
    ) -> CoreResult<Self> {
        let base = ep.url()?;
        let http = http::public_client(&base, resolver)?;
        Ok(OpenAiCompat { ep, base, key, http, idle: IDLE })
    }

    #[cfg(test)]
    pub(in crate::ai) fn for_test(ep: Endpoint, key: Option<ApiKey>, idle: Duration) -> Self {
        let mut p = OpenAiCompat::new(ep, key).unwrap();
        p.http = http::test_client();
        p.idle = idle;
        p
    }

    fn endpoint(&self, path: &str) -> String {
        format!("{}{path}", self.base.as_str().trim_end_matches('/'))
    }

    fn authorize(&self, b: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.key {
            Some(k) => {
                let mut v = reqwest::header::HeaderValue::from_str(&format!("Bearer {}", k.expose()))
                    .unwrap_or_else(|_| reqwest::header::HeaderValue::from_static(""));
                v.set_sensitive(true);
                b.header(reqwest::header::AUTHORIZATION, v)
            }
            None => b,
        }
    }

    /// The request body. OpenAI's own API wants `max_completion_tokens`; other servers `max_tokens`.
    pub(in crate::ai) fn body(&self, r: &ChatRequest) -> Value {
        let mut messages = vec![];
        if let Some(s) = &r.system {
            messages.push(json!({ "role": "system", "content": s }));
        }
        for m in &r.messages {
            let role = match m.role {
                Role::User => "user",
                Role::Assistant => "assistant",
            };
            let mut content = vec![];
            let mut calls = vec![];
            for p in &m.parts {
                match p {
                    Part::Text(t) => content.push(json!({ "type": "text", "text": t })),
                    Part::Image { media_type, data } => {
                        let b64 = base64::engine::general_purpose::STANDARD.encode(data);
                        content.push(json!({ "type": "image_url", "image_url": { "url": format!("data:{media_type};base64,{b64}") } }));
                    }
                    Part::ToolUse { id, name, input } => calls.push(
                        json!({ "id": id, "type": "function", "function": { "name": name, "arguments": input.to_string() } }),
                    ),
                    Part::ToolResult { id, content: c, .. } => {
                        messages.push(json!({ "role": "tool", "tool_call_id": id, "content": c }))
                    }
                }
            }
            if content.is_empty() && calls.is_empty() {
                continue;
            }
            // Plain text goes as a string, which every compatible server accepts.
            let content = match content.as_slice() {
                [] => Value::Null,
                [one] if one["type"] == "text" => one["text"].clone(),
                _ => Value::Array(content),
            };
            let mut msg = json!({ "role": role, "content": content });
            if !calls.is_empty() {
                msg["tool_calls"] = Value::Array(calls);
            }
            messages.push(msg);
        }
        let limit = if http::host_of(&self.base) == "api.openai.com" { "max_completion_tokens" } else { "max_tokens" };
        let mut body = json!({
            "model": r.model,
            "messages": messages,
            "stream": true,
            "stream_options": { "include_usage": true },
            limit: r.max_tokens,
        });
        if !r.tools.is_empty() {
            body["tools"] = r
                .tools
                .iter()
                .map(|t| json!({ "type": "function", "function": { "name": t.name, "description": t.description, "parameters": t.parameters } }))
                .collect();
        }
        if let OutputFormat::JsonSchema { name, schema } = &r.output {
            // Not "strict": strict mode refuses many ordinary schemas. Hearth validates every answer.
            body["response_format"] =
                json!({ "type": "json_schema", "json_schema": { "name": name, "schema": schema } });
        }
        body
    }

    async fn run(&self, r: &ChatRequest, sink: Option<&DeltaSink>) -> Result<ChatResponse, AiError> {
        self.read(r, sink).await.map_err(|e| http::redact_error(e, self.key.as_ref()))
    }

    async fn read(&self, r: &ChatRequest, sink: Option<&DeltaSink>) -> Result<ChatResponse, AiError> {
        let req = self.http.post(self.endpoint("/chat/completions")).json(&self.body(r));
        let mut res = self.authorize(req).send().await.map_err(http::send_error)?;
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
            acc.whole(&v, sink)?;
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
                if acc.event(&ev.data, sink)? {
                    break 'read;
                }
            }
        }
        if let Some(ev) = sse.finish() {
            // An unterminated last event that does not parse is half of one.
            match acc.event(&ev.data, sink) {
                Ok(_) => {}
                Err(AiError::Malformed(_)) => return Err(AiError::Unreachable("the reply was cut off".into())),
                Err(e) => return Err(e),
            }
        }
        // Only a finish reason says the answer is whole: a stream that stops without one (even after
        // `[DONE]`) was cut off, and part of an answer is never passed off as the whole of it.
        if acc.finish.is_none() {
            return Err(AiError::Unreachable("the reply was cut off".into()));
        }
        acc.finish()
    }
}

/// What has arrived so far.
#[derive(Default)]
struct Acc {
    text: String,
    refusal: String,
    calls: BTreeMap<u64, (String, String, String)>,
    /// The entry a tool-call fragment without an `index` continues.
    last_call: Option<u64>,
    finish: Option<String>,
    usage: Usage,
    model: String,
}

impl Acc {
    /// One SSE `data`. Returns true at `[DONE]`.
    fn event(&mut self, data: &str, sink: Option<&DeltaSink>) -> Result<bool, AiError> {
        if data.trim() == "[DONE]" {
            return Ok(true);
        }
        let v: Value =
            serde_json::from_str(data).map_err(|_| AiError::Malformed("a stream event is not JSON".into()))?;
        // Errors come under "error", or (older vLLM) as an object of type "error".
        let err = v.get("error").filter(|e| !e.is_null()).cloned().or_else(|| {
            let loose = v.get("choices").is_none() && v.get("message").is_some() && v.get("code").is_some();
            (v["object"] == "error" || loose).then(|| v.clone())
        });
        if let Some(e) = err {
            let e = if e.is_object() { e } else { serde_json::json!({ "message": e }) };
            let kind = e["type"].as_str().or(e["code"].as_str()).unwrap_or("");
            let code = e["code"].as_u64().or(e["status"].as_u64());
            return Err(from_error_kind(kind, code, e["message"].as_str().unwrap_or("error")));
        }
        if let Some(m) = v["model"].as_str() {
            self.model = m.to_string();
        }
        self.usage_of(&v["usage"]);
        if let Some(choice) = v["choices"].get(0) {
            let d = &choice["delta"];
            if let Some(t) = d["content"].as_str().filter(|t| !t.is_empty()) {
                self.text.push_str(t);
                if let Some(s) = sink {
                    let _ = s.send(Delta::Text(t.to_string()));
                }
            }
            if let Some(r) = d["refusal"].as_str() {
                self.refusal.push_str(r);
            }
            for tc in d["tool_calls"].as_array().into_iter().flatten() {
                let id = tc["id"].as_str().filter(|s| !s.is_empty());
                // Without an index, a fragment with a new id starts a new call; others continue the last.
                let i = match tc["index"].as_u64() {
                    Some(i) => i,
                    None => match (self.last_call, id) {
                        (Some(l), Some(id)) if self.calls.get(&l).is_some_and(|c| c.0 != id) => {
                            self.calls.keys().max().map_or(0, |m| m + 1)
                        }
                        (Some(l), _) => l,
                        (None, _) => 0,
                    },
                };
                self.last_call = Some(i);
                let e = self.calls.entry(i).or_default();
                if let Some(id) = id {
                    e.0 = id.to_string();
                }
                if let Some(n) = tc["function"]["name"].as_str().filter(|n| !n.is_empty()) {
                    if e.1.is_empty() || e.1 == n {
                        e.1 = n.to_string();
                    } else {
                        e.1.push_str(n);
                    }
                }
                if let Some(a) = tc["function"]["arguments"].as_str() {
                    e.2.push_str(a);
                }
            }
            if let Some(f) = choice["finish_reason"].as_str() {
                self.finish = Some(f.to_string());
            }
        }
        Ok(false)
    }

    /// A whole (non-streamed) reply.
    fn whole(&mut self, v: &Value, sink: Option<&DeltaSink>) -> Result<(), AiError> {
        if v.get("error").is_some_and(|e| !e.is_null()) || v["object"] == "error" {
            self.event(&v.to_string(), sink)?;
        }
        if let Some(m) = v["model"].as_str() {
            self.model = m.to_string();
        }
        self.usage_of(&v["usage"]);
        let choice = v["choices"].get(0).ok_or_else(|| AiError::Malformed("the reply has no choices".into()))?;
        let m = &choice["message"];
        if let Some(t) = m["content"].as_str() {
            self.text.push_str(t);
            if let Some(s) = sink {
                let _ = s.send(Delta::Text(t.to_string()));
            }
        }
        if let Some(r) = m["refusal"].as_str() {
            self.refusal.push_str(r);
        }
        for (i, tc) in m["tool_calls"].as_array().into_iter().flatten().enumerate() {
            let f = &tc["function"];
            let args = match &f["arguments"] {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            self.calls.insert(
                i as u64,
                (tc["id"].as_str().unwrap_or_default().into(), f["name"].as_str().unwrap_or_default().into(), args),
            );
        }
        self.finish = choice["finish_reason"].as_str().map(String::from);
        Ok(())
    }

    fn usage_of(&mut self, u: &Value) {
        if let Some(n) = u["prompt_tokens"].as_u64() {
            self.usage.input_tokens = Some(n as u32);
        }
        if let Some(n) = u["completion_tokens"].as_u64() {
            self.usage.output_tokens = Some(n as u32);
        }
    }

    fn finish(self) -> Result<ChatResponse, AiError> {
        if !self.refusal.is_empty() {
            return Err(AiError::Refused(self.refusal.chars().take(300).collect()));
        }
        let tool_calls: Vec<ToolCall> = self
            .calls
            .into_values()
            .enumerate()
            .map(|(i, (id, name, raw))| ToolCall {
                id: if id.is_empty() { format!("call_{i}") } else { id },
                name,
                arguments: serde_json::from_str(&raw).ok(),
                arguments_raw: raw,
            })
            .collect();
        let stop = match self.finish.as_deref() {
            Some("length") => StopReason::MaxTokens,
            Some("tool_calls") | Some("function_call") => StopReason::ToolUse,
            Some("content_filter") => {
                return Err(AiError::Refused("the provider's content filter stopped the answer".into()));
            }
            Some("stop") | None if !tool_calls.is_empty() => StopReason::ToolUse,
            Some("stop") | None => StopReason::End,
            // "error" and anything unknown: the answer did not finish properly.
            Some(_) => return Err(AiError::Unreachable("the reply was cut off".into())),
        };
        Ok(ChatResponse { text: self.text, tool_calls, stop, usage: self.usage, model: self.model })
    }
}

#[async_trait::async_trait]
impl Provider for OpenAiCompat {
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

    /// `GET /models`. Context lengths come from the fields some servers add (`context_length`,
    /// `max_model_len`, `context_window`).
    async fn list_models(&self) -> Result<Vec<ModelInfo>, AiError> {
        let req = self.authorize(self.http.get(self.endpoint("/models")));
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
        let models = v["data"].as_array().ok_or_else(|| AiError::Malformed("the model list has no data".into()))?;
        Ok(models
            .iter()
            .filter_map(|m| {
                let name = m["id"].as_str()?.to_string();
                let ctx = ["context_length", "max_model_len", "context_window"]
                    .iter()
                    .find_map(|k| m[*k].as_u64())
                    .map(|n| n.min(u32::MAX as u64) as u32);
                Some(ModelInfo { name, context_tokens: ctx })
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::DataClass;
    use crate::ai::testing::{FakeServer, Mode, Reply};

    fn ep(base: &str, locality: Locality) -> Endpoint {
        Endpoint { id: "p1".into(), base_url: format!("{base}/v1"), locality }
    }

    fn req(key: &str) -> ChatRequest {
        ChatRequest {
            meta: RequestMeta { prompt_key: key.into(), feature_key: "test".into() },
            model: "llama3.1:8b".into(),
            system: Some("Be brief.".into()),
            messages: vec![Message::user("Hello")],
            tools: vec![],
            output: OutputFormat::Text,
            max_tokens: 256,
            timeout: Duration::from_secs(10),
        }
    }

    async fn chat(p: &OpenAiCompat, r: ChatRequest, sink: Option<&DeltaSink>) -> Result<ChatResponse, AiError> {
        p.chat(Cleared::new(r, DataClass::D1, p.locality()), sink).await
    }

    fn local(s: &FakeServer, key: Option<&str>) -> OpenAiCompat {
        OpenAiCompat::for_test(
            ep(&s.base, Locality::Local),
            key.map(|k| ApiKey::new(k).unwrap()),
            Duration::from_secs(5),
        )
    }

    const CHAT: &str = "POST /v1/chat/completions";

    #[tokio::test]
    async fn text_stream_assembles_and_emits_deltas() {
        let s = FakeServer::start(vec![(CHAT, Reply::sse("openai/chat_stream.sse"))]).await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let r = chat(&local(&s, None), req("t"), Some(&tx)).await.unwrap();
        drop(tx);
        let mut pieces = vec![];
        while let Some(Delta::Text(t)) = rx.recv().await {
            pieces.push(t);
        }
        assert_eq!(r.text, "Hello, Student A!");
        assert_eq!(pieces.concat(), r.text);
        assert!(pieces.len() > 1, "streamed in pieces");
        assert_eq!(r.stop, StopReason::End);
        assert_eq!(r.model, "llama3.1:8b");
    }

    #[tokio::test]
    async fn usage_from_final_chunk() {
        let s = FakeServer::start(vec![(CHAT, Reply::sse("openai/chat_stream.sse"))]).await;
        let r = chat(&local(&s, None), req("t"), None).await.unwrap();
        assert_eq!(r.usage, Usage { input_tokens: Some(21), output_tokens: Some(6) });
        let body = s.last().json();
        assert_eq!(
            (body["stream"].clone(), body["stream_options"]["include_usage"].clone()),
            (json!(true), json!(true))
        );
        assert_eq!(body["messages"][0], json!({ "role": "system", "content": "Be brief." }));
        assert_eq!(body["messages"][1], json!({ "role": "user", "content": "Hello" }));
    }

    #[tokio::test]
    async fn tool_call_fragments_join() {
        let s = FakeServer::start(vec![(CHAT, Reply::sse("openai/tools_stream.sse"))]).await;
        let mut r = req("t");
        r.tools =
            vec![ToolSpec { name: "add".into(), description: "Add".into(), parameters: json!({ "type": "object" }) }];
        let out = chat(&local(&s, None), r, None).await.unwrap();
        assert_eq!(out.stop, StopReason::ToolUse);
        assert_eq!(out.tool_calls.len(), 1);
        assert_eq!((out.tool_calls[0].id.as_str(), out.tool_calls[0].name.as_str()), ("call_7", "add"));
        assert_eq!(out.tool_calls[0].arguments, Some(json!({ "a": 2, "b": 3 })));
        assert_eq!(s.last().json()["tools"][0]["function"]["name"], "add");
    }

    #[tokio::test]
    async fn json_schema_request_matches_golden() {
        let s = FakeServer::start(vec![(CHAT, Reply::sse("openai/json_schema_stream.sse"))]).await;
        let mut r = req("t");
        r.output = OutputFormat::JsonSchema {
            name: "sum".into(),
            schema: json!({ "type": "object", "properties": { "sum": { "type": "integer" } }, "required": ["sum"] }),
        };
        let out = chat(&local(&s, None), r, None).await.unwrap();
        assert_eq!(serde_json::from_str::<Value>(&out.text).unwrap(), json!({ "sum": 5 }));
        let golden: Value =
            serde_json::from_str(include_str!("../../../../fixtures/ai/openai/request_json_schema.json")).unwrap();
        assert_eq!(s.last().json(), golden);
    }

    #[tokio::test]
    async fn image_sent_as_data_url() {
        let s = FakeServer::start(vec![(CHAT, Reply::sse("openai/chat_stream.sse"))]).await;
        let mut r = req("t");
        r.messages = vec![Message {
            role: Role::User,
            parts: vec![
                Part::Text("Colour?".into()),
                Part::Image { media_type: "image/png".into(), data: vec![1, 2, 3] },
            ],
        }];
        chat(&local(&s, None), r, None).await.unwrap();
        let golden: Value =
            serde_json::from_str(include_str!("../../../../fixtures/ai/openai/request_image.json")).unwrap();
        assert_eq!(s.last().json()["messages"], golden["messages"]);
    }

    #[tokio::test]
    async fn refusal_maps_to_refused() {
        let s = FakeServer::start(vec![(CHAT, Reply::sse("openai/refusal_stream.sse"))]).await;
        let e = chat(&local(&s, None), req("t"), None).await.unwrap_err();
        assert_eq!(e, AiError::Refused("I can't help with that.".into()));
    }

    #[tokio::test]
    async fn plain_json_body_parsed() {
        let s = FakeServer::start(vec![(CHAT, Reply::json(200, "openai/plain.json"))]).await;
        let r = chat(&local(&s, None), req("t"), None).await.unwrap();
        assert_eq!((r.text.as_str(), r.usage.output_tokens), ("Hi there.", Some(3)));
    }

    #[tokio::test]
    async fn auth_header_only_with_key() {
        let s = FakeServer::start(vec![(CHAT, Reply::sse("openai/chat_stream.sse"))]).await;
        chat(&local(&s, None), req("t"), None).await.unwrap();
        assert!(!s.last().headers.contains_key("authorization"));
        chat(&local(&s, Some("sk-test-abc123456")), req("t"), None).await.unwrap();
        assert_eq!(s.last().headers["authorization"], "Bearer sk-test-abc123456");
    }

    #[tokio::test]
    async fn error_401_is_auth_and_message_has_no_key() {
        let s = FakeServer::start(vec![(CHAT, Reply::json(401, "openai/error_401_echo.json"))]).await;
        let e = chat(&local(&s, Some("sk-test-SENTINEL-7f3a")), req("t"), None).await.unwrap_err();
        assert_eq!(e, AiError::Auth);
        assert!(!format!("{e} {e:?}").contains("SENTINEL"));
        // A 400 carries the provider's message, redacted.
        let s = FakeServer::start(vec![(CHAT, Reply::json(400, "openai/error_401_echo.json"))]).await;
        let AiError::BadRequest(m) = chat(&local(&s, Some("sk-test-SENTINEL-7f3a")), req("t"), None).await.unwrap_err()
        else {
            panic!()
        };
        assert!(!m.contains("SENTINEL") && m.contains("[redacted]"), "{m}");
    }

    #[tokio::test]
    async fn retry_after_on_429_and_503_is_server() {
        let s =
            FakeServer::start(vec![(CHAT, Reply::json(429, "openai/error_429.json").header("Retry-After", "7"))]).await;
        let e = chat(&local(&s, None), req("t"), None).await.unwrap_err();
        assert_eq!(e, AiError::RateLimited { retry_after: Some(Duration::from_secs(7)) });
        let s = FakeServer::start(vec![(CHAT, Reply::json(503, "openai/error_503.json"))]).await;
        assert_eq!(chat(&local(&s, None), req("t"), None).await.unwrap_err(), AiError::Server { status: 503 });
    }

    #[tokio::test]
    async fn idle_stream_times_out_and_cut_off_is_unreachable() {
        let s = FakeServer::start(vec![(CHAT, Reply::sse("openai/chat_stream.sse").mode(Mode::Hang))]).await;
        let p = OpenAiCompat::for_test(ep(&s.base, Locality::Local), None, Duration::from_millis(200));
        assert_eq!(chat(&p, req("t"), None).await.unwrap_err(), AiError::Timeout);
        // The request's own timeout also bounds the whole call.
        let mut r = req("t");
        r.timeout = Duration::from_millis(300);
        let slow = OpenAiCompat::for_test(ep(&s.base, Locality::Local), None, Duration::from_secs(60));
        assert_eq!(chat(&slow, r, None).await.unwrap_err(), AiError::Timeout);
        // Closed halfway: an error, not half an answer.
        let s = FakeServer::start(vec![(CHAT, Reply::sse("openai/chat_stream.sse").mode(Mode::CloseMidStream))]).await;
        assert_eq!(
            chat(&local(&s, None), req("t"), None).await.unwrap_err(),
            AiError::Unreachable("the reply was cut off".into())
        );
    }

    #[tokio::test]
    async fn redirect_not_followed() {
        let redirect = Reply {
            status: 302,
            headers: vec![("Location".into(), "http://example.invalid/".into())],
            body: vec![],
            mode: Mode::Normal,
        };
        let s = FakeServer::start(vec![(CHAT, redirect)]).await;
        let e = chat(&local(&s, None), req("t"), None).await.unwrap_err();
        assert!(matches!(e, AiError::BadRequest(_)), "{e:?}");
        assert_eq!(s.requests().len(), 1);
    }

    #[tokio::test]
    async fn max_completion_tokens_only_for_api_openai_com() {
        let p = OpenAiCompat::new(
            Endpoint { id: "o".into(), base_url: "https://api.openai.com/v1".into(), locality: Locality::Cloud },
            None,
        )
        .unwrap();
        let b = p.body(&req("t"));
        assert_eq!((b["max_completion_tokens"].clone(), b.get("max_tokens")), (json!(256), None));
        let p = OpenAiCompat::new(ep("http://localhost:11434", Locality::Local), None).unwrap();
        let b = p.body(&req("t"));
        assert_eq!((b["max_tokens"].clone(), b.get("max_completion_tokens")), (json!(256), None));
        assert!(b.get("temperature").is_none() && b.get("tool_choice").is_none());
    }

    #[tokio::test]
    async fn list_models_reads_context_hints() {
        let s = FakeServer::start(vec![("GET /v1/models", Reply::json(200, "openai/models.json"))]).await;
        let models = local(&s, None).list_models().await.unwrap();
        let got: Vec<(&str, Option<u32>)> = models.iter().map(|m| (m.name.as_str(), m.context_tokens)).collect();
        assert_eq!(got, [("llama3.1:8b", Some(131072)), ("qwen2.5-vl:7b", Some(32768)), ("mistral", None)]);
    }

    #[tokio::test]
    async fn d3_to_cloud_refused_by_adapter() {
        let s = FakeServer::start(vec![(CHAT, Reply::sse("openai/chat_stream.sse"))]).await;
        let p = OpenAiCompat::for_test(ep(&s.base, Locality::Cloud), None, Duration::from_secs(5));
        let e = p.chat(Cleared::new(req("t"), DataClass::D3, Locality::Cloud), None).await.unwrap_err();
        assert!(matches!(e, AiError::Policy(_)));
        assert!(s.requests().is_empty(), "nothing was sent");
    }

    // ---- privacy review (S295): each finding as a regression test

    fn sse_body(lines: &[&str]) -> Reply {
        Reply::inline(200, "text/event-stream", &lines.iter().map(|l| format!("data: {l}\n\n")).collect::<String>())
    }

    async fn answer(lines: &[&str]) -> Result<ChatResponse, AiError> {
        let s = FakeServer::start(vec![(CHAT, sse_body(lines))]).await;
        chat(&local(&s, Some("sk-or-v1-abcdef123")), req("t"), None).await
    }

    #[tokio::test]
    async fn content_filter_is_refused_and_error_finish_is_cut_off() {
        let filtered = answer(&[
            r#"{"choices":[{"delta":{"content":"Here is the plan for Wee"}}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"content_filter"}]}"#,
            "[DONE]",
        ])
        .await;
        assert!(matches!(filtered, Err(AiError::Refused(_))), "{filtered:?}");
        let dropped = answer(&[
            r#"{"choices":[{"delta":{"content":"Half"}}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"error"}]}"#,
            "[DONE]",
        ])
        .await;
        assert_eq!(dropped, Err(AiError::Unreachable("the reply was cut off".into())));
    }

    #[tokio::test]
    async fn done_without_finish_reason_is_cut_off() {
        let r = answer(&[r#"{"choices":[{"delta":{"content":"The ans"}}]}"#, "[DONE]"]).await;
        assert_eq!(r, Err(AiError::Unreachable("the reply was cut off".into())));
    }

    #[tokio::test]
    async fn in_stream_errors_are_classified_and_redacted() {
        let server = answer(&[r#"{"error":{"code":"server_error","message":"Upstream rejected key sk-or-v1-abcdef123"},"choices":[{"delta":{"content":""},"finish_reason":"error"}]}"#]).await;
        assert_eq!(
            server,
            Err(AiError::Server { status: 500 }),
            "a provider problem lets the router try another model"
        );
        let busy = answer(&[r#"{"error":{"type":"rate_limit_exceeded","message":"slow down"}}"#]).await;
        assert_eq!(busy, Err(AiError::RateLimited { retry_after: None }));
        let bad = answer(&[r#"{"error":{"type":"invalid_request_error","message":"bad header Authorization: Bearer sk-or-v1-abcdef123"}}"#]).await;
        let Err(AiError::BadRequest(m)) = bad else { panic!("{bad:?}") };
        assert!(!m.contains("abcdef123") && m.contains("[redacted]"), "{m}");
        // Older vLLM: an object of type "error" in the stream.
        let vllm = answer(&[
            r#"{"choices":[{"delta":{"content":"The ans"}}]}"#,
            r#"{"object":"error","message":"CUDA out of memory","type":"InternalServerError","code":500}"#,
            "[DONE]",
        ])
        .await;
        assert_eq!(vllm, Err(AiError::Server { status: 500 }));
    }

    #[tokio::test]
    async fn tool_calls_without_index_stay_separate() {
        let r = answer(&[
            r#"{"choices":[{"delta":{"tool_calls":[{"id":"a","type":"function","function":{"name":"add","arguments":"{\"a\":1}"}},{"id":"b","type":"function","function":{"name":"add","arguments":"{\"a\":2}"}}]},"finish_reason":"tool_calls"}]}"#,
        ])
        .await
        .unwrap();
        let calls: Vec<(&str, &str, Option<Value>)> =
            r.tool_calls.iter().map(|c| (c.id.as_str(), c.name.as_str(), c.arguments.clone())).collect();
        assert_eq!(calls, [("a", "add", Some(json!({ "a": 1 }))), ("b", "add", Some(json!({ "a": 2 })))]);
    }

    #[tokio::test]
    async fn keep_alive_events_without_data_are_skipped() {
        let body = "event: ping\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"Hi\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
        let s = FakeServer::start(vec![(CHAT, Reply::inline(200, "text/event-stream", body))]).await;
        assert_eq!(chat(&local(&s, None), req("t"), None).await.unwrap().text, "Hi");
    }

    #[tokio::test]
    async fn missing_model_and_408_let_the_router_move_on() {
        let s = FakeServer::start(vec![(
            CHAT,
            Reply::inline(
                404,
                "application/json",
                r#"{"error":"model \"llama3.1:8b\" not found, try pulling it first"}"#,
            ),
        )])
        .await;
        let e = chat(&local(&s, None), req("t"), None).await.unwrap_err();
        assert!(matches!(e, AiError::ModelUnavailable(_)) && e.try_next(), "{e:?}");
        let s = FakeServer::start(vec![(CHAT, Reply::inline(408, "text/plain", "timeout"))]).await;
        assert_eq!(chat(&local(&s, None), req("t"), None).await.unwrap_err(), AiError::Timeout);
    }

    #[tokio::test]
    async fn a_model_list_that_never_finishes_times_out() {
        let s =
            FakeServer::start(vec![("GET /v1/models", Reply::json(200, "openai/models.json").mode(Mode::Hang))]).await;
        let p = OpenAiCompat::for_test(ep(&s.base, Locality::Local), None, Duration::from_millis(200));
        assert_eq!(p.list_models().await.unwrap_err(), AiError::Timeout);
    }
}
