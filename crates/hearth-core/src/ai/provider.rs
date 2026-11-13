//! The provider trait, its errors, and the seal on requests.
//!
//! A provider implements one `chat` method, with every option on the request:
//!
//! ```no_run
//! use hearth_core::ai::*;
//!
//! struct Echo;
//!
//! #[async_trait::async_trait]
//! impl Provider for Echo {
//!     fn id(&self) -> &str { "echo" }
//!     fn locality(&self) -> Locality { Locality::Local }
//!     async fn chat(&self, req: Cleared<ChatRequest>, _sink: Option<&DeltaSink>) -> Result<ChatResponse, AiError> {
//!         let text = req.get().messages.iter().flat_map(|m| &m.parts)
//!             .filter_map(|p| match p { Part::Text(t) => Some(t.as_str()), _ => None })
//!             .collect::<Vec<_>>().join(" ");
//!         Ok(ChatResponse { text, tool_calls: vec![], stop: StopReason::End, usage: Usage::default(), model: req.get().model.clone() })
//!     }
//!     async fn list_models(&self) -> Result<Vec<ModelInfo>, AiError> { Ok(vec![]) }
//! }
//! ```
//!
//! Code outside the gateway cannot seal a request, so it cannot reach a provider without passing
//! policy, pseudonymization and the call log:
//!
//! ```compile_fail
//! use hearth_core::ai::*;
//! fn seal(req: ChatRequest) -> Cleared<ChatRequest> {
//!     Cleared::new(req, DataClass::D0, Locality::Local) // private to hearth_core::ai
//! }
//! ```
//!
//! ```compile_fail
//! use hearth_core::ai::*;
//! async fn send(p: &dyn Provider, req: ChatRequest) {
//!     let _ = p.chat(req, None).await; // a plain request is not a Cleared one
//! }
//! ```

use std::time::Duration;

use super::types::{ChatRequest, ChatResponse, DeltaSink, ModelInfo};
use super::{Cap, DataClass, Locality};
use crate::CoreError;

/// Why a model call failed. Messages are in plain words; they never carry headers or keys.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum AiError {
    #[error("the AI provider could not be reached")]
    Unreachable(String),
    #[error("the model did not answer in time")]
    Timeout,
    #[error("the AI provider is busy; try again shortly")]
    RateLimited { retry_after: Option<Duration> },
    #[error("the AI provider did not accept the API key")]
    Auth,
    #[error("the AI provider refused the request: {0}")]
    BadRequest(String),
    #[error("the AI provider had a problem ({status})")]
    Server { status: u16 },
    #[error("the model declined: {0}")]
    Refused(String),
    #[error("the provider's reply could not be read: {0}")]
    Malformed(String),
    #[error("this model cannot handle {0:?}")]
    Unsupported(Cap),
    #[error("blocked by Hearth's AI policy: {0}")]
    Policy(&'static str),
    #[error("cancelled")]
    Cancelled,
    /// The provider does not have this model (removed, or never pulled); another model may.
    #[error("the model is not available on this provider: {0}")]
    ModelUnavailable(String),
}

impl AiError {
    /// Whether the gateway may try the next model: only when the provider was down, slow or busy.
    /// A refusal, a bad request or a policy block is the same on every model.
    pub fn try_next(&self) -> bool {
        matches!(
            self,
            AiError::Unreachable(_)
                | AiError::Timeout
                | AiError::RateLimited { .. }
                | AiError::Server { .. }
                | AiError::ModelUnavailable(_)
        )
    }

    /// The `ai_call_log.outcome` for this error.
    pub fn outcome(&self) -> &'static str {
        match self {
            AiError::Unreachable(_) => "unreachable",
            AiError::Timeout => "timeout",
            AiError::RateLimited { .. } => "rate_limited",
            AiError::Auth => "auth",
            AiError::BadRequest(_) => "bad_request",
            AiError::Server { .. } => "server",
            AiError::Refused(_) => "refused",
            AiError::Malformed(_) => "malformed",
            AiError::Unsupported(_) => "unsupported",
            AiError::Policy(_) => "policy",
            AiError::Cancelled => "cancelled",
            AiError::ModelUnavailable(_) => "model_unavailable",
        }
    }
}

