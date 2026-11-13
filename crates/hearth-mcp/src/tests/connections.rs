//! S308: connection tokens at the MCP surface. A real token is checked on every request, so a
//! revoked or expired connection stops working at once, and every refusal of a known connection is
//! in the AI log.

use std::sync::Arc;

use hearth_api::testkit::Kit;
use hearth_core::mcp::connections::{self, Created, NewConnection};
use hearth_core::mcp::{Scope, Transport};
use hearth_core::time::{UtcTime, now_utc};
use rmcp::model::{ClientConfig, ProtocolVersion};
use rmcp::{ClientLifecycleMode, ClientServiceExt, ServiceExt};
use serde_json::json;

use super::call;
use crate::surface::{McpSurface, ProtocolError};
use crate::{RegistrySurface, RmcpServer};

/// `now - n days` (this crate has no chrono dependency of its own).
fn days_ago(n: i64) -> UtcTime {
    UtcTime::from_timestamp(now_utc().timestamp() - n * 86_400, 0).expect("a valid timestamp")
}

fn surface(kit: &Kit) -> RegistrySurface {
    RegistrySurface::new(kit.app.clone(), Arc::new(kit.registry.clone()))
}

async fn connect(kit: &Kit, transport: Transport, at: UtcTime) -> Created {
    let n = NewConnection { app_name: "Desk app".into(), scope: Scope::Read, transport, acknowledge_admin: false };
    connections::create_at(&kit.app.pool, &kit.guardian, n, false, at).await.unwrap()
}

/// The AI log outcomes written for connection `id`, oldest first.
async fn outcomes(kit: &Kit, id: &str) -> Vec<(String, String)> {
    sqlx::query_as("SELECT feature_key, outcome FROM ai_call_log WHERE mcp_app_id=? AND actor=? ORDER BY at, rowid")
        .bind(id)
        .bind(format!("app:{id}"))
        .fetch_all(&kit.app.pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_local_connection_stops_working_when_revoked() {
    let kit = Kit::new().await;
    let c = connect(&kit, Transport::Stdio, now_utc()).await;
    let server = RmcpServer::local(surface(&kit), c.token.as_str());
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move {
        if let Ok(running) = server.serve(server_io).await {
            let _ = running.waiting().await;
        }
    });
    let client = ClientConfig::default()
        .serve_with_lifecycle(
            client_io,
            ClientLifecycleMode::Discover { preferred_versions: vec![ProtocolVersion::V_2026_07_28] },
        )
        .await
        .expect("client connects");
    let ok = call(&client, "hearth_list_students", json!({})).await.unwrap();
    assert_ne!(ok.is_error, Some(true), "{ok:?}");

    kit.guardian("mcp.connection.revoke", json!({ "id": c.connection.id })).await.unwrap();
    let refused = call(&client, "hearth_list_students", json!({})).await;
    assert!(refused.is_err(), "a revoked token is refused on the next request: {refused:?}");
    assert_eq!(
        outcomes(&kit, &c.connection.id).await,
        [("mcp:hearth_list_students".into(), "ok".into()), ("mcp:auth".into(), "denied_revoked".into())]
    );
}

#[tokio::test]
async fn expired_and_wrong_transport_tokens_are_refused_and_logged() {
    let kit = Kit::new().await;
    let s = surface(&kit);
    let old = connect(&kit, Transport::Http, days_ago(91)).await;
    assert_eq!(s.authenticate(&old.token, Transport::Http).await, Err(ProtocolError::Unauthenticated));
    assert_eq!(outcomes(&kit, &old.connection.id).await, [("mcp:auth".into(), "denied_expired".into())]);

    let stdio = connect(&kit, Transport::Stdio, now_utc()).await;
    assert_eq!(s.authenticate(&stdio.token, Transport::Http).await, Err(ProtocolError::Unauthenticated));
    assert_eq!(outcomes(&kit, &stdio.connection.id).await, [("mcp:auth".into(), "denied_transport".into())]);
    let caller = s.authenticate(&stdio.token, Transport::Stdio).await.unwrap();
    assert_eq!((caller.actor, caller.scope), (kit.guardian.clone(), Scope::Read));

    assert_eq!(s.authenticate("hm1_nope", Transport::Http).await, Err(ProtocolError::Unauthenticated));
}

#[tokio::test]
async fn a_hosted_hearth_refuses_static_tokens() {
    let kit = Kit::with_config(|c| c.server.hosted = true).await;
    // Made as if before the server became hosted: the token is still refused.
    let c = connect(&kit, Transport::Http, now_utc()).await;
    assert_eq!(surface(&kit).authenticate(&c.token, Transport::Http).await, Err(ProtocolError::Unauthenticated));
    // The refusal names the connection in the AI log, and the connection is not marked as used.
    assert_eq!(outcomes(&kit, &c.connection.id).await, [("mcp:auth".into(), "denied_transport".into())]);
    let used: Option<String> = sqlx::query_scalar("SELECT last_used_at FROM mcp_connection WHERE id=?")
        .bind(&c.connection.id)
        .fetch_one(&kit.app.pool)
        .await
        .unwrap();
    assert_eq!(used, None);
}
