//! S311: hosted sign-in for AI apps, against a local test authorization server
//! (`common/test_as.rs`). `POST /mcp` and the authorization server both run on loopback ports; the
//! MCP SDK's HTTP client (and raw requests) carry OAuth access tokens the test registers with the
//! server. No network beyond loopback, no AI model.

mod common;

use common::Local;
use common::test_as::{self, JwksAnswer, TestAuthServer};
use hearth_core::mcp::connections;
use hearth_core::time::now_utc;
use hearth_mcp::oauth::{OAuth, OAuthFailure};
use jsonwebtoken::{Algorithm, EncodingKey, Header};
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
        let (issuer, introspection_url, jwks_url) = (as_.issuer(), as_.introspection_url(), as_.jwks_url());
        let l = Local::with_config(|c| {
            c.mcp.public_url = public_url;
            c.mcp.oauth.issuer = issuer;
            c.mcp.oauth.introspection_url = introspection_url;
            // Read only in the JWT modes.
            c.mcp.oauth.jwks_url = jwks_url;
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

    /// The same Hearth checking JWT access tokens against the test server's JWK Set, in `mode`
    /// (`jwt` or `both`).
    async fn jwt(mode: &str) -> Self {
        let mode = mode.to_string();
        Self::with_config(move |c| c.mcp.oauth.mode = mode).await
    }

    /// JWT claims for `login` with `scope`, meant for this Hearth (the same as an introspection
    /// answer, without `active`); `edit` changes them.
    fn claims(&self, login: &str, scope: &str, edit: impl FnOnce(&mut serde_json::Map<String, Value>)) -> Value {
        let mut c = self.answer(login, scope, |m| _ = m.remove("active"));
        edit(c.as_object_mut().unwrap());
        c
    }

    /// A JWT for the Kit's guardian with `scope`, signed with the key `kid`.
    fn guardian_jwt(&self, kid: &str, scope: &str) -> String {
        self.as_.mint(kid, &self.claims("nick", scope, |_| {}))
    }

    /// POST one JSON-RPC request with `token`.
    async fn rpc(&self, token: &str, body: &Value) -> reqwest::Response {
        reqwest_client()
            .post(format!("{}/mcp", self.url))
            .header("Accept", "application/json, text/event-stream")
            .header("Content-Type", "application/json")
            .header("MCP-Protocol-Version", "2025-11-25")
            .header("Authorization", format!("Bearer {token}"))
            .body(body.to_string())
            .send()
            .await
            .unwrap()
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

fn call(name: &str, args: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": name, "arguments": args } })
}

fn draft_message() -> Value {
    call("hearth_draft_message", json!({ "kind": "note", "body": "Hi" }))
}

async fn drafts(h: &Hosted) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM ai_draft").fetch_one(&h.l.kit.app.pool).await.unwrap()
}

/// The JSON-RPC result of a 200 answer.
async fn result(r: reqwest::Response) -> Value {
    assert_eq!(r.status().as_u16(), 200);
    let body: Value = r.json().await.unwrap();
    body["result"].clone()
}

/// `hearth:read` is shown the draft tools too (never admin), so that calling one starts step-up: it
/// gets 403 with an `insufficient_scope` challenge and is logged `denied_scope`; a token with
/// `hearth:draft` then works and raises the app's connection. Admin is never challenged (sign-in
/// can't grant it), and connection tokens keep their own listing and the tool error.
#[tokio::test(flavor = "multi_thread")]
async fn read_scope_gets_a_step_up_challenge() {
    let h = Hosted::start().await;
    h.guardian_token("tok", "hearth:read");
    let client = h.client("tok").await;
    let tools = client.list_all_tools().await.unwrap();
    assert_eq!(tools.len(), 15, "the read and draft tools: {:?}", names(&tools));
    assert!(names(&tools).contains(&"hearth_draft_message".to_string()));
    assert!(!names(&tools).contains(&"hearth_apply_draft".to_string()), "admin is never shown");
    client.cancel().await.unwrap();

    let r = h.rpc("tok", &draft_message()).await;
    assert_eq!(r.status().as_u16(), 403);
    let metadata = format!("{}/.well-known/oauth-protected-resource/mcp", h.url);
    assert_eq!(
        challenge(&r),
        format!(
            r#"Bearer error="insufficient_scope", scope="hearth:read hearth:draft", resource_metadata="{metadata}", error_description="This needs hearth:draft""#
        )
    );
    let body: Value = r.json().await.unwrap();
    assert_eq!(body["error"]["details"]["requiredScope"], "hearth:draft", "{body}");
    let rows = h.oauth_rows().await;
    let id = rows[0].0.clone();
    assert_eq!(rows[0].2, "read");
    assert_eq!(h.l.log(&id).await.last(), Some(&("mcp:hearth_draft_message".into(), "denied_scope".into())));
    assert_eq!(drafts(&h).await, 0);

    // The SDK client reads the challenge as an insufficient-scope error.
    let client = h.client("tok").await;
    let args = json!({ "kind": "note", "body": "Hi" }).as_object().unwrap().clone();
    let e = client
        .call_tool(CallToolRequestParams::new("hearth_draft_message").with_arguments(args))
        .await
        .expect_err("a 403");
    assert!(format!("{e:?}").contains("insufficient_scope"), "{e:?}");
    drop(client);

    // A read tool, and an admin tool (a tool error, as before: asking again can't get admin).
    assert_eq!(result(h.rpc("tok", &call("hearth_list_students", json!({}))).await).await["isError"], false);
    let admin = call("hearth_apply_draft", json!({ "draftId": "x" }));
    assert_eq!(result(h.rpc("tok", &admin).await).await["isError"], true);

    // Step-up: the guardian allows draft; the same app's row is raised, not replaced.
    h.guardian_token("tok2", "hearth:read hearth:draft");
    let r = result(h.rpc("tok2", &draft_message()).await).await;
    assert_eq!(r["isError"], false, "{r}");
    assert_eq!(drafts(&h).await, 1);
    let rows = h.oauth_rows().await;
    assert_eq!((rows.len(), rows[0].0.as_str(), rows[0].2.as_str()), (1, id.as_str(), "draft"), "{rows:?}");
    assert_eq!(result(h.rpc("tok2", &admin).await).await["isError"], true, "draft is the most sign-in gets");
    // The old read token still gets only read.
    assert_eq!(h.rpc("tok", &draft_message()).await.status().as_u16(), 403);

    // A connection token is not signed in: it keeps the tool error.
    let n = connections::NewConnection {
        app_name: "Desk app".into(),
        scope: hearth_core::mcp::Scope::Read,
        transport: hearth_core::mcp::Transport::Http,
        acknowledge_admin: false,
    };
    let c = connections::create_at(&h.l.kit.app.pool, &h.l.kit.guardian, n, false, now_utc()).await.unwrap();
    let listed = result(h.rpc(&c.token, &serde_json::from_str(TOOLS_LIST).unwrap()).await).await;
    assert_eq!(listed["tools"].as_array().unwrap().len(), 9, "a read connection token lists only read tools");
    let r = h.rpc(&c.token, &draft_message()).await;
    assert!(r.headers().get("www-authenticate").is_none());
    assert_eq!(result(r).await["isError"], true);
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
    // An authorization server whose clock runs 20 s ahead dates a token issued before the
    // revocation after it: still refused.
    let skewed = now_utc().timestamp() + 20;
    h.as_.add("skewed", h.answer("nick", "hearth:read", |m| _ = m.insert("iat".into(), json!(skewed))));
    assert_eq!(h.post(Some("skewed")).await.status().as_u16(), 401);

    let later = now_utc().timestamp() + connections::REVOCATION_LEEWAY_SECS + 5;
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

/// RFC 9068 JWT access tokens (ADR-163): a token signed with a published key (RS256, ES256 or
/// EdDSA) and meeting every claim requirement works, with no introspection; every other token is
/// 401 `invalid_token`, and no connection is made for it.
#[tokio::test(flavor = "multi_thread")]
async fn jwt_access_tokens_are_verified_with_the_jwks() {
    let h = Hosted::jwt("jwt").await;
    for kid in [test_as::RSA_KID, test_as::EC_KID, test_as::ED_KID] {
        let r = h.post(Some(&h.guardian_jwt(kid, "hearth:read hearth:draft"))).await;
        assert_eq!(r.status().as_u16(), 200, "{kid}");
    }
    let client = h.client(&h.guardian_jwt(test_as::RSA_KID, "hearth:read hearth:draft")).await;
    assert_eq!(client.list_all_tools().await.unwrap().len(), 15, "draft scope");
    client.cancel().await.unwrap();
    assert_eq!(h.oauth_rows().await.len(), 1, "one app, one connection");
    assert_eq!(h.as_.hits(), 0, "no introspection in jwt mode");
    assert_eq!(h.as_.jwks_hits(), 1, "the JWK Set is fetched once and kept");

    // A forger's key, under a published key's name and under its own.
    h.as_.add_unpublished_key(Algorithm::RS256, "forged");
    let good = h.claims("nick", "hearth:read", |_| {});
    let header = |alg, kid: &str, typ: Option<&str>| {
        let mut t = Header::new(alg);
        t.typ = typ.map(str::to_string);
        t.kid = Some(kid.into());
        t
    };
    let wrong_signature = h.as_.mint_with(&header(Algorithm::RS256, test_as::RSA_KID, Some("at+jwt")), "forged", &good);
    let unknown_kid = h.as_.mint("forged", &good);
    // An ES256 key named in an RS256 header.
    let wrong_key_type =
        h.as_.mint_with(&header(Algorithm::RS256, test_as::EC_KID, Some("at+jwt")), test_as::RSA_KID, &good);
    // Algorithm confusion: HS256 "signed" with the RSA public key as the shared secret.
    let secret = h.as_.public_jwk(test_as::RSA_KID).to_string();
    let alg_confusion = jsonwebtoken::encode(
        &header(Algorithm::HS256, test_as::RSA_KID, Some("at+jwt")),
        &good,
        &EncodingKey::from_secret(secret.as_bytes()).unwrap(),
    )
    .unwrap();
    let typed = |typ| h.as_.mint_with(&header(Algorithm::ES256, test_as::EC_KID, typ), test_as::EC_KID, &good);
    let now = now_utc().timestamp();
    let with = |edit: &dyn Fn(&mut serde_json::Map<String, Value>)| {
        h.as_.mint(test_as::RSA_KID, &h.claims("nick", "hearth:read", |m| edit(m)))
    };
    let mut tampered: Vec<String> =
        h.guardian_jwt(test_as::EC_KID, "hearth:read").split('.').map(str::to_string).collect();
    tampered[1] = b64(&h.claims("nick", "hearth:read hearth:draft", |_| {}));
    let unsigned = test_as::unsigned(test_as::RSA_KID, &good);
    let cases: Vec<(&str, String)> = vec![
        ("wrong signature", wrong_signature),
        ("unknown kid", unknown_kid),
        ("key of another type", wrong_key_type),
        ("tampered claims", tampered.join(".")),
        ("alg none", unsigned.clone()),
        ("alg none, no signature part", unsigned.trim_end_matches('.').into()),
        ("HS256 with the public key as secret", alg_confusion),
        ("typ JWT", typed(Some("JWT"))),
        ("no typ", typed(None)),
        ("expired", with(&|m| _ = m.insert("exp".into(), json!(now - 120)))),
        ("not yet valid", with(&|m| _ = m.insert("nbf".into(), json!(now + 600)))),
        ("issued in the future", with(&|m| _ = m.insert("iat".into(), json!(now + 600)))),
        ("wrong iss", with(&|m| _ = m.insert("iss".into(), json!("https://evil.example")))),
        ("no iss", with(&|m| _ = m.remove("iss"))),
        ("wrong aud", with(&|m| _ = m.insert("aud".into(), json!(["https://x.example/mcp"])))),
        ("no Hearth scope", with(&|m| _ = m.insert("scope".into(), json!("openid profile")))),
        ("no client", with(&|m| _ = m.remove("client_id"))),
        ("an opaque token", "opaque-token".into()),
        ("not base64", "a.b.c".into()),
    ];
    for (what, token) in &cases {
        let r = h.post(Some(token)).await;
        assert_eq!(r.status().as_u16(), 401, "{what}");
        assert!(challenge(&r).contains(r#"error="invalid_token""#), "{what}: {}", challenge(&r));
    }
    assert_eq!(h.oauth_rows().await.len(), 1, "no connection for a refused token");
    assert_eq!(h.as_.hits(), 0);
    // The two missing-key cases fetch again only if 10 s have passed since the first fetch (a slow
    // run); the rate limit itself is checked with a moved clock in `jwks_rotation_is_picked_up`.
    assert!(h.as_.jwks_hits() <= 2, "at most one refetch for unknown kids: {}", h.as_.jwks_hits());
}

/// Base64url without padding, as in a JWT.
fn b64(claims: &Value) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(serde_json::to_vec(claims).unwrap())
}

/// Key rotation: a token naming a new key makes Hearth fetch the JWK Set again (at most once every
/// 10 s), and a key taken out of the set stops working. Driven through `OAuth::verify` so the
/// clock can move.
#[tokio::test(flavor = "multi_thread")]
async fn jwks_rotation_is_picked_up() {
    let h = Hosted::jwt("jwt").await;
    let oauth = OAuth::from_config(&h.l.kit.app.config).unwrap();
    let pool = &h.l.kit.app.pool;
    let t0 = now_utc();
    let at = |secs: i64| t0 + chrono::Duration::seconds(secs);
    let old = h.guardian_jwt(test_as::RSA_KID, "hearth:read");
    assert!(oauth.verify(pool, &old, at(0)).await.is_ok());
    assert_eq!(h.as_.jwks_hits(), 1);

    h.as_.add_key(Algorithm::ES256, "ec-2");
    h.as_.unpublish(test_as::RSA_KID);
    let new = h.guardian_jwt("ec-2", "hearth:read");
    assert_eq!(oauth.verify(pool, &new, at(1)).await.unwrap_err(), OAuthFailure::Invalid, "rate-limited");
    assert_eq!(h.as_.jwks_hits(), 1, "no fetch within 10 s of the last one");
    assert!(oauth.verify(pool, &new, at(11)).await.is_ok(), "the new key is fetched");
    assert_eq!(h.as_.jwks_hits(), 2);
    assert_eq!(oauth.verify(pool, &old, at(12)).await.unwrap_err(), OAuthFailure::Invalid, "the old key is gone");
    assert!(oauth.verify(pool, &new, at(13)).await.is_ok());
    assert_eq!(h.as_.jwks_hits(), 2);
    // Past five minutes the set is fetched again; if that fails, its keys are no longer used.
    h.as_.set_jwks(JwksAnswer::Fail);
    assert_eq!(oauth.verify(pool, &new, at(11 + 300)).await.unwrap_err(), OAuthFailure::Invalid);
    assert_eq!(h.as_.jwks_hits(), 3);
    h.as_.set_jwks(JwksAnswer::Keys);
    assert!(oauth.verify(pool, &new, at(11 + 311)).await.is_ok());
    assert_eq!(h.as_.jwks_hits(), 4);
}

/// A JWK Set that can't be reached, fails, is too large or isn't one: 401, never a panic or a 500.
#[tokio::test(flavor = "multi_thread")]
async fn an_unusable_jwks_is_401() {
    let closed = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}/jwks", l.local_addr().unwrap())
    };
    let h = Hosted::with_config(move |c| {
        c.mcp.oauth.mode = "jwt".into();
        c.mcp.oauth.jwks_url = closed;
    })
    .await;
    let r = h.post(Some(&h.guardian_jwt(test_as::RSA_KID, "hearth:read"))).await;
    assert_eq!(r.status().as_u16(), 401, "unreachable");
    assert!(challenge(&r).contains("invalid_token"));

    let big = format!(r#"{{"keys":[],"pad":"{}"}}"#, "x".repeat(70 * 1024));
    let answers =
        [JwksAnswer::Fail, JwksAnswer::Raw(big), JwksAnswer::Raw("[1,2]".into()), JwksAnswer::Raw("{".into())];
    for answer in answers {
        let h = Hosted::jwt("jwt").await;
        h.as_.set_jwks(answer);
        let r = h.post(Some(&h.guardian_jwt(test_as::RSA_KID, "hearth:read"))).await;
        assert_eq!(r.status().as_u16(), 401);
        assert_eq!(h.as_.jwks_hits(), 1);
    }
}

/// Mode `both`: a token whose header says `at+jwt` is verified as a JWT, never introspected;
/// any other token (opaque, or a JWT of another type) is introspected.
#[tokio::test(flavor = "multi_thread")]
async fn mode_both_introspects_tokens_that_are_not_access_jwts() {
    let h = Hosted::jwt("both").await;
    h.guardian_token("opaque", "hearth:read");
    assert_eq!(h.post(Some("opaque")).await.status().as_u16(), 200);
    assert_eq!((h.as_.hits(), h.as_.jwks_hits()), (1, 0));

    assert_eq!(h.post(Some(&h.guardian_jwt(test_as::EC_KID, "hearth:read"))).await.status().as_u16(), 200);
    assert_eq!((h.as_.hits(), h.as_.jwks_hits()), (1, 1), "a JWT access token is not introspected");

    // A JWT that is not an RFC 9068 access token: the authorization server decides.
    let mut t = Header::new(Algorithm::ES256);
    t.kid = Some(test_as::EC_KID.into());
    let other_jwt = h.as_.mint_with(&t, test_as::EC_KID, &h.claims("nick", "hearth:read", |_| {}));
    assert_eq!(h.post(Some(&other_jwt)).await.status().as_u16(), 401, "inactive at introspection");
    assert_eq!(h.as_.hits(), 2);
    h.as_.add(&other_jwt, h.answer("nick", "hearth:read", |_| {}));
    assert_eq!(h.post(Some(&other_jwt)).await.status().as_u16(), 200);
    assert_eq!(h.as_.hits(), 3);

    // A bad access JWT is refused without falling back to introspection.
    h.as_.add_unpublished_key(Algorithm::ES256, "forged");
    let mut forged = Header::new(Algorithm::ES256);
    forged.typ = Some("at+jwt".into());
    forged.kid = Some(test_as::EC_KID.into());
    let bad = h.as_.mint_with(&forged, "forged", &h.claims("nick", "hearth:read", |_| {}));
    h.as_.add(&bad, h.answer("nick", "hearth:read", |_| {}));
    assert_eq!(h.post(Some(&bad)).await.status().as_u16(), 401);
    assert_eq!(h.as_.hits(), 3, "no fallback for a JWT access token");
    assert_eq!(h.oauth_rows().await.len(), 1);
}

/// A read-scope JWT gets the same step-up challenge as an introspected token.
#[tokio::test(flavor = "multi_thread")]
async fn a_read_scope_jwt_gets_a_step_up_challenge() {
    let h = Hosted::jwt("jwt").await;
    let r = h.rpc(&h.guardian_jwt(test_as::ED_KID, "hearth:read"), &draft_message()).await;
    assert_eq!(r.status().as_u16(), 403);
    let metadata = format!(r#"resource_metadata="{}/.well-known/oauth-protected-resource/mcp""#, h.url);
    assert!(challenge(&r).starts_with(r#"Bearer error="insufficient_scope", scope="hearth:read hearth:draft""#));
    assert!(challenge(&r).contains(&metadata), "{}", challenge(&r));
    let r = result(h.rpc(&h.guardian_jwt(test_as::ED_KID, "hearth:draft"), &draft_message()).await).await;
    assert_eq!(r["isError"], false, "{r}");
}

/// Revoking the app blocks JWTs issued up to then (the existing revocation rule, with 30 s for a
/// clock that runs ahead), logged; a JWT issued later is a new consent.
#[tokio::test(flavor = "multi_thread")]
async fn revocation_blocks_earlier_jwts() {
    let h = Hosted::jwt("jwt").await;
    let old = h.guardian_jwt(test_as::RSA_KID, "hearth:read");
    assert_eq!(h.post(Some(&old)).await.status().as_u16(), 200);
    let id = h.oauth_rows().await[0].0.clone();
    // Revoked 40 s ago, so that a JWT issued since can still be dated within its own 30 s leeway.
    let revoked_at = now_utc() - chrono::Duration::seconds(40);
    connections::revoke_at(&h.l.kit.app.pool, &h.l.kit.guardian, &id, revoked_at).await.unwrap();
    let r = h.post(Some(&old)).await;
    assert_eq!(r.status().as_u16(), 401);
    assert!(challenge(&r).contains("invalid_token"));
    assert_eq!(h.l.log(&id).await.last(), Some(&("mcp:auth".to_string(), "denied_revoked".to_string())));
    let jwt_issued = |iat: i64| {
        let claims = h.claims("nick", "hearth:read", |m| _ = m.insert("iat".into(), json!(iat)));
        h.as_.mint(test_as::RSA_KID, &claims)
    };
    let skewed = jwt_issued(revoked_at.timestamp() + 20);
    assert_eq!(h.post(Some(&skewed)).await.status().as_u16(), 401, "20 s after, by a clock running ahead");

    assert_eq!(h.post(Some(&jwt_issued(now_utc().timestamp() + 5))).await.status().as_u16(), 200);
    assert_eq!(h.oauth_rows().await.len(), 2);
    assert_eq!(h.post(Some(&old)).await.status().as_u16(), 401, "the old token stays refused");
}

/// ADR-172: a plugin action the guardian allowed in AI apps is a draft tool like Hearth's own: a
/// signed-in read app sees it, and calling it gets the step-up challenge (logged without the name
/// the client sent, since the household is not read yet); with `hearth:draft` it leaves a draft.
#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_tool_steps_up_like_a_draft_tool() {
    const PLUGIN: &str = "org.hearth.test.probe";
    const TOOL: &str = "plugin_org.hearth.test.probe_probe";
    let h = Hosted::start().await;
    let kit = &h.l.kit;
    let wasm = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/plugins/probe-v1.wasm")).unwrap();
    let m = json!({ "api": "1", "id": PLUGIN, "name": "Probe", "version": "1.0.0", "kind": "code",
        "authors": [{ "name": "Hearth test suite" }], "license": "CC0-1.0", "description": "Test probe.",
        "code": { "module": "plugin.wasm", "exports": ["hearth_init", "run_action"] },
        "capabilities": ["draft:schedule"],
        "actions": [{ "id": "probe", "label": "Probe", "input_schema": { "type": "object",
            "properties": { "call": { "type": "string" }, "input": { "type": "object" } } } }],
        "mcp": { "expose_actions": true } });
    let bytes =
        hearth_core::plugins::package::build(&[("manifest.json", m.to_string().as_bytes()), ("plugin.wasm", &wasm)]);
    let opts = hearth_core::plugins::InstallOptions {
        approved: vec!["draft:schedule".into()],
        allow_unsigned: true,
        ..Default::default()
    };
    let blobs = kit.app.blobs_for(&kit.guardian.household_id);
    hearth_core::plugins::install(&kit.app.pool, &blobs, &kit.guardian, &bytes, &opts).await.unwrap();
    hearth_core::plugins::mcp::set_allowed(&kit.app.pool, &kit.guardian, PLUGIN, true).await.unwrap();

    h.guardian_token("tok", "hearth:read");
    let listed = result(h.rpc("tok", &serde_json::from_str(TOOLS_LIST).unwrap()).await).await;
    assert!(listed["tools"].as_array().unwrap().iter().any(|t| t["name"] == TOOL), "{listed}");

    let args =
        json!({ "call": "draft", "input": { "entity": "schedule", "op": "create", "data": { "title": "Review" } } });
    let r = h.rpc("tok", &call(TOOL, args.clone())).await;
    assert_eq!(r.status().as_u16(), 403);
    assert!(challenge(&r).starts_with(r#"Bearer error="insufficient_scope", scope="hearth:read hearth:draft""#));
    let body: Value = r.json().await.unwrap();
    assert_eq!(
        body["error"]["message"],
        "This app's access doesn't include plugin actions. Sign in again and allow hearth:draft.",
        "{body}"
    );
    let id = h.oauth_rows().await[0].0.clone();
    assert_eq!(h.l.log(&id).await.last(), Some(&("mcp:plugin_tool".into(), "denied_scope".into())));
    assert_eq!(drafts(&h).await, 0);

    h.guardian_token("tok2", "hearth:read hearth:draft");
    let r = result(h.rpc("tok2", &call(TOOL, args)).await).await;
    assert_eq!(r["isError"], false, "{r}");
    assert_eq!(r["structuredContent"]["status"], "pending");
    assert_eq!(drafts(&h).await, 1);
}
