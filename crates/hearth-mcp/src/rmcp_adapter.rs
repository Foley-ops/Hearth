//! The MCP SDK (`rmcp`) behind [`McpSurface`]. This is the only file that uses the SDK outside
//! tests (ADR-103): swapping SDKs means rewriting this file, not the Hearth side.

use std::borrow::Cow;
use std::sync::Arc;

use hearth_core::mcp::connections::OAUTH_MAX_SCOPE;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorData, GetPromptRequestParams,
    GetPromptResponse, GetPromptResult, Implementation, JsonObject, ListPromptsResult, ListResourceTemplatesResult,
    ListResourcesResult, ListToolsResult, PaginatedRequestParams, Prompt, PromptArgument, PromptMessage,
    ProtocolVersion, ReadResourceRequestParams, ReadResourceResponse, ReadResourceResult, Resource, ResourceContents,
    ResourceTemplate, Role, ServerCapabilities, ServerConfig, Tool, ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{RoleServer, ServerHandler, ServiceExt};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::sync::CancellationToken;

use crate::surface::{Caller, McpSurface, PromptInfo, ProtocolError, ToolInfo, ToolOutcome, Transport};

/// The protocol versions Hearth answers: 2026-07-28 (stateless, `server/discover`) and
/// 2025-11-25 (`initialize`) clients. A `const` so the slice can be borrowed for `'static`.
const SUPPORTED: &[ProtocolVersion] = &[ProtocolVersion::V_2025_11_25, ProtocolVersion::V_2026_07_28];

/// Whether an `MCP-Protocol-Version` header names a version the SDK knows but Hearth does not
/// speak (2024-11-05, 2025-03-26, 2025-06-18). rmcp's HTTP transport refuses only versions it has
/// never heard of, so the guard refuses these itself (docs/MCP_CONFORMANCE.md). A version unknown to
/// both is left to rmcp, which still answers a per-request `_meta` version with -32022.
pub(crate) fn header_version_unsupported(value: &str) -> bool {
    ProtocolVersion::KNOWN_VERSIONS.iter().any(|v| v.as_str() == value)
        && !SUPPORTED.iter().any(|v| v.as_str() == value)
}

const INSTRUCTIONS: &str = "Hearth homeschool data. Draft tools only propose; the guardian accepts in Hearth.";

/// How a request's [`Caller`] is found.
#[derive(Clone)]
pub(crate) enum Auth {
    /// HTTP: the bearer middleware put a `Caller` in the request extensions.
    FromRequest,
    /// stdio local socket: the token from the handshake, re-checked on every request.
    Token(Arc<str>),
    /// Unit tests: a fixed caller.
    #[cfg(test)]
    Fixed(Caller),
}

/// An rmcp server over a Hearth surface. Cheap to clone: the HTTP transport makes one per request.
#[derive(Clone)]
pub struct RmcpServer<S: McpSurface> {
    surface: S,
    auth: Auth,
}

impl<S: McpSurface> RmcpServer<S> {
    /// For `POST /mcp`: the caller comes from the bearer middleware.
    pub fn http(surface: S) -> Self {
        Self { surface, auth: Auth::FromRequest }
    }

    /// For the desktop's local socket: `token` is re-authenticated on every request, so revoking a
    /// connection or reaching its expiry takes effect at once.
    pub fn local(surface: S, token: impl Into<Arc<str>>) -> Self {
        Self { surface, auth: Auth::Token(token.into()) }
    }

    /// Serve one MCP session over a byte stream (the desktop's local socket, S309) until the peer
    /// closes it or `ct` is cancelled.
    pub(crate) async fn serve_stream<R, W>(self, r: R, w: W, ct: CancellationToken) -> Result<(), String>
    where
        R: AsyncRead + Send + Unpin + 'static,
        W: AsyncWrite + Send + Unpin + 'static,
    {
        // `serve` waits for the client's first message, so cancellation is watched here too.
        let running = tokio::select! {
            r = self.serve_with_ct((r, w), ct.clone()) => r.map_err(|e| e.to_string())?,
            _ = ct.cancelled() => return Ok(()),
        };
        running.waiting().await.map(|_| ()).map_err(|e| e.to_string())
    }

    /// The Streamable HTTP endpoint for `POST /mcp` (S310, ADR-109): stateless (no sessions, no
    /// GET stream), JSON responses, no keep-alive pings. `origins` are the guard's normalized
    /// allowed Origins, set here too as defence in depth (an empty list refuses every Origin);
    /// `hosts` limits the `Host` header when non-empty. The caller is found in the request
    /// extensions, where the bearer guard put it ([`Auth::FromRequest`]); a server is made per
    /// request from a cheap clone of `surface`.
    pub(crate) fn http_service(surface: S, origins: Vec<String>, hosts: Vec<String>) -> axum::routing::MethodRouter {
        let cfg = StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .with_sse_keep_alive(None)
            .with_allowed_origins(origins)
            .enforce_origin_validation();
        let cfg = if hosts.is_empty() { cfg.disable_allowed_hosts() } else { cfg.with_allowed_hosts(hosts) };
        let svc = StreamableHttpService::new(
            move || Ok(Self::http(surface.clone())),
            Arc::new(NeverSessionManager::default()),
            cfg,
        );
        axum::routing::any_service(svc)
    }