impl From<AiError> for CoreError {
    fn from(e: AiError) -> Self {
        match e {
            AiError::Policy(why) => CoreError::Forbidden(format!("Blocked by Hearth's AI policy: {why}")),
            AiError::Malformed(m) => CoreError::Internal(format!("AI reply could not be read: {m}")),
            other => {
                let mut s = other.to_string();
                if let Some(first) = s.get_mut(0..1) {
                    first.make_ascii_uppercase();
                }
                CoreError::Unavailable(s)
            }
        }
    }
}

/// An HTTP error status as the adapters map it (401/403 key, 429 busy, 5xx provider, other 4xx request).
pub(in crate::ai) fn from_status(status: u16, body: &str, retry_after: Option<Duration>) -> AiError {
    match status {
        401 | 403 => AiError::Auth,
        404 => AiError::ModelUnavailable(body.chars().take(300).collect()),
        408 => AiError::Timeout,
        429 => AiError::RateLimited { retry_after },
        500..=599 => AiError::Server { status },
        _ => AiError::BadRequest(body.chars().take(300).collect()),
    }
}

/// An error a provider reports inside a stream or body, by its type or code. Unknown kinds are a
/// provider problem (another model may be tried), not a bad request.
pub(in crate::ai) fn from_error_kind(kind: &str, code: Option<u64>, message: &str) -> AiError {
    let msg: String = message.chars().take(300).collect();
    let k = kind.to_ascii_lowercase();
    if let Some(c) = code.filter(|c| (400..600).contains(c)) {
        return from_status(c as u16, &msg, None);
    }
    if k.contains("rate_limit") || k.contains("rate limit") || k.contains("quota") {
        AiError::RateLimited { retry_after: None }
    } else if k.contains("auth") || k.contains("permission") || k.contains("api_key") {
        AiError::Auth
    } else if k.contains("overloaded") {
        AiError::Server { status: 529 }
    } else if k.contains("invalid_request") || k.contains("bad_request") || k.contains("context_length") {
        AiError::BadRequest(msg)
    } else if k.contains("not_found") {
        AiError::ModelUnavailable(msg)
    } else {
        AiError::Server { status: 500 }
    }
}

/// A request that passed the gateway: policy, pseudonymization, the leak scan and the call log.
/// Only `crate::ai` can build one (the gateway, and the probe's constant D0 requests).
#[derive(Debug)]
pub struct Cleared<T> {
    inner: T,
    class: DataClass,
    locality: Locality,
}

impl<T> Cleared<T> {
    #[allow(dead_code)] // the gateway (S295) and the probe (S292) seal requests
    pub(in crate::ai) fn new(inner: T, class: DataClass, locality: Locality) -> Self {
        Cleared { inner, class, locality }
    }

    pub fn get(&self) -> &T {
        &self.inner
    }

    pub fn class(&self) -> DataClass {
        self.class
    }

    pub fn locality(&self) -> Locality {
        self.locality
    }
}

/// A model provider: the mock, or an adapter for an OpenAI-compatible or Anthropic API.
///
/// `chat` covers chat, structured output (`req.output`), tool calls (`req.tools`) and images
/// (`Part::Image`). With a `sink`, the call streams and text pieces are sent as they arrive; the
/// whole response is still returned at the end, so validation, the cache and the log see one answer.
#[async_trait::async_trait]
pub trait Provider: Send + Sync {
    /// The `ai_provider.id` (`mock:<name>` in tests).
    fn id(&self) -> &str;
    fn locality(&self) -> Locality;
    async fn chat(&self, req: Cleared<ChatRequest>, sink: Option<&DeltaSink>) -> Result<ChatResponse, AiError>;
    async fn list_models(&self) -> Result<Vec<ModelInfo>, AiError>;
}

