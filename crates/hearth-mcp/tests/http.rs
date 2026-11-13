//! S310: the Streamable HTTP transport, end to end. `POST /mcp` is served on a loopback port; the
//! MCP SDK's HTTP client (and raw requests, for the guard) talk to it with real connection tokens.
//! No network beyond loopback, no AI model.

mod common;

use common::Local;
use hearth_core::mcp::connections::{self, NewConnection};
use hearth_core::mcp::{Scope, Transport};
use hearth_core::time::{UtcTime, now_utc};
use rmcp::model::{CallToolRequestParams, ClientConfig, ProtocolVersion};
use rmcp::service::{RoleClient, RunningService};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::{ClientLifecycleMode, ClientServiceExt, ServiceExt};

const TOOLS_LIST: &str = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;

/// A client that never uses a proxy from the environment: every request stays on loopback.
fn reqwest_client() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

/// The SDK's HTTP client transport for `url/mcp`, with `token` as its bearer when given.
fn transport(url: &str, token: Option<&str>) -> StreamableHttpClientTransport<reqwest::Client> {
    let mut cfg = StreamableHttpClientTransportConfig::with_uri(format!("{url}/mcp"));
    if let Some(t) = token {
        cfg = cfg.auth_header(t);
    }
    StreamableHttpClientTransport::with_client(reqwest_client(), cfg)
}

/// A 2025-11-25 client: it sends `initialize` (and is served statelessly, with no session).
async fn client_2025(url: &str, token: &str) -> RunningService<RoleClient, ClientConfig> {
    ClientConfig::default()
        .with_protocol_version(ProtocolVersion::V_2025_11_25)
        .serve(transport(url, Some(token)))
        .await
        .unwrap()
}

/// A 2026-07-28 client: no handshake, `server/discover`.
async fn client_2026(url: &str, token: &str) -> RunningService<RoleClient, ClientConfig> {
    ClientConfig::default()
        .serve_with_lifecycle(
            transport(url, Some(token)),
            ClientLifecycleMode::Discover { preferred_versions: vec![ProtocolVersion::V_2026_07_28] },
        )
        .await
        .unwrap()
}

/// A raw `tools/list` POST with the headers the transport requires, plus `extra`.
async fn raw_post(url: &str, extra: &[(&str, &str)]) -> reqwest::Response {
    let mut req = reqwest_client()
        .post(format!("{url}/mcp"))
        .header("Accept", "application/json, text/event-stream")
        .header("Content-Type", "application/json")
        .header("MCP-Protocol-Version", "2025-11-25")
        .body(TOOLS_LIST);
    for (k, v) in extra {
        req = req.header(*k, *v);
    }
    req.send().await.unwrap()
}

fn names(tools: &[rmcp::model::Tool]) -> Vec<String> {
    tools.iter().map(|t| t.name.to_string()).collect()
}

/// The Check: the MCP SDK's HTTP client, both a 2026-07-28 (discover) and a 2025-11-25
/// (initialize) client, lists the tools and calls one with a connection token; each call is logged.
#[tokio::test(flavor = "multi_thread")]
async fn sdk_http_client_lists_and_calls_tools() {
    let l = Local::new().await;
    let c = l.connect(Transport::Http, Scope::Draft).await;
    let url = l.serve_http().await;

    for client in [client_2026(&url, &c.token).await, client_2025(&url, &c.token).await] {
        let tools = client.list_all_tools().await.unwrap();
        assert_eq!(tools.len(), 15, "draft scope: {:?}", names(&tools));
        assert!(!names(&tools).contains(&"hearth_apply_draft".to_string()), "admin-only tool not listed");

        let r = client.call_tool(CallToolRequestParams::new("hearth_list_students")).await.unwrap();
        assert_eq!(r.is_error, Some(false), "{r:?}");
        let out = r.structured_content.expect("structured content").to_string();
        assert!(out.contains("Eli") && out.contains("June"), "{out}");
        client.cancel().await.unwrap();
    }

    let ok = |k: &str| (format!("mcp:{k}"), "ok".to_string());
    assert_eq!(
        l.log(&c.connection.id).await,
        [ok("tools/list"), ok("hearth_list_students"), ok("tools/list"), ok("hearth_list_students")],
        "every MCP call is in the AI log; the handshake is not"
    );
    let used: Option<String> = sqlx::query_scalar("SELECT last_used_at FROM mcp_connection WHERE id=?")
        .bind(&c.connection.id)
        .fetch_one(&l.kit.app.pool)
        .await
        .unwrap();
    assert!(used.is_some(), "last used is recorded");
}

