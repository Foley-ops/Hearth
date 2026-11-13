//! Requests and responses shared by every provider.
//!
//! One request shape covers chat, structured output, tool calls and images:
//!
//! ```
//! use std::time::Duration;
//! use hearth_core::ai::*;
//! use serde_json::json;
//!
//! let req = ChatRequest {
//!     meta: RequestMeta { prompt_key: "test_json@1".into(), feature_key: "test_json".into() },
//!     model: "llama3.1:8b".into(),
//!     system: Some("Answer in JSON.".into()),
//!     messages: vec![Message {
//!         role: Role::User,
//!         parts: vec![
//!             Part::Text("What colour is this?".into()),
//!             Part::Image { media_type: "image/png".into(), data: vec![0x89, b'P', b'N', b'G'] },
//!         ],
//!     }],
//!     tools: vec![ToolSpec {
//!         name: "add".into(),
//!         description: "Add two numbers".into(),
//!         parameters: json!({ "type": "object", "properties": { "a": { "type": "integer" } } }),
//!     }],
//!     output: OutputFormat::JsonSchema { name: "colour".into(), schema: json!({ "type": "object" }) },
//!     max_tokens: 1024,
//!     timeout: Duration::from_secs(60),
//! };
//! let back: ChatRequest = serde_json::from_str(&serde_json::to_string(&req).unwrap()).unwrap();
//! assert_eq!(back, req);
//! ```

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::Cap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
}

/// One piece of a message. Images are raw bytes; base64 is the adapter's job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Text(String),
    Image { media_type: String, data: Vec<u8> },
    ToolUse { id: String, name: String, input: Value },
    ToolResult { id: String, content: String, is_error: bool },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub parts: Vec<Part>,
}

impl Message {
    pub fn user(text: impl Into<String>) -> Self {
        Message { role: Role::User, parts: vec![Part::Text(text.into())] }
    }
}

/// A tool the model may call. `parameters` is a JSON Schema.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

/// A tool call from the model. The raw arguments are kept, because small models often send JSON
/// that does not parse.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments_raw: String,
    pub arguments: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputFormat {
    Text,
    /// Sent natively only to models whose probe passed `json_schema`; otherwise the gateway puts the
    /// schema in the system prompt and validates the text.
    JsonSchema {
        name: String,
        schema: Value,
    },
}

/// About the request, never sent on the wire. The mock provider answers by `prompt_key`
/// (`"draft_feedback@1"`, `"probe.tools"`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RequestMeta {
    pub prompt_key: String,
    pub feature_key: String,
}

/// Everything a provider needs for one call. There are no sampling parameters: one request shape
/// works with every provider. Tool choice is always the model's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatRequest {
    pub meta: RequestMeta,
    pub model: String,
    pub system: Option<String>,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolSpec>,
    pub output: OutputFormat,
    pub max_tokens: u32,
    /// The whole call, streaming included.
    pub timeout: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    End,
    MaxTokens,
    ToolUse,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub input_tokens: Option<u32>,
    pub output_tokens: Option<u32>,
}

/// A whole answer. Streaming providers return it at the end too.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatResponse {
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
    pub stop: StopReason,
    pub usage: Usage,
    pub model: String,
}

/// A piece of a streamed answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delta {
    Text(String),
}

pub type DeltaSink = tokio::sync::mpsc::UnboundedSender<Delta>;

/// What a model can do, as the probe found (`ai_model.caps_json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Caps {
    pub tools: bool,
    pub json_schema: bool,
    pub images: bool,
    pub context_tokens: Option<u32>,
    /// `metadata` (from the provider's model list) or `assumed`.
    pub context_source: String,
    pub probe_version: u32,
}

impl Caps {
    pub fn has(&self, c: Cap) -> bool {
        match c {
            Cap::Tools => self.tools,
            Cap::JsonSchema => self.json_schema,
            Cap::Images => self.images,
        }
    }

    /// The capabilities in `needs` this model lacks.
    pub fn missing(&self, needs: &[Cap]) -> Vec<Cap> {
        needs.iter().copied().filter(|c| !self.has(*c)).collect()
    }

    pub fn covers(&self, needs: &[Cap]) -> bool {
        self.missing(needs).is_empty()
    }
}

/// A model a provider offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInfo {
    pub name: String,
    pub context_tokens: Option<u32>,
}
