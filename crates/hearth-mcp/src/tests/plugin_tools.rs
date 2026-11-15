//! ADR-172: a plugin's actions as MCP tools (Plugin API §9). Listed only while the guardian's
//! "Allow in AI apps" switch is on, draft scope only (a signed-in read app is asked to step up, as
//! for Hearth's own draft tools, ADR-163), input checked against the action's schema, and a call
//! only leaves pending drafts in the inbox.

use std::sync::Arc;

use hearth_api::testkit::Kit;
use hearth_core::mcp::{Scope, Transport};
use hearth_core::plugins::{InstallOptions, install, package};
use rmcp::model::ErrorCode;
use serde_json::{Value, json};

use super::{CONNECTION, Client, call, caller, connect, connect_as, error_text, log_rows};
use crate::RegistrySurface;
use crate::surface::McpSurface;

const PLUGIN: &str = "org.hearth.test.probe";
const TOOL: &str = "plugin_org.hearth.test.probe_probe";
/// Its AI log feature key.
const LOGGED: &str = "mcp:plugin_org.hearth.test.probe_probe";

/// The test probe, offering its one action (with a declared input schema) to AI apps.
async fn install_probe(kit: &Kit) {
    let wasm = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/plugins/probe-v1.wasm")).unwrap();
    let caps = ["draft:schedule", "storage", "read:students"];
    let m = json!({ "api": "1", "id": PLUGIN, "name": "Probe", "version": "1.0.0", "kind": "code",
        "authors": [{ "name": "Hearth test suite" }], "license": "CC0-1.0", "description": "Test probe.",
        "code": { "module": "plugin.wasm", "exports": ["hearth_init", "run_action"] },
        "capabilities": caps,
        "actions": [{ "id": "probe", "label": "Plan a review", "input_schema": {
            "type": "object", "additionalProperties": false,
            "properties": { "call": { "type": "string" }, "input": { "type": "object" },
                "then_call": { "type": "string" }, "then_input": { "type": "object" }, "fail": { "type": "string" } } } }],
        "mcp": { "expose_actions": true } });
    let bytes = package::build(&[("manifest.json", m.to_string().as_bytes()), ("plugin.wasm", &wasm)]);
    let opts = InstallOptions {
        approved: caps.iter().map(|c| c.to_string()).collect(),
        allow_unsigned: true,
        ..Default::default()
    };
    let blobs = kit.app.blobs_for(&kit.guardian.household_id);
    install(&kit.app.pool, &blobs, &kit.guardian, &bytes, &opts).await.unwrap();
}

async fn allow(kit: &Kit, on: bool) {
    let v = kit.guardian("plugin.setAiApps", json!({ "id": PLUGIN, "on": on })).await.unwrap();
    assert_eq!(v["aiAppsAllowed"], on);
}

async fn names(client: &Client) -> Vec<String> {
    client.list_all_tools().await.unwrap().into_iter().map(|t| t.name.to_string()).collect()
}

fn draft_args() -> Value {
    json!({ "call": "draft", "input": { "entity": "schedule", "op": "create", "data": { "title": "Review fractions" } } })
}

