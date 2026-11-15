//! The internal MCP surface: what Hearth offers a connected AI app, in Hearth's own types.
//!
//! No MCP SDK type appears here (ADR-103). `rmcp_adapter` maps this trait onto the SDK, so the SDK
//! can be swapped without touching the Hearth side.

use std::borrow::Cow;
use std::future::Future;
use std::sync::Arc;

pub use hearth_core::mcp::{Caller, Scope, Transport};
use serde_json::Value;

/// A tool as listed in `tools/list`.
#[derive(Debug, Clone)]
pub struct ToolInfo {
    /// Owned for a plugin's tools (`plugin_<id>_<action>`), which come from the household's
    /// installs; Hearth's own tools borrow their static names.
    pub name: Cow<'static, str>,
    pub title: Cow<'static, str>,
    /// Plain words, ending with what data the tool shares.
    pub description: Cow<'static, str>,
    /// The input JSON Schema (an object).
    pub input_schema: Arc<serde_json::Map<String, Value>>,
    pub read_only: bool,
    /// The lowest connection scope that may use it.
    pub scope: Scope,
}

/// A resource template as listed in `resources/templates/list`.
#[derive(Debug, Clone)]
pub struct TemplateInfo {
    pub uri_template: &'static str,
    /// A short programmatic name (the MCP `name` field).
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
}

/// A concrete resource as listed in `resources/list`.
#[derive(Debug, Clone)]
pub struct ResourceInfo {
    pub uri: String,
    pub name: String,
    pub description: String,
}

/// One argument of a prompt.
#[derive(Debug, Clone)]
pub struct PromptArg {
    pub name: &'static str,
    pub description: &'static str,
    pub required: bool,
}

/// A prompt as listed in `prompts/list`.
#[derive(Debug, Clone)]
pub struct PromptInfo {
    pub name: &'static str,
    pub description: &'static str,
    pub args: &'static [PromptArg],
}

/// What a tool call produced: a value (an object) or a tool error the app's model should read.
#[derive(Debug, Clone, PartialEq)]
pub enum ToolOutcome {
    Ok(Value),
    Error(String),
}

/// Protocol-level failures (JSON-RPC errors). They never carry household data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    UnknownTool(String),
    ResourceNotFound(String),
    UnknownPrompt(String),
    /// A request's parameters are wrong (a prompt argument missing or too long, say). The message
    /// names only what the client sent.
    InvalidParams(String),
    /// Hearth will not answer this request (a policy refusal); the message says why in plain words.
    Refused(String),
    /// The connection token is unknown, revoked or expired.
    Unauthenticated,
    Internal(String),
}

/// Everything a connected app can reach. Every method that touches the household takes the
/// authenticated [`Caller`]; the listing methods that take none return static data only.
pub trait McpSurface: Clone + Send + Sync + 'static {
    /// Hearth's own tools a connection with `scope` may use, in a deterministic order. Static.
    fn tools(&self, scope: Scope) -> Vec<ToolInfo>;

    /// What `tools/list` shows `caller`: Hearth's own tools up to `scope`, then, when `scope`
    /// reaches draft, the plugin actions the guardian allowed in AI apps (ADR-172), read on every
    /// request so turning a plugin's switch off removes its tools at once.
    fn list_tools(
        &self,
        caller: &Caller,
        scope: Scope,
    ) -> impl Future<Output = Result<Vec<ToolInfo>, ProtocolError>> + Send;

    /// One of Hearth's own tools by name, for the SDK's per-request header checks. Static: no
    /// database, so plugin tools are not found here (they declare no MCP headers).
    fn tool(&self, name: &str) -> Option<ToolInfo>;

    fn call_tool(
        &self,
        caller: &Caller,
        name: &str,
        args: Value,
    ) -> impl Future<Output = Result<ToolOutcome, ProtocolError>> + Send;

    /// Resource templates, in a deterministic order. Static.
    fn templates(&self) -> Vec<TemplateInfo>;

    fn list_resources(&self, caller: &Caller) -> impl Future<Output = Result<Vec<ResourceInfo>, ProtocolError>> + Send;

    /// A resource's contents as JSON.
    fn read_resource(&self, caller: &Caller, uri: &str) -> impl Future<Output = Result<Value, ProtocolError>> + Send;

    /// Prompts, in a deterministic order. Static.
    fn prompts(&self) -> Vec<PromptInfo>;

    /// A prompt's text, with the arguments filled in.
    fn get_prompt(
        &self,
        caller: &Caller,
        name: &str,
        args: serde_json::Map<String, Value>,
    ) -> impl Future<Output = Result<String, ProtocolError>> + Send;

    /// Write an AI log row for a listing request that has no household handler of its own
    /// (`tools/list`, `resources/templates/list`, `prompts/list`). Every MCP call is logged (D17):
    /// when the row can't be written the request fails rather than go unlogged.
    fn log_list(&self, caller: &Caller, what: &'static str) -> impl Future<Output = Result<(), ProtocolError>> + Send;

    /// Authenticate a connection token for `transport` (stdio re-checks it on every request).
    fn authenticate(
        &self,
        token: &str,
        transport: Transport,
    ) -> impl Future<Output = Result<Caller, ProtocolError>> + Send;
}
