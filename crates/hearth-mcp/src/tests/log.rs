//! S313: the AI log for MCP calls. Every call an app makes is one row naming the app, the tool (or
//! listing, resource template or prompt), the data class and the outcome, and never the arguments
//! or the answer. The guardian's AI log names the app and filters by it.

use std::sync::Arc;

use hearth_api::testkit::Kit;
use hearth_core::mcp::connections::{self, Created, NewConnection};
use hearth_core::mcp::{Scope, Transport};
use hearth_core::time::now_utc;
use rmcp::model::{ClientConfig, GetPromptRequestParams, ProtocolVersion, ReadResourceRequestParams};
use rmcp::{ClientLifecycleMode, ClientServiceExt, ServiceExt};
use serde_json::{Value, json};

use super::{Client, call};
use crate::{RegistrySurface, RmcpServer};

async fn connection(kit: &Kit, name: &str, scope: Scope) -> Created {
    let n = NewConnection { app_name: name.into(), scope, transport: Transport::Stdio, acknowledge_admin: false };
    connections::create_at(&kit.app.pool, &kit.guardian, n, false, now_utc()).await.unwrap()
}

/// A 2026-07-28 client whose every request is checked against a real connection token, as on the
/// desktop's local socket.
async fn connect_with_token(kit: &Kit, token: &str) -> Client {
    let surface = RegistrySurface::new(kit.app.clone(), Arc::new(kit.registry.clone()));
    let server = RmcpServer::local(surface, token);
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move {
        if let Ok(running) = server.serve(server_io).await {
            let _ = running.waiting().await;
        }
    });
    ClientConfig::default()
        .serve_with_lifecycle(
            client_io,
            ClientLifecycleMode::Discover { preferred_versions: vec![ProtocolVersion::V_2026_07_28] },
        )
        .await
        .expect("client connects")
}

/// Every column of every AI log row, as text.
async fn all_log_text(kit: &Kit) -> Vec<String> {
    let cols: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info('ai_call_log') ORDER BY cid")
        .fetch_all(&kit.app.pool)
        .await
        .unwrap();
    assert!(cols.len() > 5, "{cols:?}");
    let joined =
        cols.iter().map(|c| format!("COALESCE(CAST({c} AS TEXT), '')")).collect::<Vec<_>>().join(" || '|' || ");
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT {joined} FROM ai_call_log")))
        .fetch_all(&kit.app.pool)
        .await
        .unwrap()
}

/// The S313 Check: each kind of MCP call, answered, refused or failed, is one AI log row with the
/// app, the tool, the data class and the outcome, and nothing the app sent or got back.
#[tokio::test]
async fn every_mcp_call_is_logged_with_app_tool_class_outcome() {
    let k = Kit::new().await;
    let conn = connection(&k, "Claude Desktop", Scope::Draft).await;
    let id = conn.connection.id.clone();
    let c = connect_with_token(&k, &conn.token).await;

    let tools = c.list_all_tools().await.unwrap();
    assert!(tools.iter().any(|t| t.name == "hearth_list_students"));
    let r = call(&c, "hearth_list_students", json!({})).await.unwrap();
    assert_ne!(r.is_error, Some(true), "{r:?}");
    let r = call(&c, "hearth_get_gradebook", json!({ "studentId": k.eli, "courseId": k.course })).await.unwrap();
    assert_ne!(r.is_error, Some(true), "{r:?}");
    c.read_resource(ReadResourceRequestParams::new(format!("hearth://students/{}/summary", k.eli))).await.unwrap();
    let mut args = serde_json::Map::new();
    // A past date, so the leak scan below can never match a row's own `at` timestamp.
    args.insert("weekStart".into(), Value::String("2001-01-01".into()));
    c.get_prompt(GetPromptRequestParams::new("plan_week").with_arguments(args)).await.unwrap();
    // Admin scope: above this draft-scope app's access.
    let r = call(&c, "hearth_apply_draft", json!({ "draftId": "d1" })).await.unwrap();
    assert_eq!(r.is_error, Some(true), "{r:?}");
    assert!(call(&c, "hearth_nope", json!({ "studentId": k.eli })).await.is_err());
    assert!(c.read_resource(ReadResourceRequestParams::new(format!("hearth://nope/{}", k.eli))).await.is_err());

    let rows: Vec<(String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT actor, mcp_app_id, provider_id FROM ai_call_log WHERE household_id=? ORDER BY at, rowid",
    )
    .bind(&k.guardian.household_id)
    .fetch_all(&k.app.pool)
    .await
    .unwrap();
    assert_eq!(rows.len(), 8, "{rows:?}");
    for r in &rows {
        assert_eq!(r.0, format!("app:{id}"), "{r:?}");
        assert_eq!(r.1.as_deref(), Some(id.as_str()), "{r:?}");
        assert_eq!(r.2, None, "an app's call reaches no provider of Hearth's: {r:?}");
    }
    let logged: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT feature_key, data_class, outcome FROM ai_call_log WHERE household_id=? ORDER BY at, rowid",
    )
    .bind(&k.guardian.household_id)
    .fetch_all(&k.app.pool)
    .await
    .unwrap();
    let expect = |f: &str, class: &str, outcome: &str| (f.to_string(), class.to_string(), outcome.to_string());
    assert_eq!(
        logged,
        [
            expect("mcp:tools/list", "D0", "ok"),
            expect("mcp:hearth_list_students", "D1", "ok"),
            expect("mcp:hearth_get_gradebook", "D2", "ok"),
            expect("mcp:resource:hearth://students/{id}/summary", "D1", "ok"),
            expect("mcp:prompt:plan_week", "D0", "ok"),
            expect("mcp:hearth_apply_draft", "D0", "denied_scope"),
            expect("mcp:unknown_tool", "D0", "invalid_input"),
            expect("mcp:resource:invalid", "D0", "not_found"),
        ]
    );

    // Metadata only: no student name, no id the app sent, no prompt argument, no answer text.
    let text = all_log_text(&k).await;
    assert_eq!(text.len(), 8);
    for t in &text {
        for leak in ["Eli", "June", k.eli.as_str(), k.course.as_str(), "2001-01-01", "hearth_nope", "hearth://nope"] {
            assert!(!t.contains(leak), "a log row holds {leak:?}: {t}");
        }
    }
}

