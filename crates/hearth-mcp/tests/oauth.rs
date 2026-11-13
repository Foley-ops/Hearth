//! S311: hosted sign-in for AI apps, against a local test authorization server
//! (`common/test_as.rs`). `POST /mcp` and the authorization server both run on loopback ports; the
//! MCP SDK's HTTP client (and raw requests) carry OAuth access tokens the test registers with the
//! server. No network beyond loopback, no AI model.

mod common;

use common::Local;
use common::test_as::{self, TestAuthServer};
use hearth_core::mcp::connections;
use hearth_core::time::now_utc;
use rmcp::model::{CallToolRequestParams, ClientConfig, ProtocolVersion};
use rmcp::service::{RoleClient, RunningService};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::{ClientLifecycleMode, ClientServiceExt};
use serde_json::{Value, json};

const TOOLS_LIST: &str = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;

fn reqwest_client() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

/// The Kit household on a hosted-style Hearth whose `[mcp.oauth]` names `as_`, served at `url`.
struct Hosted {
    l: Local,
    url: String,
    as_: TestAuthServer,
}

impl Hosted {
    async fn start() -> Self {
        Self::with_config(|_| {}).await
    }

    async fn with_config(edit: impl FnOnce(&mut hearth_core::config::Config)) -> Self {
        let as_ = TestAuthServer::start().await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let public_url = format!("http://{}", listener.local_addr().unwrap());
        let (issuer, introspection_url) = (as_.issuer(), as_.introspection_url());
        let l = Local::with_config(|c| {
            c.mcp.public_url = public_url;
            c.mcp.oauth.issuer = issuer;
            c.mcp.oauth.introspection_url = introspection_url;
            c.mcp.oauth.client_id = test_as::CLIENT_ID.into();
            c.mcp.oauth.client_secret = test_as::CLIENT_SECRET.into();
            edit(c);
        })
        .await;
        let url = l.serve_http_on(listener);
        Self { l, url, as_ }
    }

    /// An introspection answer for an active token issued to `login` with `scope`, meant for this
    /// Hearth; `edit` changes it.
    fn answer(&self, login: &str, scope: &str, edit: impl FnOnce(&mut serde_json::Map<String, Value>)) -> Value {
        let now = now_utc().timestamp();
        let mut a = json!({
            "active": true,
            "iss": self.as_.issuer(),
            "aud": [format!("{}/mcp", self.url)],
            "exp": now + 3600,
            "iat": now - 60,
            "client_id": "https://claude.example/app",
            "username": login,
            "scope": scope,
        });
        edit(a.as_object_mut().unwrap());
        a
    }

    /// Register `token` for the Kit's guardian with `scope`.
    fn guardian_token(&self, token: &str, scope: &str) {
        self.as_.add(token, self.answer("nick", scope, |_| {}));
    }

    async fn client(&self, token: &str) -> RunningService<RoleClient, ClientConfig> {
        let cfg = StreamableHttpClientTransportConfig::with_uri(format!("{}/mcp", self.url)).auth_header(token);
        ClientConfig::default()
            .serve_with_lifecycle(
                StreamableHttpClientTransport::with_client(reqwest_client(), cfg),
                ClientLifecycleMode::Discover { preferred_versions: vec![ProtocolVersion::V_2026_07_28] },
            )
            .await
            .unwrap()
    }

    async fn post(&self, token: Option<&str>) -> reqwest::Response {
        let mut req = reqwest_client()
            .post(format!("{}/mcp", self.url))
            .header("Accept", "application/json, text/event-stream")
            .header("Content-Type", "application/json")
            .header("MCP-Protocol-Version", "2025-11-25")
            .body(TOOLS_LIST);
        if let Some(t) = token {
            req = req.header("Authorization", format!("Bearer {t}"));
        }
        req.send().await.unwrap()
    }

    /// The sign-in connections: `(id, app_name, scope, revoked_at)`, oldest first.
    async fn oauth_rows(&self) -> Vec<(String, String, String, Option<String>)> {
        sqlx::query_as(
            "SELECT id, app_name, scope, revoked_at FROM mcp_connection WHERE transport='oauth' ORDER BY created_at, id",
        )
        .fetch_all(&self.l.kit.app.pool)
        .await
        .unwrap()
    }
}

fn challenge(r: &reqwest::Response) -> String {
    r.headers()["www-authenticate"].to_str().unwrap().to_string()
}

fn names(tools: &[rmcp::model::Tool]) -> Vec<String> {
    tools.iter().map(|t| t.name.to_string()).collect()
}