/// A request from a web page (any `Origin` not configured) is refused with 403 before the token is
/// even looked at, so a bad Origin is 403 with or without a valid token.
#[tokio::test(flavor = "multi_thread")]
async fn bad_origin_is_403_even_without_a_token() {
    let l = Local::new().await;
    let c = l.connect(Transport::Http, Scope::Read).await;
    let url = l.serve_http().await;
    let bearer = format!("Bearer {}", c.token);

    let r = raw_post(&url, &[("Origin", "https://evil.example")]).await;
    assert_eq!(r.status().as_u16(), 403);
    let body: serde_json::Value = r.json().await.unwrap();
    assert_eq!(body["error"]["code"], "forbidden", "{body}");

    let r = raw_post(&url, &[("Origin", "https://evil.example"), ("Authorization", &bearer)]).await;
    assert_eq!(r.status().as_u16(), 403, "a valid token doesn't help a web page");
    let r = raw_post(&url, &[("Origin", "null"), ("Authorization", &bearer)]).await;
    assert_eq!(r.status().as_u16(), 403);
    assert!(l.log(&c.connection.id).await.is_empty(), "nothing reached Hearth");

    let r = raw_post(&url, &[("Authorization", &bearer)]).await;
    assert_eq!(r.status().as_u16(), 200, "the same request without an Origin is served");
    assert!(r.headers()["content-type"].to_str().unwrap().starts_with("application/json"), "plain JSON responses");
    let body: serde_json::Value = r.json().await.unwrap();
    assert!(body["result"]["tools"].as_array().is_some_and(|t| !t.is_empty()), "{body}");
}

/// An Origin listed in `[mcp] allowed_origins` is served (the guard and the SDK agree on it);
/// any other Origin is still refused.
#[tokio::test(flavor = "multi_thread")]
async fn configured_origins_are_allowed() {
    let l = Local::with_config(|c| c.mcp.allowed_origins = "https://app.example.com, http://localhost:*".into()).await;
    let c = l.connect(Transport::Http, Scope::Read).await;
    let url = l.serve_http().await;
    let bearer = format!("Bearer {}", c.token);
    for (origin, status) in [
        ("https://app.example.com", 200),
        ("https://app.example.com:443", 200),
        ("http://localhost:5173", 200),
        ("https://app.example.com:8443", 403),
        ("http://app.example.com", 403),
        ("https://evil.example", 403),
    ] {
        let r = raw_post(&url, &[("Origin", origin), ("Authorization", &bearer)]).await;
        assert_eq!(r.status().as_u16(), status, "{origin}");
    }
}