    #[cfg(test)]
    pub(crate) fn fixed(surface: S, caller: Caller) -> Self {
        Self { surface, auth: Auth::Fixed(caller) }
    }

    async fn caller(&self, ctx: &RequestContext<RoleServer>) -> Result<Caller, ErrorData> {
        match &self.auth {
            Auth::FromRequest => ctx
                .extensions
                .get::<http::request::Parts>()
                .and_then(|p| p.extensions.get::<Caller>())
                .cloned()
                .ok_or_else(|| to_error(ProtocolError::Unauthenticated)),
            Auth::Token(t) => self.surface.authenticate(t, Transport::Stdio).await.map_err(to_error),
            #[cfg(test)]
            Auth::Fixed(c) => Ok(c.clone()),
        }
    }
}

/// The only text an app sees for an internal fault; the detail stays in Hearth's own log.
const INTERNAL: &str = "Hearth hit a problem";

/// A protocol error as a JSON-RPC error. Messages are fixed or name only what the client sent.
fn to_error(e: ProtocolError) -> ErrorData {
    match e {
        ProtocolError::UnknownTool(n) => ErrorData::invalid_params(format!("Unknown tool: {n}"), None),
        ProtocolError::ResourceNotFound(u) => ErrorData::resource_not_found(format!("Resource not found: {u}"), None),
        ProtocolError::UnknownPrompt(n) => ErrorData::invalid_params(format!("Unknown prompt: {n}"), None),
        ProtocolError::InvalidParams(m) => ErrorData::invalid_params(m, None),
        ProtocolError::Refused(m) => ErrorData::invalid_request(m, None),
        ProtocolError::Unauthenticated => ErrorData::invalid_request("This connection was revoked or expired", None),
        ProtocolError::Internal(m) => {
            tracing::warn!(error = %m, "MCP request failed");
            ErrorData::internal_error(INTERNAL, None)
        }
    }
}

/// A Hearth tool as an MCP tool. Hearth tools never delete anything and never reach outside Hearth.
pub fn to_tool(t: &ToolInfo) -> Tool {
    Tool::new(t.name.clone(), t.description.clone(), t.input_schema.clone())
        .with_title(t.title.clone())
        .with_annotations(
            ToolAnnotations::new().read_only(t.read_only).destructive(false).idempotent(t.read_only).open_world(false),
        )
}

fn to_prompt(p: &PromptInfo) -> Prompt {
    let args = p
        .args
        .iter()
        .map(|a| PromptArgument::new(a.name).with_description(a.description).with_required(a.required))
        .collect();
    Prompt::new(p.name, Some(p.description), Some(args))
}