async fn count(kit: &Kit, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(&kit.app.pool).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_tool_is_listed_only_while_the_switch_is_on() {
    let kit = Kit::new().await;
    install_probe(&kit).await;
    let client = connect(&kit, Scope::Draft).await;
    assert!(!names(&client).await.iter().any(|n| n.starts_with("plugin_")), "off by default");

    allow(&kit, true).await;
    let tools = client.list_all_tools().await.unwrap();
    let t = tools.iter().find(|t| t.name == TOOL).expect("listed once allowed");
    assert_eq!(t.title.as_deref(), Some("Probe: Plan a review"));
    assert!(t.description.as_deref().unwrap_or("").contains("only propose drafts"));
    assert_eq!(t.input_schema["properties"]["call"]["type"], "string");
    let a = t.annotations.as_ref().expect("annotations");
    assert_eq!((a.read_only_hint, a.destructive_hint), (Some(false), Some(false)));
    // Hearth's own tools come first and are unchanged.
    assert!(names(&client).await.iter().take_while(|n| !n.starts_with("plugin_")).all(|n| n.starts_with("hearth_")));

    // Off removes it at once, for the same connection.
    allow(&kit, false).await;
    assert!(!names(&client).await.contains(&TOOL.to_string()));
    let e = call(&client, TOOL, draft_args()).await.unwrap_err();
    assert!(matches!(e, rmcp::ServiceError::McpError(ref d) if d.code == ErrorCode::INVALID_PARAMS), "{e:?}");
    assert_eq!(count(&kit, "SELECT COUNT(*) FROM ai_draft").await, 0);

    // Pausing the plugin removes it too.
    allow(&kit, true).await;
    kit.guardian("pack.pause", json!({ "id": PLUGIN })).await.unwrap();
    assert!(!names(&client).await.contains(&TOOL.to_string()));
}

#[tokio::test(flavor = "multi_thread")]
async fn read_scope_never_runs_a_plugin_tool() {
    let kit = Kit::new().await;
    install_probe(&kit).await;
    allow(&kit, true).await;

    // A connection token's scope can't change: a read app does not see it, and a call is refused.
    let read = connect(&kit, Scope::Read).await;
    assert!(!names(&read).await.contains(&TOOL.to_string()));
    let r = call(&read, TOOL, draft_args()).await.unwrap();
    assert!(error_text(&r).contains("doesn't include"), "{r:?}");
    assert_eq!(count(&kit, "SELECT COUNT(*) FROM ai_draft").await, 0);
    assert!(log_rows(&kit).await.iter().any(|(k, c, o)| k == LOGGED && c == "D1" && o == "denied_scope"));

    // A signed-in read app sees it, as it sees Hearth's draft tools, so a call can step up (ADR-163).
    let oauth = hearth_core::mcp::Caller { transport: Transport::Oauth, ..caller(&kit, Scope::Read) };
    let signed_in = connect_as(&kit, oauth.clone()).await;
    let listed = names(&signed_in).await;
    assert!(listed.contains(&TOOL.to_string()) && listed.contains(&"hearth_draft_message".to_string()));
    let surface = RegistrySurface::new(kit.app.clone(), Arc::new(kit.registry.clone()));
    let request =
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": TOOL, "arguments": {} } });
    let needed = surface.scope_needed(&oauth, &request).expect("a step-up");
    assert_eq!(
        (needed.log_key.as_str(), needed.scope),
        ("plugin_tool", Scope::Draft),
        "the client's name is not logged before lookup"
    );
    assert_eq!(needed.shown, "plugin actions", "the app is told in words a person reads");
    assert!(surface.scope_needed(&caller(&kit, Scope::Draft), &request).is_none());

    // Admin is never needed.
    let draft = surface.list_tools(&caller(&kit, Scope::Draft), Scope::Draft).await.unwrap();
    assert_eq!(draft.iter().find(|t| t.name == TOOL).map(|t| t.scope), Some(Scope::Draft));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_tool_only_proposes_drafts() {
    let kit = Kit::new().await;
    install_probe(&kit).await;
    allow(&kit, true).await;
    let client = connect(&kit, Scope::Draft).await;
    let blocks = count(&kit, "SELECT COUNT(*) FROM schedule_block").await;

    let r = call(&client, TOOL, draft_args()).await.unwrap();
    assert_ne!(r.is_error, Some(true), "{r:?}");
    let out = r.structured_content.expect("structured");
    assert_eq!(out["status"], "pending");
    let ids = out["draftIds"].as_array().expect("draft ids");
    assert_eq!(ids.len(), 1);
    assert!(out.get("message").is_none() && out.get("download").is_none(), "only the drafts come back: {out}");
    let (status, app, source): (String, Option<String>, String) =
        sqlx::query_as("SELECT status, mcp_app_id, source FROM ai_draft WHERE id=?")
            .bind(ids[0].as_str().unwrap())
            .fetch_one(&kit.app.pool)
            .await
            .unwrap();
    assert_eq!((status.as_str(), app.as_deref(), source.as_str()), ("pending", Some(CONNECTION), "plugin"));
    assert_eq!(count(&kit, "SELECT COUNT(*) FROM schedule_block").await, blocks, "nothing applied");

    // Input outside the action's schema never reaches the plugin.
    let r = call(&client, TOOL, json!({ "call": 5 })).await.unwrap();
    assert!(error_text(&r).starts_with("Input doesn't match the schema"), "{r:?}");
    let r = call(&client, TOOL, json!({ "anything": true })).await.unwrap();
    assert!(error_text(&r).starts_with("Input doesn't match the schema"));

    // A run an AI app started cannot write the plugin's storage.
    let r = call(&client, TOOL, json!({ "call": "kv_set", "input": { "key": "k", "value": 1 } })).await.unwrap();
    assert!(error_text(&r).contains("from an AI app"), "{r:?}");
    assert_eq!(count(&kit, "SELECT COUNT(*) FROM plugin_kv").await, 0);
    assert_eq!(count(&kit, "SELECT COUNT(*) FROM ai_draft").await, 1);

    // The guardian accepts a complete draft in the inbox, as any other plugin draft.
    let cat: String = sqlx::query_scalar("SELECT id FROM block_category WHERE household_id=? LIMIT 1")
        .bind(&kit.guardian.household_id)
        .fetch_one(&kit.app.pool)
        .await
        .unwrap();
    let data = json!({ "title": "Nature walk", "categoryId": cat, "startAt": "2026-11-13T15:00:00Z", "durationMin": 30,
                       "studentIds": [kit.eli] });
    let args = json!({ "call": "draft", "input": { "entity": "schedule", "op": "create", "data": data } });
    let r = call(&client, TOOL, args).await.unwrap();
    let id = r.structured_content.expect("structured")["draftIds"][0].as_str().unwrap().to_string();
    let inbox = kit.guardian("draft.list", json!({ "status": "pending" })).await.unwrap();
    assert!(inbox.as_array().unwrap().iter().any(|d| d["id"] == id.as_str() && d["source"] == "plugin"));
    assert_eq!(count(&kit, "SELECT COUNT(*) FROM schedule_block").await, blocks, "pending changes nothing");
    let out = kit.guardian("draft.accept", json!({ "id": id })).await.unwrap();
    assert_eq!(out["draft"]["status"], "accepted");
    assert_eq!(count(&kit, "SELECT COUNT(*) FROM schedule_block").await, blocks + 1);

    let rows = log_rows(&kit).await;
    let outcomes: Vec<&str> = rows.iter().filter(|(k, _, _)| k == LOGGED).map(|(_, _, o)| o.as_str()).collect();
    assert_eq!(outcomes, ["ok", "invalid_input", "invalid_input", "denied_forbidden", "ok"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_plugin_tool_is_not_logged_by_name() {
    let kit = Kit::new().await;
    let client = connect(&kit, Scope::Draft).await;
    let e = call(&client, "plugin_org.example.nope_x", json!({})).await.unwrap_err();
    assert!(matches!(e, rmcp::ServiceError::McpError(ref d) if d.code == ErrorCode::INVALID_PARAMS), "{e:?}");
    let rows = log_rows(&kit).await;
    assert_eq!(rows.last().map(|r| r.0.as_str()), Some("mcp:unknown_tool"));
    assert!(!rows.iter().any(|r| r.0.contains("nope")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_plugin_tool_sends_nothing_the_plugin_wrote_and_leaves_no_drafts() {
    let kit = Kit::new().await;
    install_probe(&kit).await;
    allow(&kit, true).await;
    let client = connect(&kit, Scope::Draft).await;
    let secret = "Eli wrote: my essay about grandma";

    // The plugin drafts, then fails with its own text (say, the student work it just read).
    let mut args = draft_args();
    args["fail"] = json!(secret);
    let r = call(&client, TOOL, args).await.unwrap();
    assert_eq!(error_text(&r), "plugin: Probe could not do that. Nothing was drafted.", "{r:?}");
    assert!(!format!("{r:?}").contains("grandma"), "the plugin's words stay in Hearth: {r:?}");
    assert_eq!(count(&kit, "SELECT COUNT(*) FROM ai_draft").await, 0, "the run's draft is withdrawn");
    let audited =
        count(&kit, "SELECT COUNT(*) FROM audit_log WHERE action='plugin.callFailed' AND detail_json LIKE '%grandma%'")
            .await;
    assert_eq!(audited, 1, "Hearth's audit keeps the plugin's words");

    // Drafting and then remembering it in storage (denied from an AI app) leaves no draft for a
    // retry to repeat.
    let mut args = draft_args();
    args["then_call"] = json!("kv_set");
    args["then_input"] = json!({ "key": "drafted", "value": true });
    let r = call(&client, TOOL, args).await.unwrap();
    assert_eq!(error_text(&r), "capability denied: storage from an AI app", "{r:?}");
    assert_eq!(count(&kit, "SELECT COUNT(*) FROM ai_draft").await, 0);
}
