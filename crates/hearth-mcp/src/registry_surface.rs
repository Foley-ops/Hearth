//! Hearth's implementation of [`McpSurface`], over the command registry.
//!
//! Tools are generated from the annotated commands (S305, ADR-104). Resources and prompts arrive
//! in S306, draft tools in S307 and connection tokens in S308; until then every token is refused.

use std::sync::Arc;

use hearth_api::{App, Ctx, McpKind, Registry};
use hearth_core::CoreError;
use hearth_core::ai::DataClass;
use hearth_core::ai::policy::Denial;
use hearth_core::ai::validate::{self, Validator};
use hearth_core::mcp::log::log_call;
use serde_json::Value;

use crate::surface::{
    Caller, McpSurface, PromptInfo, ProtocolError, ResourceInfo, Scope, TemplateInfo, ToolInfo, ToolOutcome, Transport,
};

/// The feature key for a tool name Hearth does not know. Fixed: the name the client sent is never
/// written to the log (Critique A1).
const UNKNOWN_TOOL: &str = "unknown_tool";

/// One generated tool: what `tools/list` shows, the command behind it, its data class (§3.4) and
/// its compiled input schema.
struct Tool {
    info: ToolInfo,
    command: &'static str,
    class: Option<DataClass>,
    validator: Validator,
}

/// The MCP surface over a household app and its registry. Cheap to clone (three `Arc`s): the HTTP
/// transport builds one per request. The tool list is built once, in [`RegistrySurface::new`].
#[derive(Clone)]
pub struct RegistrySurface {
    app: Arc<App>,
    registry: Arc<Registry>,
    tools: Arc<Vec<Tool>>,
}

impl RegistrySurface {
    /// Generate the tools from `registry`'s annotated commands, in its deterministic order.
    ///
    /// # Panics
    /// If an annotated command's schema is not valid JSON Schema, which the S303 snapshot test
    /// rules out for every shipped command.
    pub fn new(app: Arc<App>, registry: Arc<Registry>) -> Self {
        let tools = registry
            .exposed()
            .into_iter()
            .filter(|(_, m)| m.kind == McpKind::Tool)
            .map(|(command, m)| {
                let schema: serde_json::Map<String, Value> = serde_json::from_str(m.input_schema)
                    .unwrap_or_else(|e| panic!("{command}: input schema is not a JSON object: {e}"));
                let validator = validate::compile(&Value::Object(schema.clone()))
                    .unwrap_or_else(|e| panic!("{command}: input schema does not compile: {e}"));
                Tool {
                    info: ToolInfo {
                        name: m.name,
                        title: m.title,
                        description: m.description,
                        input_schema: Arc::new(schema),
                        read_only: m.read_only,
                        scope: m.scope,
                    },
                    command,
                    class: m.data_class,
                    validator,
                }
            })
            .collect();
        Self { app, registry, tools: Arc::new(tools) }
    }

    fn find(&self, name: &str) -> Option<&Tool> {
        self.tools.iter().find(|t| t.info.name == name)
    }

    /// Write the AI log row; a call whose row can't be written fails rather than go unlogged.
    async fn log(&self, caller: &Caller, what: &str, class: DataClass, outcome: &str) -> Result<(), ProtocolError> {
        log_call(&self.app.pool, caller, what, class, outcome)
            .await
            .map_err(|e| ProtocolError::Internal(format!("AI log write failed: {e}")))
    }
}

/// A handler's error in words the app's model can act on. Never internal detail.
fn tool_message(e: &CoreError) -> String {
    match e {
        CoreError::Invalid { field, message } => format!("{field}: {message}"),
        CoreError::NotFound(what) => format!("Not found: {what}"),
        CoreError::Forbidden(m) | CoreError::Conflict(m) | CoreError::Unavailable(m) => m.clone(),
        CoreError::Internal(_) => "Hearth hit a problem".into(),
    }
}

impl McpSurface for RegistrySurface {
    fn tools(&self, scope: Scope) -> Vec<ToolInfo> {
        self.tools.iter().filter(|t| t.info.scope <= scope).map(|t| t.info.clone()).collect()
    }

    fn tool(&self, name: &str) -> Option<ToolInfo> {
        self.find(name).map(|t| t.info.clone())
    }

    /// Look up, check scope, refuse student work on a hosted Hearth, validate the input, run the
    /// command as the connection's guardian, then log and map the outcome (ADR-104).
    async fn call_tool(&self, caller: &Caller, name: &str, args: Value) -> Result<ToolOutcome, ProtocolError> {
        let Some(tool) = self.find(name) else {
            self.log(caller, UNKNOWN_TOOL, DataClass::D0, "invalid_input").await?;
            return Err(ProtocolError::UnknownTool(name.to_string()));
        };
        let (info, class) = (&tool.info, tool.class.unwrap_or(DataClass::D0));

        if info.scope > caller.scope {
            self.log(caller, info.name, class, "denied_scope").await?;
            return Ok(ToolOutcome::Error(format!(
                "This app's access doesn't include {}. A guardian can change it in Settings → AI → Connected apps.",
                info.name
            )));
        }

        // ADR-091 rule 5: on a hosted Hearth, student work does not leave for an AI service until
        // the parental-consent flow exists. Draft tools send nothing back but an id (Critique C13).
        if self.app.config.server.hosted && tool.class == Some(DataClass::D2) && info.read_only {
            let d = Denial::HostedConsentRequired;
            self.log(caller, info.name, class, d.outcome()).await?;
            return Ok(ToolOutcome::Error(d.message(info.title)));
        }

        // rmcp does not check arguments against the schema; Hearth does, before any handler runs.
        if let Err(errors) = validate::check(&tool.validator, &args) {
            self.log(caller, info.name, class, "invalid_input").await?;
            return Ok(ToolOutcome::Error(format!("Input doesn't match the schema: {}", errors.join("; "))));
        }

        let mut ctx = Ctx::new(self.app.clone(), Some(caller.actor.clone()), None);
        ctx.mcp = Some(caller.clone());
        let result = self.registry.call(ctx, tool.command, args).await;
        let outcome = match &result {
            Ok(_) => "ok",
            Err(CoreError::Invalid { .. } | CoreError::NotFound(_) | CoreError::Conflict(_)) => "tool_error",
            Err(CoreError::Forbidden(_)) => "denied_forbidden",
            Err(CoreError::Unavailable(_) | CoreError::Internal(_)) => "error",
        };
        self.log(caller, info.name, class, outcome).await?;
        match result {
            // Every output is an object (`structuredContent` must be one); wrap anything else.
            Ok(v @ Value::Object(_)) => Ok(ToolOutcome::Ok(v)),
            Ok(v) => Ok(ToolOutcome::Ok(serde_json::json!({ "result": v }))),
            Err(CoreError::Internal(detail)) => Err(ProtocolError::Internal(detail)),
            Err(e) => Ok(ToolOutcome::Error(tool_message(&e))),
        }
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

    async fn log_list(&self, caller: &Caller, what: &'static str) -> Result<(), ProtocolError> {
        self.log(caller, what, DataClass::D0, "ok").await
    }

    async fn authenticate(&self, _token: &str, _transport: Transport) -> Result<Caller, ProtocolError> {
        Err(ProtocolError::Unauthenticated)
    }
}