/// No token, or a token that doesn't work over HTTP, is 401 with a `WWW-Authenticate` challenge.
/// Refusals of a known connection are in the AI log. A guardian's browser session cookie is never
/// an MCP credential.
#[tokio::test(flavor = "multi_thread")]
async fn no_or_bad_token_is_401_with_www_authenticate() {
    let l = Local::new().await;
    let url = l.serve_http().await;
    let challenge = |r: &reqwest::Response| r.headers()["www-authenticate"].to_str().unwrap().to_string();

    let r = raw_post(&url, &[]).await;
    assert_eq!(r.status().as_u16(), 401);
    assert!(challenge(&r).starts_with("Bearer"), "{}", challenge(&r));

    let r = raw_post(&url, &[("Authorization", "Basic dXNlcjpwYXNz")]).await;
    assert_eq!(r.status().as_u16(), 401, "only bearer tokens");

    let unknown = "hm1_0000000000000000000000000000000000000000000000000000000000000000";
    let r = raw_post(&url, &[("Authorization", &format!("Bearer {unknown}"))]).await;
    assert_eq!(r.status().as_u16(), 401);
    assert!(challenge(&r).contains(r#"error="invalid_token""#), "{}", challenge(&r));

    let revoked = l.connect(Transport::Http, Scope::Read).await;
    connections::revoke_at(&l.kit.app.pool, &l.kit.guardian, &revoked.connection.id, now_utc()).await.unwrap();
    let r = raw_post(&url, &[("Authorization", &format!("Bearer {}", revoked.token))]).await;
    assert_eq!(r.status().as_u16(), 401);
    assert!(challenge(&r).contains("invalid_token"));
    assert_eq!(l.log(&revoked.connection.id).await, [("mcp:auth".to_string(), "denied_revoked".to_string())]);

    let long_ago: UtcTime = "2020-01-01T00:00:00Z".parse().unwrap();
    let n = NewConnection {
        app_name: "Old app".into(),
        scope: Scope::Read,
        transport: Transport::Http,
        acknowledge_admin: false,
    };
    let expired = connections::create_at(&l.kit.app.pool, &l.kit.guardian, n, false, long_ago).await.unwrap();
    let r = raw_post(&url, &[("Authorization", &format!("Bearer {}", expired.token))]).await;
    assert_eq!(r.status().as_u16(), 401);
    assert_eq!(l.log(&expired.connection.id).await, [("mcp:auth".to_string(), "denied_expired".to_string())]);

    let stdio = l.connect(Transport::Stdio, Scope::Read).await;
    let r = raw_post(&url, &[("Authorization", &format!("Bearer {}", stdio.token))]).await;
    assert_eq!(r.status().as_u16(), 401, "a stdio token works only on the desktop's local socket");
    assert_eq!(l.log(&stdio.connection.id).await, [("mcp:auth".to_string(), "denied_transport".to_string())]);

    let s = hearth_core::auth::session::create(
        &l.kit.app.pool,
        &l.kit.guardian.user_id,
        hearth_core::auth::Role::Guardian,
        None,
    )
    .await
    .unwrap();
    let cookie = format!("hearth_session={}", s.id);
    let r = raw_post(&url, &[("Cookie", &cookie), ("X-CSRF-Token", &s.csrf_token)]).await;
    assert_eq!(r.status().as_u16(), 401, "a signed-in browser session is not an MCP credential");

    let r = reqwest_client().get(format!("{url}/mcp")).send().await.unwrap();
    assert_eq!(r.status().as_u16(), 401, "every method is behind the guard");
}

/// A hosted Hearth refuses static connection tokens: apps there connect through sign-in (S311).
#[tokio::test(flavor = "multi_thread")]
async fn hosted_refuses_static_tokens() {
    let l = Local::with_config(|c| c.server.hosted = true).await;
    // Made as if before the household moved to a hosted Hearth (`create` refuses on hosted).
    let n = NewConnection {
        app_name: "Desk app".into(),
        scope: Scope::Read,
        transport: Transport::Http,
        acknowledge_admin: false,
    };
    let c = connections::create_at(&l.kit.app.pool, &l.kit.guardian, n, false, now_utc()).await.unwrap();
    let url = l.serve_http().await;
    let r = raw_post(&url, &[("Authorization", &format!("Bearer {}", c.token))]).await;
    assert_eq!(r.status().as_u16(), 401);
    assert!(r.headers()["www-authenticate"].to_str().unwrap().contains("invalid_token"));
    assert_eq!(l.log(&c.connection.id).await, [("mcp:auth".to_string(), "denied_transport".to_string())]);
}

/// The SDK client without a token learns that authorization is required.
#[tokio::test(flavor = "multi_thread")]
async fn sdk_client_sees_authorization_required() {
    let l = Local::new().await;
    let url = l.serve_http().await;
    for lifecycle in [
        ClientLifecycleMode::Initialize,
        ClientLifecycleMode::Discover { preferred_versions: vec![ProtocolVersion::V_2026_07_28] },
    ] {
        let e = ClientConfig::default()
            .with_protocol_version(ProtocolVersion::V_2025_11_25)
            .serve_with_lifecycle(transport(&url, None), lifecycle)
            .await
            .expect_err("no token, no session");
        assert!(e.is_authorization_required(), "{e:?}");
    }
}

/// AI apps send no Origin header; such a request passes the Origin check.
#[tokio::test(flavor = "multi_thread")]
async fn absent_origin_passes() {
    let l = Local::new().await;
    let c = l.connect(Transport::Http, Scope::Read).await;
    let url = l.serve_http().await;
    let client = client_2025(&url, &c.token).await;
    let tools = client.list_all_tools().await.unwrap();
    assert!(names(&tools).contains(&"hearth_list_students".to_string()));
    assert!(tools.iter().all(|t| t.annotations.as_ref().and_then(|a| a.read_only_hint) == Some(true)), "read scope");
    client.cancel().await.unwrap();
}

/// The token is checked on every request, so revoking a connection stops an app that is already
/// talking to Hearth, and the refusal is in the AI log.
#[tokio::test(flavor = "multi_thread")]
async fn revoking_mid_session_stops_the_next_request() {
    let l = Local::new().await;
    let c = l.connect(Transport::Http, Scope::Read).await;
    let url = l.serve_http().await;
    let client = client_2026(&url, &c.token).await;
    let ok = client.call_tool(CallToolRequestParams::new("hearth_list_students")).await.unwrap();
    assert_eq!(ok.is_error, Some(false));
    connections::revoke_at(&l.kit.app.pool, &l.kit.guardian, &c.connection.id, now_utc()).await.unwrap();
    assert!(client.call_tool(CallToolRequestParams::new("hearth_list_students")).await.is_err());
    let log = l.log(&c.connection.id).await;
    assert_eq!(log.last(), Some(&("mcp:auth".to_string(), "denied_revoked".to_string())), "{log:?}");
    let _ = client.cancel().await;
}

/// S313: a refused bearer token that names a connection is one AI log row (the app, `mcp:auth`,
/// D0, `denied_revoked`); a token that names no connection has no household to log under and
/// writes no row. Nothing the request carried is logged.
#[tokio::test(flavor = "multi_thread")]
async fn bearer_denials_are_logged() {
    let l = Local::new().await;
    let url = l.serve_http().await;
    let count = || async {
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM ai_call_log").fetch_one(&l.kit.app.pool).await.unwrap()
    };

    let unknown = "hm1_1111111111111111111111111111111111111111111111111111111111111111";
    let r = raw_post(&url, &[("Authorization", &format!("Bearer {unknown}"))]).await;
    assert_eq!(r.status().as_u16(), 401);
    assert_eq!(count().await, 0, "an unknown token writes no row");

    let revoked = l.connect(Transport::Http, Scope::Draft).await;
    connections::revoke_at(&l.kit.app.pool, &l.kit.guardian, &revoked.connection.id, now_utc()).await.unwrap();
    let r = raw_post(&url, &[("Authorization", &format!("Bearer {}", revoked.token))]).await;
    assert_eq!(r.status().as_u16(), 401);
    assert_eq!(count().await, 1, "one request, one row");
    let row: (String, String, String, String, Option<String>) = sqlx::query_as(
        "SELECT actor, mcp_app_id, feature_key, data_class || '/' || outcome, provider_id FROM ai_call_log",
    )
    .fetch_one(&l.kit.app.pool)
    .await
    .unwrap();
    let id = &revoked.connection.id;
    assert_eq!(row, (format!("app:{id}"), id.clone(), "mcp:auth".into(), "D0/denied_revoked".into(), None));
}