/// Settings → AI → AI log: rows name the app (still after it is revoked; "A removed app" once its
/// row is gone, never the raw id), and the app filter shows only that app's calls.
#[tokio::test]
async fn ai_log_names_the_app_and_filters_by_it() {
    let k = Kit::new().await;
    let desk = connection(&k, "Claude Desktop", Scope::Read).await;
    let other = connection(&k, "Other app", Scope::Read).await;
    let (a, b) = (connect_with_token(&k, &desk.token).await, connect_with_token(&k, &other.token).await);
    call(&a, "hearth_list_students", json!({})).await.unwrap();
    a.list_all_tools().await.unwrap();
    call(&b, "hearth_list_students", json!({})).await.unwrap();

    let log = |filter: Value| {
        let k = &k;
        async move {
            let v = k.guardian("ai.log", filter).await.unwrap();
            v.as_array()
                .unwrap()
                .iter()
                .map(|r| (r["who"].as_str().unwrap().to_string(), r.clone()))
                .collect::<Vec<_>>()
        }
    };
    let all = log(json!({})).await;
    assert_eq!(all.len(), 3);
    assert_eq!(all.iter().filter(|(who, _)| who == "Claude Desktop").count(), 2);
    assert_eq!(all.iter().filter(|(who, _)| who == "Other app").count(), 1);

    let desk_id = desk.connection.id.clone();
    let only = log(json!({ "feature": format!("app:{desk_id}") })).await;
    assert_eq!(only.len(), 2);
    for (who, r) in &only {
        assert_eq!(who, "Claude Desktop");
        assert_eq!(r["mcpAppId"], json!(desk_id));
        assert!(r["featureKey"].as_str().unwrap().starts_with("mcp:"), "{r}");
    }
    let refused = log(json!({ "feature": format!("app:{desk_id}"), "kind": "refused" })).await;
    assert!(refused.is_empty());

    k.guardian("mcp.connection.revoke", json!({ "id": desk_id })).await.unwrap();
    let after = log(json!({ "feature": format!("app:{desk_id}") })).await;
    assert!(after.iter().all(|(who, _)| who == "Claude Desktop"), "a revoked app keeps its name");

    sqlx::query("DELETE FROM mcp_connection WHERE id=?").bind(&desk_id).execute(&k.app.pool).await.unwrap();
    let gone = log(json!({ "feature": format!("app:{desk_id}") })).await;
    assert_eq!(gone.len(), 2, "the log outlives the connection");
    assert!(gone.iter().all(|(who, _)| who == "A removed app"), "{gone:?}");

    // Only a guardian reads the log.
    assert!(k.as_actor(&k.coteacher, "ai.log", json!({})).await.is_err());
}
