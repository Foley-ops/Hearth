//! Hearth's implementation of [`McpSurface`], over the command registry.
//!
//! Tools are generated from the annotated commands (S305, ADR-104), and so are resources: a
//! resource URI maps to its command and payload (S306, ADR-105). Prompts are static. Draft tools
//! only write pending drafts (S307, ADR-106). Connection tokens are checked on every request
//! (S308, ADR-107). A plugin's actions are draft-only tools too, once the guardian allows the
//! plugin in AI apps; they are read from the household on every request (ADR-172).

use std::borrow::Cow;
use std::sync::Arc;

use hearth_api::{App, Ctx, McpKind, Registry};
use hearth_core::ai::DataClass;
use hearth_core::ai::policy::Denial;
use hearth_core::ai::validate::{self, Validator};
use hearth_core::mcp::connections;
use hearth_core::mcp::{log_call, log_denial};
use hearth_core::plugins::mcp as plugin_tools;
use hearth_core::{CoreError, CoreResult};
use serde_json::{Value, json};

use crate::prompts;
use crate::surface::{
    Caller, McpSurface, PromptInfo, ProtocolError, ResourceInfo, Scope, TemplateInfo, ToolInfo, ToolOutcome, Transport,
};
use crate::uri::{self, ResourceRef};

/// The feature key for a tool name Hearth does not know. Fixed: the name the client sent is never
/// written to the log (Critique A1).
const UNKNOWN_TOOL: &str = "unknown_tool";
/// The feature key for a URI that is not one of Hearth's resources (Critique A1).
const INVALID_RESOURCE: &str = "resource:invalid";
/// The feature key for a prompt name Hearth does not know (Critique A1).
const UNKNOWN_PROMPT: &str = "prompt:unknown";
/// The feature key for a plugin tool refused for want of scope before the household is read (the
/// HTTP step-up, ADR-163): the name the client sent is not logged (Critique A1).
const PLUGIN_TOOL: &str = "plugin_tool";
/// What the step-up refusal calls a plugin tool, for the app and the person using it.
const PLUGIN_TOOLS_SHOWN: &str = "plugin actions";
/// The scope every plugin tool needs (Plugin API §9).
const PLUGIN_SCOPE: Scope = Scope::Draft;

/// A request that needs more scope than the caller has (the HTTP step-up, ADR-163).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ScopeNeeded {
    /// What the AI log calls the request.
    pub log_key: String,
    /// What the refusal tells the app it lacks.
    pub shown: String,
    pub class: DataClass,
    pub scope: Scope,
}

impl ScopeNeeded {
    fn same(name: String, class: DataClass, scope: Scope) -> Self {
        ScopeNeeded { shown: name.clone(), log_key: name, class, scope }
    }
}

/// One generated tool: what `tools/list` shows, the command behind it, its data class (§3.4) and
/// its compiled input schema.
struct Tool {
    info: ToolInfo,
    command: &'static str,
    class: Option<DataClass>,
    validator: Validator,
}

/// One resource template: what `resources/templates/list` shows, the command behind it, its data
/// class (§3.4) and its compiled payload schema.
struct Template {
    info: TemplateInfo,
    command: &'static str,
    class: DataClass,
    scope: Scope,
    read_only: bool,
    validator: Validator,
}

/// The MCP surface over a household app and its registry. Cheap to clone (four `Arc`s): the HTTP
/// transport builds one per request. The tool and template lists are built once, in
/// [`RegistrySurface::new`].
#[derive(Clone)]
pub struct RegistrySurface {
    app: Arc<App>,
    registry: Arc<Registry>,
    tools: Arc<Vec<Tool>>,
    templates: Arc<Vec<Template>>,
}

/// An annotated command's schema, as a JSON object and compiled.
fn schema_of(command: &str, text: &str) -> (serde_json::Map<String, Value>, Validator) {
    let schema: serde_json::Map<String, Value> =
        serde_json::from_str(text).unwrap_or_else(|e| panic!("{command}: input schema is not a JSON object: {e}"));
    let validator = validate::compile(&Value::Object(schema.clone()))
        .unwrap_or_else(|e| panic!("{command}: input schema does not compile: {e}"));
    (schema, validator)
}

