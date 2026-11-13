//! Hearth's implementation of [`McpSurface`], over the command registry.
//!
//! S304 sets up the shape only. Tools come from the annotated commands in S305, resources and
//! prompts in S306, draft tools in S307 and connection tokens in S308. Until then nothing is
//! offered and every token is refused.

use std::sync::Arc;

use hearth_api::{App, Registry};
use serde_json::Value;

use crate::surface::{
    Caller, McpSurface, PromptInfo, ProtocolError, ResourceInfo, Scope, TemplateInfo, ToolInfo, ToolOutcome, Transport,
};

/// The MCP surface over a household app and its registry. Cheap to clone (two `Arc`s): the HTTP
/// transport builds one per request.
#[derive(Clone)]
pub struct RegistrySurface {
    #[allow(dead_code, reason = "read by the tool, resource and prompt handlers from S305")]
    app: Arc<App>,
    #[allow(dead_code, reason = "read by the tool, resource and prompt handlers from S305")]
    registry: Arc<Registry>,
}

impl RegistrySurface {
    pub fn new(app: Arc<App>, registry: Arc<Registry>) -> Self {
        Self { app, registry }
    }
}

impl McpSurface for RegistrySurface {
    fn tools(&self, _scope: Scope) -> Vec<ToolInfo> {
        Vec::new()
    }

    fn tool(&self, _name: &str) -> Option<ToolInfo> {
        None
    }

    async fn call_tool(&self, _caller: &Caller, name: &str, _args: Value) -> Result<ToolOutcome, ProtocolError> {
        Err(ProtocolError::UnknownTool(name.to_string()))
    }

    fn templates(&self) -> Vec<TemplateInfo> {
        Vec::new()
    }

    async fn list_resources(&self, _caller: &Caller) -> Result<Vec<ResourceInfo>, ProtocolError> {
        Ok(Vec::new())
    }

    async fn read_resource(&self, _caller: &Caller, uri: &str) -> Result<Value, ProtocolError> {
        Err(ProtocolError::ResourceNotFound(uri.to_string()))
    }

    fn prompts(&self) -> Vec<PromptInfo> {
        Vec::new()
    }

    async fn get_prompt(
        &self,
        _caller: &Caller,
        name: &str,
        _args: serde_json::Map<String, Value>,
    ) -> Result<String, ProtocolError> {
        Err(ProtocolError::UnknownPrompt(name.to_string()))
    }

    async fn log_list(&self, _caller: &Caller, _what: &'static str) {}

    async fn authenticate(&self, _token: &str, _transport: Transport) -> Result<Caller, ProtocolError> {
        Err(ProtocolError::Unauthenticated)
    }
}