/// Defence in depth for adapters: a sealed request must match the provider's locality, and D3 never
/// goes to a cloud provider, whatever the gateway decided.
pub(in crate::ai) fn guard(p: &dyn Provider, req: &Cleared<ChatRequest>) -> Result<(), AiError> {
    if req.locality() != p.locality() || (p.locality() == Locality::Cloud && req.class() == DataClass::D3) {
        return Err(AiError::Policy("D3 never leaves this computer"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::types::*;

    fn _object_safe(_: &dyn Provider) {}

    #[test]
    fn error_outcomes_and_fallback_table() {
        let all = [
            (AiError::Unreachable("x".into()), "unreachable", true),
            (AiError::Timeout, "timeout", true),
            (AiError::RateLimited { retry_after: None }, "rate_limited", true),
            (AiError::Auth, "auth", false),
            (AiError::BadRequest("x".into()), "bad_request", false),
            (AiError::Server { status: 503 }, "server", true),
            (AiError::Refused("no".into()), "refused", false),
            (AiError::Malformed("x".into()), "malformed", false),
            (AiError::Unsupported(Cap::Images), "unsupported", false),
            (AiError::Policy("x"), "policy", false),
            (AiError::Cancelled, "cancelled", false),
            (AiError::ModelUnavailable("x".into()), "model_unavailable", true),
        ];
        for (e, outcome, next) in all {
            assert_eq!((e.outcome(), e.try_next()), (outcome, next), "{e:?}");
        }
    }

    #[test]
    fn error_to_core_mapping() {
        assert!(matches!(CoreError::from(AiError::Policy("x")), CoreError::Forbidden(_)));
        assert!(matches!(CoreError::from(AiError::Malformed("x".into())), CoreError::Internal(_)));
        let CoreError::Unavailable(m) = CoreError::from(AiError::Timeout) else { panic!() };
        assert_eq!(m, "The model did not answer in time");
        let CoreError::Unavailable(m) = CoreError::from(AiError::Auth) else { panic!() };
        assert_eq!(m, "The AI provider did not accept the API key");
    }

    #[test]
    fn caps_covers() {
        let c = Caps { tools: true, json_schema: false, images: true, ..Default::default() };
        assert!(c.covers(&[Cap::Tools, Cap::Images]));
        assert!(!c.covers(&[Cap::JsonSchema]));
        assert_eq!(c.missing(&[Cap::Tools, Cap::JsonSchema]), [Cap::JsonSchema]);
        let parsed: Caps = serde_json::from_str("{}").unwrap();
        assert_eq!(parsed, Caps::default(), "an unprobed model's caps_json '{{}}' reads as nothing");
    }

    struct Fixed(Locality);

    #[async_trait::async_trait]
    impl Provider for Fixed {
        fn id(&self) -> &str {
            "fixed"
        }
        fn locality(&self) -> Locality {
            self.0
        }
        async fn chat(&self, req: Cleared<ChatRequest>, _: Option<&DeltaSink>) -> Result<ChatResponse, AiError> {
            guard(self, &req)?;
            Ok(ChatResponse {
                text: "ok".into(),
                tool_calls: vec![],
                stop: StopReason::End,
                usage: Usage::default(),
                model: req.get().model.clone(),
            })
        }
        async fn list_models(&self) -> Result<Vec<ModelInfo>, AiError> {
            Ok(vec![])
        }
    }

    fn req() -> ChatRequest {
        ChatRequest {
            meta: RequestMeta { prompt_key: "k".into(), feature_key: "f".into() },
            model: "m".into(),
            system: None,
            messages: vec![Message::user("hi")],
            tools: vec![],
            output: OutputFormat::Text,
            max_tokens: 16,
            timeout: Duration::from_secs(1),
        }
    }

    #[tokio::test]
    async fn the_guard_keeps_d3_local_and_localities_matched() {
        let cloud = Fixed(Locality::Cloud);
        let local = Fixed(Locality::Local);
        assert!(cloud.chat(Cleared::new(req(), DataClass::D2, Locality::Cloud), None).await.is_ok());
        assert_eq!(
            cloud.chat(Cleared::new(req(), DataClass::D3, Locality::Cloud), None).await,
            Err(AiError::Policy("D3 never leaves this computer"))
        );
        assert!(
            cloud.chat(Cleared::new(req(), DataClass::D0, Locality::Local), None).await.is_err(),
            "sealed for local, sent to cloud"
        );
        assert!(local.chat(Cleared::new(req(), DataClass::D3, Locality::Local), None).await.is_ok());
    }
}