/// RFC 9728 metadata is published outside the bearer guard, and a 401 points at it. With sign-in
/// off, the metadata routes answer 404 JSON, never the web app and never 401.
#[tokio::test(flavor = "multi_thread")]
async fn protected_resource_metadata_and_challenge() {
    let h = Hosted::start().await;
    for path in ["/.well-known/oauth-protected-resource/mcp", "/.well-known/oauth-protected-resource"] {
        let r = reqwest_client().get(format!("{}{path}", h.url)).send().await.unwrap();
        assert_eq!(r.status().as_u16(), 200, "{path}");
        let m: Value = r.json().await.unwrap();
        assert_eq!(m["resource"], format!("{}/mcp", h.url), "{m}");
        assert_eq!(m["authorization_servers"], json!([h.as_.issuer()]));
        assert_eq!(m["scopes_supported"], json!(["hearth:read", "hearth:draft", "hearth:admin"]));
        assert_eq!(m["bearer_methods_supported"], json!(["header"]));
    }
    // The authorization server it names publishes its own metadata (RFC 8414).
    let asm: Value = reqwest_client()
        .get(format!("{}/.well-known/oauth-authorization-server", h.as_.issuer()))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(asm["issuer"], h.as_.issuer());

    let r = h.post(None).await;
    assert_eq!(r.status().as_u16(), 401);
    let expected = format!(r#"resource_metadata="{}/.well-known/oauth-protected-resource/mcp""#, h.url);
    assert!(challenge(&r).starts_with("Bearer ") && challenge(&r).contains(&expected), "{}", challenge(&r));
    assert!(!challenge(&r).contains("error="), "no token is not an invalid token");

    // The SDK client without a token learns that authorization is required.
    let e = ClientConfig::default()
        .serve_with_lifecycle(
            StreamableHttpClientTransport::with_client(
                reqwest_client(),
                StreamableHttpClientTransportConfig::with_uri(format!("{}/mcp", h.url)),
            ),
            ClientLifecycleMode::Discover { preferred_versions: vec![ProtocolVersion::V_2026_07_28] },
        )
        .await
        .expect_err("no token, no session");
    assert!(e.is_authorization_required(), "{e:?}");

    let off = Local::new().await;
    let url = off.serve_http().await;
    let r = reqwest_client().get(format!("{url}/.well-known/oauth-protected-resource/mcp")).send().await.unwrap();
    assert_eq!(r.status().as_u16(), 404);
    assert!(r.headers()["content-type"].to_str().unwrap().starts_with("application/json"));
    let body: Value = r.json().await.unwrap();
    assert_eq!(body["error"]["code"], "not_found", "{body}");
}

/// A token for a guardian works with the SDK client; the app gets one connection row, named after
/// its client id's host, reused by later requests; introspection answers are cached.
#[tokio::test(flavor = "multi_thread")]
async fn valid_token_for_a_guardian_works_and_creates_one_connection() {
    let h = Hosted::start().await;
    h.guardian_token("tok1", "openid hearth:read hearth:draft");
    let client = h.client("tok1").await;
    let tools = client.list_all_tools().await.unwrap();
    assert_eq!(tools.len(), 15, "draft scope: {:?}", names(&tools));
    let r = client.call_tool(CallToolRequestParams::new("hearth_list_students")).await.unwrap();
    assert_eq!(r.is_error, Some(false), "{r:?}");
    assert!(r.structured_content.unwrap().to_string().contains("Eli"));
    client.cancel().await.unwrap();

    let rows = h.oauth_rows().await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    let (id, app_name, scope, revoked) = &rows[0];
    assert_eq!((app_name.as_str(), scope.as_str(), revoked), ("claude.example", "draft", &None));
    let created_by: String = sqlx::query_scalar("SELECT created_by FROM mcp_connection WHERE id=?")
        .bind(id)
        .fetch_one(&h.l.kit.app.pool)
        .await
        .unwrap();
    assert_eq!(created_by, h.l.kit.guardian.user_id, "the app acts as the signed-in guardian");

    // A second client with the same token reuses the row, and the introspection answer.
    let client = h.client("tok1").await;
    assert_eq!(client.list_all_tools().await.unwrap().len(), 15);
    client.cancel().await.unwrap();
    assert_eq!(h.oauth_rows().await.len(), 1);
    assert_eq!(h.as_.hits(), 1, "one introspection for every request within a minute");

    let ok = |k: &str| (format!("mcp:{k}"), "ok".to_string());
    assert_eq!(
        h.l.log(id).await,
        [ok("tools/list"), ok("hearth_list_students"), ok("tools/list")],
        "every MCP call of a signed-in app is in the AI log"
    );
}

/// Each token that fails a requirement is 401 `invalid_token`, and no connection is made.
#[tokio::test(flavor = "multi_thread")]
async fn rejected_tokens() {
    let h = Hosted::start().await;
    let cases: Vec<(&str, Value)> = vec![
        ("inactive", h.answer("nick", "hearth:read", |m| _ = m.insert("active".into(), json!(false)))),
        (
            "wrong-aud",
            h.answer("nick", "hearth:read", |m| _ = m.insert("aud".into(), json!(["https://x.example/mcp"]))),
        ),
        ("wrong-iss", h.answer("nick", "hearth:read", |m| _ = m.insert("iss".into(), json!("https://evil.example")))),
        ("expired", h.answer("nick", "hearth:read", |m| _ = m.insert("exp".into(), json!(now_utc().timestamp() - 1)))),
        ("no-hearth-scope", h.answer("nick", "openid profile", |_| {})),
        ("no-client", h.answer("nick", "hearth:read", |m| _ = m.remove("client_id"))),
    ];
    for (token, answer) in &cases {
        h.as_.add(token, answer.clone());
    }
    let tokens = cases.iter().map(|(t, _)| *t).chain([test_as::BROKEN, "never-issued"]);
    for token in tokens {
        let r = h.post(Some(token)).await;
        assert_eq!(r.status().as_u16(), 401, "{token}");
        assert!(challenge(&r).contains(r#"error="invalid_token""#), "{token}: {}", challenge(&r));
        assert!(challenge(&r).contains("resource_metadata="), "{token}");
    }
    assert!(h.oauth_rows().await.is_empty());

    // Hearth authenticates to the authorization server: wrong client credentials are refused there.
    let wrong = Hosted::with_config(|c| c.mcp.oauth.client_secret = "wrong".into()).await;
    wrong.guardian_token("tok", "hearth:read");
    assert_eq!(wrong.post(Some("tok")).await.status().as_u16(), 401);
}

/// `hearth:read` lists only the read tools; a draft tool is a tool error and logged `denied_scope`.
#[tokio::test(flavor = "multi_thread")]
async fn read_scope_hides_draft_tools() {
    let h = Hosted::start().await;
    h.guardian_token("tok", "hearth:read");
    let client = h.client("tok").await;
    let tools = client.list_all_tools().await.unwrap();
    assert_eq!(tools.len(), 9, "{:?}", names(&tools));
    assert!(!names(&tools).iter().any(|n| n.starts_with("hearth_draft_")));
    let args = json!({ "kind": "note", "body": "Hi" }).as_object().unwrap().clone();
    let r = client.call_tool(CallToolRequestParams::new("hearth_draft_message").with_arguments(args)).await.unwrap();
    assert_eq!(r.is_error, Some(true), "{r:?}");
    client.cancel().await.unwrap();
    let id = &h.oauth_rows().await[0].0;
    let log = h.l.log(id).await;
    assert!(log.contains(&("mcp:hearth_draft_message".into(), "denied_scope".into())), "{log:?}");
    let drafts: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_draft").fetch_one(&h.l.kit.app.pool).await.unwrap();
    assert_eq!(drafts, 0);
}

/// Sign-in never grants admin: the token's `hearth:admin` is capped at draft.
#[tokio::test(flavor = "multi_thread")]
async fn admin_scope_is_capped_at_draft() {
    let h = Hosted::start().await;
    h.guardian_token("tok", "hearth:admin");
    let client = h.client("tok").await;
    let tools = client.list_all_tools().await.unwrap();
    assert_eq!(tools.len(), 15, "{:?}", names(&tools));
    assert!(!names(&tools).contains(&"hearth_apply_draft".to_string()));
    client.cancel().await.unwrap();
    assert_eq!(h.oauth_rows().await[0].2, "draft");
}

/// A valid sign-in whose login is a student's or a co-teacher's is 403: only guardians connect apps.
#[tokio::test(flavor = "multi_thread")]
async fn students_and_coteachers_cannot_use_oauth() {
    let h = Hosted::start().await;
    let (_, eli_user) = &h.l.kit.student_users[0];
    // Student portal users have no login; give one, as an authorization server might claim it.
    sqlx::query("UPDATE app_user SET login='eli' WHERE id=?").bind(eli_user).execute(&h.l.kit.app.pool).await.unwrap();
    h.as_.add("student", h.answer("eli", "hearth:read hearth:draft", |_| {}));
    h.as_.add("coteacher", h.answer("co", "hearth:read hearth:draft", |_| {}));
    h.as_.add("stranger", h.answer("nobody", "hearth:read", |_| {}));
    for token in ["student", "coteacher", "stranger"] {
        let r = h.post(Some(token)).await;
        assert_eq!(r.status().as_u16(), 403, "{token}");
        let body: Value = r.json().await.unwrap();
        assert_eq!(body["error"]["code"], "forbidden", "{token}: {body}");
    }
    assert!(h.oauth_rows().await.is_empty(), "no connection for anyone but a guardian");
    // The student's and co-teacher's attempts are in the guardians' AI log; the stranger has no
    // household to log under.
    let mut rows: Vec<(String, Option<String>, Option<String>, String)> =
        sqlx::query_as("SELECT actor, feature_key, mcp_app_id, outcome FROM ai_call_log WHERE household_id=?")
            .bind(&h.l.kit.guardian.household_id)
            .fetch_all(&h.l.kit.app.pool)
            .await
            .unwrap();
    rows.sort();
    let refused =
        |who: &str| (format!("user:{who}"), Some("mcp:auth".to_string()), None, "denied_not_guardian".to_string());
    let co: (String,) =
        sqlx::query_as("SELECT id FROM app_user WHERE login='co'").fetch_one(&h.l.kit.app.pool).await.unwrap();
    let mut want = vec![refused(eli_user), refused(&co.0)];
    want.sort();
    assert_eq!(rows, want);
    let total: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM ai_call_log").fetch_one(&h.l.kit.app.pool).await.unwrap();
    assert_eq!(total.0, 2, "nothing logged for the stranger");
}

/// Revoking the app's connection stops its token at once (cached introspection or not), and the
/// refusal is logged; a token issued after the revocation is a new consent and a new connection.
#[tokio::test(flavor = "multi_thread")]
async fn revocation_sticks_until_a_newer_consent() {
    let h = Hosted::start().await;
    h.guardian_token("old", "hearth:read");
    assert_eq!(h.post(Some("old")).await.status().as_u16(), 200);
    let id = h.oauth_rows().await[0].0.clone();
    connections::revoke_at(&h.l.kit.app.pool, &h.l.kit.guardian, &id, now_utc()).await.unwrap();

    let r = h.post(Some("old")).await;
    assert_eq!(r.status().as_u16(), 401);
    assert!(challenge(&r).contains("invalid_token"));
    assert_eq!(h.l.log(&id).await.last(), Some(&("mcp:auth".to_string(), "denied_revoked".to_string())));
    // A token that doesn't say when it was issued is refused too (fail closed).
    h.as_.add("no-iat", h.answer("nick", "hearth:read", |m| _ = m.remove("iat")));
    assert_eq!(h.post(Some("no-iat")).await.status().as_u16(), 401);

    let later = now_utc().timestamp() + 5;
    h.as_.add("new", h.answer("nick", "hearth:read", |m| _ = m.insert("iat".into(), json!(later))));
    assert_eq!(h.post(Some("new")).await.status().as_u16(), 200);
    let rows = h.oauth_rows().await;
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(rows[0].3.is_some() && rows[1].3.is_none(), "the old row stays revoked; a new one is made");
    assert_eq!(h.post(Some("old")).await.status().as_u16(), 401, "the old token stays refused");
}

/// On a hosted Hearth, a signed-in app is refused student work (D2) until parental consent exists
/// (ADR-091 rule 5), and static connection tokens are refused with a pointer to sign-in.
#[tokio::test(flavor = "multi_thread")]
async fn hosted_d2_is_refused() {
    let h = Hosted::with_config(|c| c.server.hosted = true).await;
    h.guardian_token("tok", "hearth:read");
    let client = h.client("tok").await;
    let args = json!({ "studentId": h.l.kit.eli }).as_object().unwrap().clone();
    let r = client.call_tool(CallToolRequestParams::new("hearth_get_gradebook").with_arguments(args)).await.unwrap();
    assert_eq!(r.is_error, Some(true), "{r:?}");
    let r = client.call_tool(CallToolRequestParams::new("hearth_list_students")).await.unwrap();
    assert_eq!(r.is_error, Some(false), "planning data still answers");
    client.cancel().await.unwrap();
    let id = &h.oauth_rows().await[0].0;
    let log = h.l.log(id).await;
    assert!(log.contains(&("mcp:hearth_get_gradebook".into(), "denied_hosted_consent".into())), "{log:?}");

    // A static token made before the household moved to hosting: 401, pointing at sign-in.
    let n = connections::NewConnection {
        app_name: "Desk app".into(),
        scope: hearth_core::mcp::Scope::Read,
        transport: hearth_core::mcp::Transport::Http,
        acknowledge_admin: false,
    };
    let c = connections::create_at(&h.l.kit.app.pool, &h.l.kit.guardian, n, false, now_utc()).await.unwrap();
    let r = h.post(Some(&c.token)).await;
    assert_eq!(r.status().as_u16(), 401);
    assert!(challenge(&r).contains("resource_metadata=") && challenge(&r).contains("invalid_token"));
}