impl<S: McpSurface> ServerHandler for RmcpServer<S> {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_prompts().enable_resources().enable_tools().build())
            .with_server_info(Implementation::new("hearth", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }

    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        Cow::Borrowed(SUPPORTED)
    }

    /// Static (no database): the SDK calls it on every HTTP request to check headers.
    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.surface.tool(name).as_ref().map(to_tool)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let caller = self.caller(&ctx).await?;
        self.surface.log_list(&caller, "tools/list").await.map_err(to_error)?;
        // A signed-in app is shown every tool sign-in can grant, so calling one above its scope
        // gets the 403 step-up challenge (ADR-163); admin tools stay hidden, since asking again can
        // never get them. A connection token's scope can't change, so it sees only its own tools.
        let shown = match caller.transport {
            Transport::Oauth => caller.scope.max(OAUTH_MAX_SCOPE),
            _ => caller.scope,
        };
        let tools = self.surface.list_tools(&caller, shown).await.map_err(to_error)?;
        Ok(ListToolsResult::with_all_items(tools.iter().map(to_tool).collect()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let caller = self.caller(&ctx).await?;
        let args = serde_json::Value::Object(request.arguments.unwrap_or_default());
        let result = match self.surface.call_tool(&caller, &request.name, args).await.map_err(to_error)? {
            ToolOutcome::Ok(v) => CallToolResult::structured(v),
            ToolOutcome::Error(m) => CallToolResult::error(vec![ContentBlock::text(m)]),
        };
        Ok(result.into())
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        let caller = self.caller(&ctx).await?;
        let items = self.surface.list_resources(&caller).await.map_err(to_error)?;
        Ok(ListResourcesResult::with_all_items(
            items
                .into_iter()
                .map(|r| {
                    Resource::new(r.uri, r.name).with_description(r.description).with_mime_type("application/json")
                })
                .collect(),
        ))
    }

    async fn list_resource_templates(
        &self,
        _request: Option<PaginatedRequestParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<ListResourceTemplatesResult, ErrorData> {
        let caller = self.caller(&ctx).await?;
        self.surface.log_list(&caller, "resources/templates/list").await.map_err(to_error)?;
        Ok(ListResourceTemplatesResult::with_all_items(
            self.surface
                .templates()
                .into_iter()
                .map(|t| {
                    ResourceTemplate::new(t.uri_template, t.name)
                        .with_title(t.title)
                        .with_description(t.description)
                        .with_mime_type("application/json")
                })
                .collect(),
        ))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        ctx: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        let caller = self.caller(&ctx).await?;
        let value = self.surface.read_resource(&caller, &request.uri).await.map_err(to_error)?;
        let text = serde_json::to_string(&value).map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
        Ok(ReadResourceResult::new(vec![ResourceContents::text(text, request.uri).with_mime_type("application/json")])
            .into())
    }

    async fn list_prompts(
        &self,
        _request: Option<PaginatedRequestParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, ErrorData> {
        let caller = self.caller(&ctx).await?;
        self.surface.log_list(&caller, "prompts/list").await.map_err(to_error)?;
        Ok(ListPromptsResult::with_all_items(self.surface.prompts().iter().map(to_prompt).collect()))
    }

    async fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        ctx: RequestContext<RoleServer>,
    ) -> Result<GetPromptResponse, ErrorData> {
        let caller = self.caller(&ctx).await?;
        let args: JsonObject = request.arguments.unwrap_or_default();
        let text = self.surface.get_prompt(&caller, &request.name, args).await.map_err(to_error)?;
        let mut result = GetPromptResult::new(vec![PromptMessage::new_text(Role::User, text)]);
        if let Some(p) = self.surface.prompts().into_iter().find(|p| p.name == request.name) {
            result = result.with_description(p.description);
        }
        Ok(result.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RegistrySurface;
    use crate::surface::Scope;

    async fn server() -> RmcpServer<RegistrySurface> {
        let app = hearth_api::App::in_memory().await;
        RmcpServer::http(RegistrySurface::new(app, Arc::new(hearth_api::registry())))
    }

    #[tokio::test]
    async fn supported_versions_are_2025_11_25_and_2026_07_28() {
        let s = server().await;
        assert_eq!(
            s.supported_protocol_versions().as_ref(),
            &[ProtocolVersion::V_2025_11_25, ProtocolVersion::V_2026_07_28]
        );
        let info = s.get_info();
        assert_eq!(info.server_info.name, "hearth");
        assert!(info.capabilities.tools.is_some());
        assert!(info.capabilities.resources.is_some());
        assert!(info.capabilities.prompts.is_some());
    }

    #[test]
    fn tools_carry_safe_annotations() {
        let schema = Arc::new(serde_json::Map::from_iter([("type".to_string(), serde_json::json!("object"))]));
        let read = ToolInfo {
            name: "hearth_x".into(),
            title: "X".into(),
            description: "Shares: nothing.".into(),
            input_schema: schema,
            read_only: true,
            scope: Scope::Read,
        };
        let draft = ToolInfo { read_only: false, scope: Scope::Draft, ..read.clone() };
        let t = to_tool(&read);
        assert_eq!(t.name, "hearth_x");
        assert_eq!(t.title.as_deref(), Some("X"));
        let a = t.annotations.expect("annotations");
        assert_eq!(
            (a.read_only_hint, a.destructive_hint, a.idempotent_hint, a.open_world_hint),
            (Some(true), Some(false), Some(true), Some(false))
        );
        let a = to_tool(&draft).annotations.expect("annotations");
        assert_eq!((a.read_only_hint, a.destructive_hint, a.idempotent_hint), (Some(false), Some(false), Some(false)));
    }

    #[test]
    fn protocol_errors_map_to_json_rpc_codes() {
        use rmcp::model::ErrorCode;
        assert_eq!(to_error(ProtocolError::UnknownTool("x".into())).code, ErrorCode::INVALID_PARAMS);
        assert_eq!(to_error(ProtocolError::UnknownPrompt("x".into())).code, ErrorCode::INVALID_PARAMS);
        assert_eq!(to_error(ProtocolError::InvalidParams("x".into())).code, ErrorCode::INVALID_PARAMS);
        assert_eq!(to_error(ProtocolError::Refused("x".into())).code, ErrorCode::INVALID_REQUEST);
        assert_eq!(to_error(ProtocolError::ResourceNotFound("x".into())).code, ErrorCode::RESOURCE_NOT_FOUND);
        assert_eq!(to_error(ProtocolError::Unauthenticated).code, ErrorCode::INVALID_REQUEST);
        let internal = to_error(ProtocolError::Internal("db at C:\\secret\\hearth.db is locked".into()));
        assert_eq!(internal.code, ErrorCode::INTERNAL_ERROR);
        assert_eq!(internal.message, INTERNAL, "internal detail never reaches the app");
    }
}