impl RegistrySurface {
    /// Generate the tools and resource templates from `registry`'s annotated commands, in its
    /// deterministic order.
    ///
    /// # Panics
    /// If an annotated command's schema is not valid JSON Schema, or a resource's template is not
    /// one `uri.rs` parses. The S303 snapshot test and the S306 tests rule out both for every
    /// shipped command.
    pub fn new(app: Arc<App>, registry: Arc<Registry>) -> Self {
        let exposed = registry.exposed();
        let tools = exposed
            .iter()
            .filter(|(_, m)| m.kind == McpKind::Tool)
            .map(|(command, m)| {
                let (schema, validator) = schema_of(command, m.input_schema);
                Tool {
                    info: ToolInfo {
                        name: Cow::Borrowed(m.name),
                        title: Cow::Borrowed(m.title),
                        description: Cow::Borrowed(m.description),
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
        let templates = exposed
            .iter()
            .filter(|(_, m)| m.kind == McpKind::Resource)
            .map(|(command, m)| {
                let (_, validator) = schema_of(command, m.input_schema);
                let name = uri::TEMPLATES
                    .iter()
                    .find(|(t, _)| *t == m.name)
                    .map(|(_, n)| *n)
                    .unwrap_or_else(|| panic!("{command}: {} is not a template uri.rs parses", m.name));
                Template {
                    info: TemplateInfo { uri_template: m.name, name, title: m.title, description: m.description },
                    command,
                    class: m.data_class.unwrap_or(DataClass::D0),
                    scope: m.scope,
                    read_only: m.read_only,
                    validator,
                }
            })
            .collect();
        Self { app, registry, tools: Arc::new(tools), templates: Arc::new(templates) }
    }

    fn find(&self, name: &str) -> Option<&Tool> {
        self.tools.iter().find(|t| t.info.name == name)
    }

    fn template(&self, uri_template: &str) -> Option<&Template> {
        self.templates.iter().find(|t| t.info.uri_template == uri_template)
    }

    /// A listed resource: its URI, a name a person can read, and its template's description.
    fn resource(&self, r: &ResourceRef, name: String) -> ResourceInfo {
        let description = self.template(r.template()).map(|t| t.info.description.to_string()).unwrap_or_default();
        ResourceInfo { uri: r.uri(), name, description }
    }

    /// The scope a JSON-RPC `tools/call` or `resources/read` request needs, when it is more than
    /// `caller` has: what the AI log calls the request, its data class, and the scope. `None` for
    /// any other request, a tool or URI Hearth does not know, or a scope the caller has. Static:
    /// the HTTP guard asks before the request reaches the SDK (step-up, ADR-163).
    pub(crate) fn scope_needed(&self, caller: &Caller, request: &Value) -> Option<ScopeNeeded> {
        let params = request.get("params")?;
        let needed = match request.get("method")?.as_str()? {
            "tools/call" => {
                let name = params.get("name")?.as_str()?;
                match self.find(name) {
                    Some(t) => {
                        ScopeNeeded::same(t.info.name.to_string(), t.class.unwrap_or(DataClass::D0), t.info.scope)
                    }
                    // Static: whether a plugin tool exists is for the handler to say, but every
                    // plugin tool needs draft scope, so a read-only app is asked to step up. The
                    // log has a fixed key; the app is told in words a person reads.
                    None if name.starts_with(plugin_tools::PREFIX) => ScopeNeeded {
                        log_key: PLUGIN_TOOL.to_string(),
                        shown: PLUGIN_TOOLS_SHOWN.to_string(),
                        class: DataClass::D0,
                        scope: PLUGIN_SCOPE,
                    },
                    None => return None,
                }
            }
            "resources/read" => {
                let r = uri::parse(params.get("uri")?.as_str()?)?;
                let t = self.template(r.template())?;
                ScopeNeeded::same(format!("resource:{}", t.info.uri_template), t.class, t.scope)
            }
            _ => return None,
        };
        (needed.scope > caller.scope).then_some(needed)
    }

    /// Log a request refused for want of scope (`denied_scope`), as `call_tool` and
    /// `read_resource` do.
    pub(crate) async fn log_denied_scope(
        &self,
        caller: &Caller,
        what: &str,
        class: DataClass,
    ) -> Result<(), ProtocolError> {
        self.log(caller, what, class, "denied_scope").await
    }

    /// Write the AI log row; a call whose row can't be written fails rather than go unlogged.
    async fn log(&self, caller: &Caller, what: &str, class: DataClass, outcome: &str) -> Result<(), ProtocolError> {
        log_call(&self.app.pool, caller, what, class, outcome)
            .await
            .map_err(|e| ProtocolError::Internal(format!("AI log write failed: {e}")))
    }

    /// Every resource of the caller's household, in a deterministic order: each active student's
    /// summary and term progress (students by name), each of their textbooks' structure (by
    /// student, then title), then the household's compliance when its pack is verified.
    async fn resources_of(&self, caller: &Caller) -> CoreResult<Vec<ResourceInfo>> {
        let (pool, actor) = (&self.app.pool, &caller.actor);
        actor.require_guardian()?;
        let mut students = hearth_core::students::list(pool, &actor.household_id, false).await?;
        students.sort_by(|a, b| (&a.display_name, &a.id).cmp(&(&b.display_name, &b.id)));
        let mut out = Vec::new();
        for s in &students {
            let n = &s.display_name;
            out.push(self.resource(&ResourceRef::StudentSummary(s.id.clone()), format!("{n}: summary")));
            out.push(
                self.resource(&ResourceRef::Progress(s.id.clone(), "term".into()), format!("{n}: progress this term")),
            );
        }
        let mut books: Vec<(String, String, String)> = Vec::new();
        for t in hearth_core::books::textbooks::list(pool, actor, None).await? {
            if let Some(s) = students.iter().find(|s| s.id == t.row.student_id) {
                books.push((s.display_name.clone(), t.book.title, t.row.id));
            }
        }
        books.sort();
        for (student, title, id) in books {
            out.push(self.resource(&ResourceRef::TextbookStructure(id), format!("{title} ({student}): structure")));
        }
        let j = hearth_core::household::get(pool, &actor.household_id).await?.jurisdiction_id;
        let verified = hearth_core::compliance::selectable_jurisdictions(pool).await?;
        if verified.iter().any(|v| v.id == j)
            && let Some(r) = uri::parse(&format!("hearth://compliance/{j}"))
        {
            out.push(self.resource(&r, format!("{j}: compliance")));
        }
        Ok(out)
    }
}

/// A plugin tool as `tools/list` shows it.
fn plugin_info(t: &plugin_tools::Tool) -> ToolInfo {
    let schema = match &t.input_schema {
        Value::Object(m) => m.clone(),
        _ => serde_json::Map::new(),
    };
    ToolInfo {
        name: Cow::Owned(t.name.clone()),
        title: Cow::Owned(format!("{}: {}", t.plugin_name, t.label)),
        description: Cow::Owned(t.description()),
        input_schema: Arc::new(schema),
        read_only: false,
        scope: PLUGIN_SCOPE,
    }
}

/// The AI log outcome of a handler's result (the same for Hearth's own and plugin tools).
fn outcome_of<T>(result: &CoreResult<T>) -> &'static str {
    match result {
        Ok(_) => "ok",
        Err(CoreError::Invalid { .. } | CoreError::NotFound(_) | CoreError::Conflict(_)) => "tool_error",
        Err(CoreError::Forbidden(_)) => "denied_forbidden",
        Err(CoreError::Unavailable(_) | CoreError::Internal(_)) => "error",
    }
}

impl RegistrySurface {
    /// A plugin tool call (ADR-172), in the same order as Hearth's own tools (find, scope, schema,
    /// run, log); the tool is read from the household, and the run can only propose drafts.
    async fn call_plugin_tool(&self, caller: &Caller, name: &str, args: Value) -> Result<ToolOutcome, ProtocolError> {
        let (pool, actor) = (&self.app.pool, &caller.actor);
        let found = plugin_tools::find(pool, &actor.household_id, name)
            .await
            .map_err(|e| ProtocolError::Internal(e.to_string()))?;
        let Some(tool) = found else {
            self.log(caller, UNKNOWN_TOOL, DataClass::D0, "invalid_input").await?;
            return Err(ProtocolError::UnknownTool(name.to_string()));
        };
        if PLUGIN_SCOPE > caller.scope {
            self.log(caller, &tool.name, tool.class, "denied_scope").await?;
            return Ok(ToolOutcome::Error(format!(
                "This app's access doesn't include {}. A guardian can change it in Settings → AI → Connected apps.",
                tool.name
            )));
        }
        let validator = validate::compile(&tool.input_schema).map_err(|e| ProtocolError::Internal(e.to_string()))?;
        if let Err(errors) = validate::check(&validator, &args) {
            self.log(caller, &tool.name, tool.class, "invalid_input").await?;
            return Ok(ToolOutcome::Error(format!("Input doesn't match the schema: {}", errors.join("; "))));
        }
        let blobs = self.app.blobs_for(&actor.household_id);
        let opts = self.app.plugin_run_options();
        let result = plugin_tools::call(pool, &blobs, actor, &caller.connection_id, &tool, args, &opts).await;
        self.log(caller, &tool.name, tool.class, outcome_of(&result)).await?;
        match result {
            Ok(o) if !o.ok && o.draft_ids.is_empty() => {
                Ok(ToolOutcome::Error(format!("{} could not do that. Nothing was drafted.", tool.plugin_name)))
            }
            // Only the drafts' ids: the action's message and file stay in Hearth (ADR-172).
            Ok(o) => Ok(ToolOutcome::Ok(json!({
                "draftIds": o.draft_ids,
                "status": "pending",
                "where": hearth_api::commands::proposals::INBOX,
                "refused": o.refused,
            }))),
            Err(CoreError::Internal(detail)) => Err(ProtocolError::Internal(detail)),
            Err(e) => Ok(ToolOutcome::Error(tool_message(&e))),
        }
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

    async fn list_tools(&self, caller: &Caller, scope: Scope) -> Result<Vec<ToolInfo>, ProtocolError> {
        let mut out = self.tools(scope);
        if scope >= PLUGIN_SCOPE {
            let plugins = plugin_tools::tools(&self.app.pool, &caller.actor.household_id)
                .await
                .map_err(|e| ProtocolError::Internal(e.to_string()))?;
            out.extend(plugins.iter().map(plugin_info));
        }
        Ok(out)
    }

    /// Look up, check scope, refuse student work on a hosted Hearth, validate the input, run the
    /// command as the connection's guardian, then log and map the outcome (ADR-104).
    async fn call_tool(&self, caller: &Caller, name: &str, args: Value) -> Result<ToolOutcome, ProtocolError> {
        let Some(tool) = self.find(name) else {
            if name.starts_with(plugin_tools::PREFIX) {
                return self.call_plugin_tool(caller, name, args).await;
            }
            self.log(caller, UNKNOWN_TOOL, DataClass::D0, "invalid_input").await?;
            return Err(ProtocolError::UnknownTool(name.to_string()));
        };
        let (info, class) = (&tool.info, tool.class.unwrap_or(DataClass::D0));

        if info.scope > caller.scope {
            self.log(caller, &info.name, class, "denied_scope").await?;
            return Ok(ToolOutcome::Error(format!(
                "This app's access doesn't include {}. A guardian can change it in Settings → AI → Connected apps.",
                info.name
            )));
        }

        // ADR-091 rule 5: on a hosted Hearth, student work does not leave for an AI service until
        // the parental-consent flow exists. Draft tools send nothing back but an id (Critique C13).
        if self.app.config.server.hosted && tool.class == Some(DataClass::D2) && info.read_only {
            let d = Denial::HostedConsentRequired;
            self.log(caller, &info.name, class, d.outcome()).await?;
            return Ok(ToolOutcome::Error(d.message(&info.title)));
        }

        // rmcp does not check arguments against the schema; Hearth does, before any handler runs.
        if let Err(errors) = validate::check(&tool.validator, &args) {
            self.log(caller, &info.name, class, "invalid_input").await?;
            return Ok(ToolOutcome::Error(format!("Input doesn't match the schema: {}", errors.join("; "))));
        }

        let mut ctx = Ctx::new(self.app.clone(), Some(caller.actor.clone()), None);
        ctx.mcp = Some(caller.clone());
        let result = self.registry.call(ctx, tool.command, args).await;
        self.log(caller, &info.name, class, outcome_of(&result)).await?;
        match result {
            // Every output is an object (`structuredContent` must be one); wrap anything else.
            Ok(v @ Value::Object(_)) => Ok(ToolOutcome::Ok(v)),
            Ok(v) => Ok(ToolOutcome::Ok(serde_json::json!({ "result": v }))),
            Err(CoreError::Internal(detail)) => Err(ProtocolError::Internal(detail)),
            Err(e) => Ok(ToolOutcome::Error(tool_message(&e))),
        }
    }

    fn templates(&self) -> Vec<TemplateInfo> {
        self.templates.iter().map(|t| t.info.clone()).collect()
    }

    /// The listing names students and books, so it is logged as planning data (D1).
    async fn list_resources(&self, caller: &Caller) -> Result<Vec<ResourceInfo>, ProtocolError> {
        let result = self.resources_of(caller).await;
        let outcome = match &result {
            Ok(_) => "ok",
            Err(CoreError::Forbidden(_)) => "denied_forbidden",
            Err(_) => "error",
        };
        self.log(caller, "resources/list", DataClass::D1, outcome).await?;
        match result {
            Ok(list) => Ok(list),
            Err(CoreError::Forbidden(m)) => Err(ProtocolError::Refused(m)),
            Err(e) => Err(ProtocolError::Internal(e.to_string())),
        }
    }

    /// Parse the URI, then the same path as a tool: scope, the hosted refusal, the payload schema,
    /// the command as the connection's guardian, the log. Whatever the app may not see reads as
    /// not found, so a refusal never confirms that an id exists (ADR-105).
    async fn read_resource(&self, caller: &Caller, uri: &str) -> Result<Value, ProtocolError> {
        let not_found = || ProtocolError::ResourceNotFound(uri.to_string());
        let Some(t) = uri::parse(uri).and_then(|r| self.template(r.template()).map(|t| (r, t))) else {
            self.log(caller, INVALID_RESOURCE, DataClass::D0, "not_found").await?;
            return Err(not_found());
        };
        let (r, t) = t;
        let what = format!("resource:{}", t.info.uri_template);

        if t.scope > caller.scope {
            self.log(caller, &what, t.class, "denied_scope").await?;
            return Err(ProtocolError::Refused(format!(
                "This app's access doesn't include {}. A guardian can change it in Settings → AI → Connected apps.",
                t.info.title
            )));
        }
        if self.app.config.server.hosted && t.class == DataClass::D2 && t.read_only {
            let d = Denial::HostedConsentRequired;
            self.log(caller, &what, t.class, d.outcome()).await?;
            return Err(ProtocolError::Refused(d.message(t.info.title)));
        }
        let payload = r.payload();
        if validate::check(&t.validator, &payload).is_err() {
            self.log(caller, &what, t.class, "invalid_input").await?;
            return Err(not_found());
        }

        let mut ctx = Ctx::new(self.app.clone(), Some(caller.actor.clone()), None);
        ctx.mcp = Some(caller.clone());
        let result = self.registry.call(ctx, t.command, payload).await;
        let outcome = match &result {
            Ok(_) => "ok",
            Err(CoreError::Invalid { .. } | CoreError::NotFound(_)) => "not_found",
            Err(CoreError::Forbidden(_)) => "denied_forbidden",
            Err(CoreError::Conflict(_)) => "tool_error",
            Err(CoreError::Unavailable(_) | CoreError::Internal(_)) => "error",
        };
        self.log(caller, &what, t.class, outcome).await?;
        match result {
            Ok(v) => Ok(v),
            Err(CoreError::Invalid { .. } | CoreError::NotFound(_) | CoreError::Forbidden(_)) => Err(not_found()),
            Err(CoreError::Internal(detail)) => Err(ProtocolError::Internal(detail)),
            Err(e) => Err(ProtocolError::Refused(tool_message(&e))),
        }
    }

    fn prompts(&self) -> Vec<PromptInfo> {
        prompts::PROMPTS.iter().map(|p| p.info.clone()).collect()
    }

    /// Static text: no household data is read, so every prompt is logged as D0.
    async fn get_prompt(
        &self,
        caller: &Caller,
        name: &str,
        args: serde_json::Map<String, Value>,
    ) -> Result<String, ProtocolError> {
        let Some(def) = prompts::find(name) else {
            self.log(caller, UNKNOWN_PROMPT, DataClass::D0, "invalid_input").await?;
            return Err(ProtocolError::UnknownPrompt(name.to_string()));
        };
        let result = prompts::render(def.info.name, &args);
        let outcome = if result.is_ok() { "ok" } else { "invalid_input" };
        self.log(caller, &format!("prompt:{}", def.info.name), DataClass::D0, outcome).await?;
        result
    }

    async fn log_list(&self, caller: &Caller, what: &'static str) -> Result<(), ProtocolError> {
        self.log(caller, what, DataClass::D0, "ok").await
    }

    async fn authenticate(&self, token: &str, transport: Transport) -> Result<Caller, ProtocolError> {
        // A hosted Hearth issues no static tokens: apps sign in (OAuth, S311; Critique A5). A static
        // token is checked as if it had arrived for sign-in, so a known connection is refused as
        // the wrong transport (and logged `denied_transport`, Critique A1) before anything else is
        // read or touched; an OAuth row has no token hash, so that check can never succeed.
        let hosted = self.app.config.server.hosted && transport != Transport::Oauth;
        let checked_as = if hosted { Transport::Oauth } else { transport };
        let result =
            connections::authenticate_at(&self.app.pool, token, checked_as, hearth_core::time::now_utc()).await;
        match result {
            Ok(caller) if !hosted => Ok(caller),
            Ok(_) => Err(ProtocolError::Unauthenticated),
            Err(f) => {
                // A refused known connection is in the AI log; if that write fails the request is
                // still refused.
                if let Err(e) = log_denial(&self.app.pool, &f).await {
                    tracing::warn!("MCP: could not log a refused connection: {e}");
                }
                Err(ProtocolError::Unauthenticated)
            }
        }
    }
}
