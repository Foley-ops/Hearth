//! In-process MCP tests: a real rmcp client talks to [`RmcpServer`] over an in-memory pipe, against
//! the fixture household (`hearth_api::testkit::Kit`). No network, no AI model.

mod connections;
mod draft_tools;
mod log;
mod plugin_tools;
mod read_tools;
mod resources_prompts;

use std::sync::Arc;

use hearth_api::testkit::Kit;
use hearth_core::mcp::{Caller, Scope, Transport};
use rmcp::model::{CallToolRequestParams, CallToolResult, ClientConfig, ProtocolVersion};
use rmcp::service::RunningService;
use rmcp::{ClientLifecycleMode, ClientServiceExt, RoleClient, ServiceError, ServiceExt};
use serde_json::Value;

use crate::{RegistrySurface, RmcpServer};

pub(crate) type Client = RunningService<RoleClient, ClientConfig>;

/// The connection id every test caller has, so tests can find its AI log rows.
pub(crate) const CONNECTION: &str = "conn-test";

/// A connected app acting as the Kit's guardian.
pub(crate) fn caller(kit: &Kit, scope: Scope) -> Caller {
    Caller {
        connection_id: CONNECTION.into(),
        app_name: "Test app".into(),
        scope,
        transport: Transport::Stdio,
        actor: kit.guardian.clone(),
    }
}

fn server(kit: &Kit, caller: Caller) -> RmcpServer<RegistrySurface> {
    let surface = RegistrySurface::new(kit.app.clone(), Arc::new(kit.registry.clone()));
    RmcpServer::fixed(surface, caller)
}

/// Serve over one end of a pipe. The server is spawned first: `serve` waits for the client's
/// first message before it returns (Critique B5).
fn spawn_server(kit: &Kit, caller: Caller) -> tokio::io::DuplexStream {
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    let s = server(kit, caller);
    tokio::spawn(async move {
        if let Ok(running) = s.serve(server_io).await {
            let _ = running.waiting().await;
        }
    });
    client_io
}

/// A 2026-07-28 (stateless, `server/discover`) client.
pub(crate) async fn connect(kit: &Kit, scope: Scope) -> Client {
    connect_as(kit, caller(kit, scope)).await
}

/// A 2026-07-28 client for a given connection (another household's app, say).
pub(crate) async fn connect_as(kit: &Kit, caller: Caller) -> Client {
    let io = spawn_server(kit, caller);
    ClientConfig::default()
        .serve_with_lifecycle(
            io,
            ClientLifecycleMode::Discover { preferred_versions: vec![ProtocolVersion::V_2026_07_28] },
        )
        .await
        .expect("client connects")
}

/// A 2025-11-25 client, which uses `initialize`.
pub(crate) async fn connect_2025(kit: &Kit, scope: Scope) -> Client {
    let io = spawn_server(kit, caller(kit, scope));
    ClientConfig::default()
        .with_protocol_version(ProtocolVersion::V_2025_11_25)
        .serve(io)
        .await
        .expect("client connects")
}

pub(crate) async fn call(client: &Client, name: &'static str, args: Value) -> Result<CallToolResult, ServiceError> {
    let args = match args {
        Value::Object(m) => m,
        other => panic!("tool arguments are an object, not {other}"),
    };
    client.call_tool(CallToolRequestParams::new(name).with_arguments(args)).await
}

/// The text of a tool error.
pub(crate) fn error_text(r: &CallToolResult) -> String {
    assert_eq!(r.is_error, Some(true), "expected a tool error: {r:?}");
    r.content.iter().filter_map(|c| c.as_text().map(|t| t.text.clone())).collect::<Vec<_>>().join("\n")
}

/// The AI log rows this test's app wrote: `(feature_key, data_class, outcome)`, oldest first.
pub(crate) async fn log_rows(kit: &Kit) -> Vec<(String, String, String)> {
    sqlx::query_as(
        "SELECT feature_key, data_class, outcome FROM ai_call_log WHERE mcp_app_id=? AND actor=? ORDER BY at, rowid",
    )
    .bind(CONNECTION)
    .bind(format!("app:{CONNECTION}"))
    .fetch_all(&kit.app.pool)
    .await
    .unwrap()
}
