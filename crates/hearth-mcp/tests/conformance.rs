//! S314: protocol conformance, offline (ADR-113). The published MCP SDK ships no conformance
//! runner, and the official suite and Inspector are installed from npm, so these cases are run here
//! instead, modelled on rmcp's own protocol tests (`tests/test_server_discover_http.rs`,
//! `tests/test_streamable_http_json_response.rs`). The JSON-RPC bodies are the fixtures in
//! `fixtures/mcp/conformance/`.
//!
//! Cases 1–8 run over both transports: raw `POST /mcp` requests (a real bearer token) and raw lines
//! through the real `hearth-mcp` binary over stdio (a real stdio token, the desktop's local endpoint
//! running in this test). Cases 9–15 are HTTP only. No network beyond loopback, no AI model.
//!
//! Where rmcp 3.10.0 answers differently from the design's table, the test asserts what rmcp does
//! and says so beside the assertion (with the rmcp file and line); those gaps, and the run of the
//! official suite and Inspector, are in `docs/MCP_CONFORMANCE.md`.

mod common;

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use common::Local;
use hearth_core::mcp::connections;
use hearth_core::mcp::{Scope, Transport};
use hearth_core::time::now_utc;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

/// The longest a single answer may take before the test fails (instead of hanging).
const WAIT: Duration = Duration::from_secs(20);

/// A conformance fixture: one JSON-RPC message.
fn fixture(name: &str) -> Value {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/mcp/conformance").join(format!("{name}.json"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The protocol version a message speaks: its `_meta` version (2026-07-28 style), else 2025-11-25.
fn version_of(body: &Value) -> String {
    body["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"].as_str().unwrap_or("2025-11-25").to_string()
}

/// One answer: the HTTP status (None over stdio) and the JSON-RPC response.
#[derive(Debug)]
struct Answer {
    status: Option<u16>,
    body: Value,
}

impl Answer {
    fn result(&self) -> &Value {
        assert!(self.body.get("error").is_none(), "expected a result: {self:?}");
        &self.body["result"]
    }

    fn error_code(&self) -> i64 {
        self.body["error"]["code"].as_i64().unwrap_or_else(|| panic!("expected a JSON-RPC error: {self:?}"))
    }
}

/// A client that never uses a proxy from the environment: every request stays on loopback. A
/// request that gets no answer fails the test instead of hanging it.
fn reqwest_client() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().timeout(WAIT).build().unwrap()
}

/// `POST /mcp` with raw bodies.
struct Http {
    url: String,
    token: String,
}

impl Http {
    /// The headers a conforming client sends with `body`: the transport's `Accept` and
    /// `Content-Type`, `MCP-Protocol-Version` (not on `initialize`), and for 2026-07-28 the
    /// SEP-2243 `Mcp-Method` and, where the method names something, `Mcp-Name` (Critique B4).
    fn headers(body: &Value) -> Vec<(&'static str, String)> {
        let mut h = vec![
            ("Accept", "application/json, text/event-stream".to_string()),
            ("Content-Type", "application/json".to_string()),
        ];
        let method = body["method"].as_str().unwrap_or_default();
        if method == "initialize" {
            return h;
        }
        let version = version_of(body);
        h.push(("MCP-Protocol-Version", version.clone()));
        if version.as_str() >= "2026-07-28" {
            h.push(("Mcp-Method", method.to_string()));
            let name = match method {
                "tools/call" | "prompts/get" => body["params"]["name"].as_str(),
                "resources/read" => body["params"]["uri"].as_str(),
                _ => None,
            };
            if let Some(n) = name {
                h.push(("Mcp-Name", n.to_string()));
            }
        }
        h
    }

    /// Post `body` with the conforming headers, minus `skip`, plus `extra`, and the bearer (none
    /// when the token is empty).
    async fn raw(&self, body: &Value, skip: &[&str], extra: &[(&str, &str)]) -> reqwest::Response {
        let mut req = reqwest_client().post(format!("{}/mcp", self.url)).body(body.to_string());
        if !self.token.is_empty() {
            req = req.header("Authorization", format!("Bearer {}", self.token));
        }
        for (k, v) in Self::headers(body) {
            if !skip.iter().any(|s| s.eq_ignore_ascii_case(k)) {
                req = req.header(k, v);
            }
        }
        for (k, v) in extra {
            req = req.header(*k, *v);
        }
        req.send().await.unwrap()
    }

    /// Post a 2025-11-25 `body` over a raw loopback socket with exactly the `Accept` header given
    /// (none for `None`; reqwest always adds `Accept: */*`); returns the HTTP status.
    async fn raw_socket(&self, body: &Value, accept: Option<&str>) -> u16 {
        let addr = self.url.trim_start_matches("http://");
        let body = body.to_string();
        let mut headers = vec![
            "POST /mcp HTTP/1.1".to_string(),
            format!("Host: {addr}"),
            format!("Authorization: Bearer {}", self.token),
            "Content-Type: application/json".to_string(),
            "MCP-Protocol-Version: 2025-11-25".to_string(),
            format!("Content-Length: {}", body.len()),
            "Connection: close".to_string(),
        ];
        if let Some(a) = accept {
            headers.push(format!("Accept: {a}"));
        }
        let request = format!("{}\r\n\r\n{body}", headers.join("\r\n"));
        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut answer = Vec::new();
        tokio::time::timeout(WAIT, stream.read_to_end(&mut answer)).await.expect("no answer").unwrap();
        let answer = String::from_utf8_lossy(&answer);
        let status = answer.split(' ').nth(1).unwrap_or_else(|| panic!("not HTTP: {answer:.200}"));
        status.parse().unwrap_or_else(|_| panic!("not HTTP: {answer:.200}"))
    }

    /// Each message is its own request (the endpoint is stateless); answers for those with an id.
    async fn exchange(&self, bodies: &[Value]) -> Vec<Answer> {
        let mut out = Vec::new();
        for b in bodies {
            let r = self.raw(b, &[], &[]).await;
            let status = r.status().as_u16();
            if b.get("id").is_none() {
                assert_eq!(status, 202, "a notification is accepted with no body");
                continue;
            }
            let text = r.text().await.unwrap();
            let body = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{status} {text:.300}: {e}"));
            out.push(Answer { status: Some(status), body });
        }
        out
    }
}

/// The real `hearth-mcp` binary over stdio, one process per exchange.
struct Pipe<'a> {
    local: &'a Local,
    token: String,
}

impl Pipe<'_> {
    /// Write each message as one line; for those with an id, read lines until its response.
    async fn exchange(&self, bodies: &[Value]) -> Vec<Answer> {
        let mut cmd = self.local.command(self.local.household(), &self.token);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = cmd.spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut out = Vec::new();
        for b in bodies {
            stdin.write_all(format!("{b}\n").as_bytes()).await.unwrap();
            stdin.flush().await.unwrap();
            let Some(id) = b.get("id") else { continue };
            loop {
                let line = tokio::time::timeout(WAIT, lines.next_line())
                    .await
                    .unwrap_or_else(|_| panic!("no answer to {b}"))
                    .unwrap()
                    .unwrap_or_else(|| panic!("hearth-mcp closed stdout before answering {b}"));
                let v: Value =
                    serde_json::from_str(&line).unwrap_or_else(|e| panic!("not JSON on stdout: {line}: {e}"));
                if v.get("id") == Some(id) {
                    out.push(Answer { status: None, body: v });
                    break;
                }
                // A notification from the server: not an answer.
                assert!(v.get("method").is_some(), "unexpected line: {line}");
            }
        }
        drop(stdin);
        let _ = child.kill().await;
        out
    }
}

/// Both transports for the Kit household: an HTTP token and a stdio token (both draft scope), the
/// local endpoint running and `POST /mcp` served on loopback.
struct Both {
    local: Local,
    http: Http,
    stdio_token: String,
}

impl Both {
    async fn new() -> Self {
        let (local, stdio) = Local::connected(Scope::Draft).await;
        let http = local.connect(Transport::Http, Scope::Draft).await;
        let url = local.serve_http().await;
        Self { http: Http { url, token: http.token }, stdio_token: stdio.token, local }
    }

    fn stdio(&self) -> Pipe<'_> {
        Pipe { local: &self.local, token: self.stdio_token.clone() }
    }

    /// Run `names` (fixtures) over both transports; `check` is given `"http"` or `"stdio"` and the
    /// answers.
    async fn each(&self, names: &[&str], check: impl Fn(&str, &[Answer])) {
        let bodies: Vec<Value> = names.iter().map(|n| fixture(n)).collect();
        check("http", &self.http.exchange(&bodies).await);
        check("stdio", &self.stdio().exchange(&bodies).await);
    }
}

/// A 2025-11-25 session over stdio starts with the handshake; HTTP is stateless and accepts the
/// same messages one by one.
const HANDSHAKE: [&str; 2] = ["initialize-2025-11-25", "initialized"];

fn with_handshake<'a>(rest: &[&'a str]) -> Vec<&'a str> {
    HANDSHAKE.iter().copied().chain(rest.iter().copied()).collect()
}

/// Case 1: `server/discover` lists both versions and the three capabilities.
#[tokio::test(flavor = "multi_thread")]
async fn case_01_discover() {
    let b = Both::new().await;
    b.each(&["discover-2026-07-28"], |via, a| {
        let r = a[0].result();
        let versions: Vec<&str> = r["supportedVersions"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert!(versions.contains(&"2025-11-25") && versions.contains(&"2026-07-28"), "{via}: {r}");
        for cap in ["tools", "resources", "prompts"] {
            assert!(r["capabilities"][cap].is_object(), "{via}: {cap} in {r}");
        }
        assert_eq!(r["_meta"]["io.modelcontextprotocol/serverInfo"]["name"], "hearth", "{via}");
        if let Some(s) = a[0].status {
            assert_eq!(s, 200);
        }
    })
    .await;
}

/// Cases 2, 2b (Critique B3) and 3: `initialize` is answered with 2025-11-25 whether the client
/// asks for 2025-11-25, an older version, or 2026-07-28 (which has no handshake;
/// `LATEST_WITH_INITIALIZE`, rmcp `src/service/server.rs:478-509`).
#[tokio::test(flavor = "multi_thread")]
async fn case_02_03_initialize_negotiates_2025_11_25() {
    let b = Both::new().await;
    for asked in ["2025-11-25", "2025-06-18", "2026-07-28"] {
        b.each(&[&format!("initialize-{asked}")], |via, a| {
            let r = a[0].result();
            assert_eq!(r["protocolVersion"], "2025-11-25", "{via}: asked {asked}: {r}");
            assert_eq!(r["serverInfo"]["name"], "hearth", "{via}");
            assert!(r["capabilities"]["tools"].is_object(), "{via}");
        })
        .await;
    }
}

/// Case 4: a 2026-07-28 request without the client's capabilities in `_meta` is invalid params
/// (HTTP 400 on the inline path).
#[tokio::test(flavor = "multi_thread")]
async fn case_04_missing_client_capabilities() {
    let b = Both::new().await;
    b.each(&["tools-list-2026-07-28-no-client-capabilities"], |via, a| {
        assert_eq!(a[0].error_code(), -32602, "{via}: {:?}", a[0]);
        if let Some(s) = a[0].status {
            assert_eq!(s, 400, "{via}");
        }
    })
    .await;
}

/// Case 5: a `_meta` protocol version Hearth doesn't speak is -32022 (unsupported version).
#[tokio::test(flavor = "multi_thread")]
async fn case_05_unknown_meta_version() {
    let b = Both::new().await;
    b.each(&["tools-list-2099-01-01"], |via, a| {
        assert_eq!(a[0].error_code(), -32022, "{via}: {:?}", a[0]);
        let supported = a[0].body["error"]["data"]["supported"].to_string();
        assert!(supported.contains("2026-07-28"), "{via}: {supported}");
        if let Some(s) = a[0].status {
            assert_eq!(s, 400, "{via}");
        }
    })
    .await;
}

/// Case 6: the tool list is deterministic (byte-identical twice) and, for 2026-07-28, marked
/// `cacheScope: private` (it depends on the connection's scope).
#[tokio::test(flavor = "multi_thread")]
async fn case_06_tools_list_is_stable_and_private() {
    let b = Both::new().await;
    b.each(&["tools-list-2026-07-28", "tools-list-2026-07-28"], |via, a| {
        let (one, two) = (a[0].result(), a[1].result());
        assert_eq!(one["tools"].to_string(), two["tools"].to_string(), "{via}");
        assert_eq!(one["tools"].as_array().unwrap().len(), 15, "{via}: draft scope");
        assert_eq!(one["cacheScope"], "private", "{via}: {one:.200}");
    })
    .await;
    b.each(&with_handshake(&["tools-list-2025-11-25", "tools-list-2025-11-25"]), |via, a| {
        let (one, two) = (a[1].result(), a[2].result());
        assert_eq!(one["tools"].to_string(), two["tools"].to_string(), "{via}: 2025-11-25");
    })
    .await;
}

/// Case 7: an unknown tool is invalid params (HTTP 200: only an unknown *method* is 404 and only a
/// malformed `_meta` is 400, rmcp `tower.rs:789-805`); a tool that fails answers with
/// `isError: true`, which the model can read.
#[tokio::test(flavor = "multi_thread")]
async fn case_07_unknown_and_failing_tools() {
    let b = Both::new().await;
    b.each(&["tools-call-unknown-2026-07-28", "tools-call-failing-2026-07-28"], |via, a| {
        assert_eq!(a[0].error_code(), -32602, "{via}: {:?}", a[0]);
        assert_eq!(a[1].result()["isError"], true, "{via}: {:?}", a[1]);
        for x in a {
            if let Some(s) = x.status {
                assert_eq!(s, 200, "{via}");
            }
        }
    })
    .await;
    b.each(&with_handshake(&["tools-call-unknown-2025-11-25"]), |via, a| {
        assert_eq!(a[1].error_code(), -32602, "{via}: 2025-11-25: {:?}", a[1]);
    })
    .await;
}

/// Case 8: an unknown resource is -32602 for 2026-07-28 peers and -32002 for 2025-11-25 peers
/// (rmcp `src/handler/server.rs:326-333`).
#[tokio::test(flavor = "multi_thread")]
async fn case_08_unknown_resource() {
    let b = Both::new().await;
    b.each(&["resources-read-unknown-2026-07-28"], |via, a| {
        assert_eq!(a[0].error_code(), -32602, "{via}: {:?}", a[0]);
    })
    .await;
    b.each(&with_handshake(&["resources-read-unknown-2025-11-25"]), |via, a| {
        assert_eq!(a[1].error_code(), -32002, "{via}: {:?}", a[1]);
    })
    .await;
}

/// Cases 9 and 10: the transport's preconditions. Without `Accept` listing both JSON and SSE it is
/// 406; a body that isn't `application/json` is 415.
#[tokio::test(flavor = "multi_thread")]
async fn case_09_10_accept_and_content_type() {
    let b = Both::new().await;
    let body = fixture("tools-list-2025-11-25");
    assert_eq!(b.http.raw_socket(&body, None).await, 406, "no Accept header at all");
    let both = Some("application/json, text/event-stream");
    assert_eq!(b.http.raw_socket(&body, both).await, 200, "the same raw request with Accept is served");
    // reqwest sends `Accept: */*` when none is set: that is not both media types either.
    let r = b.http.raw(&body, &["Accept"], &[]).await;
    assert_eq!(r.status().as_u16(), 406, "Accept: */*");
    let r = b.http.raw(&body, &["Accept"], &[("Accept", "application/json")]).await;
    assert_eq!(r.status().as_u16(), 406, "both media types are required");
    let r = b.http.raw(&body, &["Content-Type"], &[("Content-Type", "text/plain")]).await;
    assert_eq!(r.status().as_u16(), 415);
    let r = b.http.raw(&body, &[], &[]).await;
    assert_eq!(r.status().as_u16(), 200, "the same request with the right headers is served");
}

/// Case 11: the endpoint is POST only. GET (no SSE stream: stateless) and DELETE (no sessions) are
/// 405 with `Allow: POST`.
#[tokio::test(flavor = "multi_thread")]
async fn case_11_get_and_delete_are_405() {
    let b = Both::new().await;
    for method in [reqwest::Method::GET, reqwest::Method::DELETE] {
        let r = reqwest_client()
            .request(method.clone(), format!("{}/mcp", b.http.url))
            .header("Authorization", format!("Bearer {}", b.http.token))
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2025-11-25")
            .send()
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 405, "{method}");
        let allow = r.headers().get("allow").map(|v| v.to_str().unwrap().to_string());
        assert_eq!(allow.as_deref(), Some("POST"), "{method}");
    }
}

/// Case 12: a bad Origin is 403 before authentication; no token or a revoked token is 401.
#[tokio::test(flavor = "multi_thread")]
async fn case_12_origin_then_auth() {
    let b = Both::new().await;
    let body = fixture("tools-list-2025-11-25");
    let evil = [("Origin", "https://evil.example")];
    assert_eq!(b.http.raw(&body, &[], &evil).await.status().as_u16(), 403, "with a valid token");
    let nobody = Http { url: b.http.url.clone(), token: String::new() };
    assert_eq!(nobody.raw(&body, &[], &evil).await.status().as_u16(), 403, "with no token");

    let r = reqwest_client()
        .post(format!("{}/mcp", b.http.url))
        .header("Accept", "application/json, text/event-stream")
        .header("Content-Type", "application/json")
        .body(body.to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 401, "no token");

    let revoked = b.local.connect(Transport::Http, Scope::Read).await;
    connections::revoke_at(&b.local.kit.app.pool, &b.local.kit.guardian, &revoked.connection.id, now_utc())
        .await
        .unwrap();
    let gone = Http { url: b.http.url.clone(), token: revoked.token };
    assert_eq!(gone.raw(&body, &[], &[]).await.status().as_u16(), 401, "revoked token");
}

/// Case 13: the `Host` header. With `[mcp] allowed_hosts` empty (the default) any Host is served,
/// since a bearer token and the Origin check already stand in the way of DNS rebinding; with a
/// list, any other Host is 403.
#[tokio::test(flavor = "multi_thread")]
async fn case_13_host_header() {
    let b = Both::new().await;
    let body = fixture("tools-list-2025-11-25");
    let r = b.http.raw(&body, &[], &[("Host", "evil.example")]).await;
    assert_eq!(r.status().as_u16(), 200, "no host list: any Host");

    let l = Local::with_config(|c| c.mcp.allowed_hosts = "hearth.example".into()).await;
    let c = l.connect(Transport::Http, Scope::Read).await;
    let http = Http { url: l.serve_http().await, token: c.token };
    let r = http.raw(&body, &[], &[("Host", "evil.example")]).await;
    assert_eq!(r.status().as_u16(), 403, "a Host not in the list");
    let r = http.raw(&body, &[], &[("Host", "hearth.example")]).await;
    assert_eq!(r.status().as_u16(), 200, "a listed Host");
}

/// Case 14 (Critique B4): a 2026-07-28 request over HTTP must say its method in `Mcp-Method`
/// (SEP-2243); without it the answer is HTTP 400 with -32020. A mismatched `Mcp-Name` is the
/// same.
#[tokio::test(flavor = "multi_thread")]
async fn case_14_sep_2243_headers() {
    let b = Both::new().await;
    let r = b.http.raw(&fixture("tools-list-2026-07-28"), &["Mcp-Method"], &[]).await;
    assert_eq!(r.status().as_u16(), 400);
    let v: Value = r.json().await.unwrap();
    assert_eq!(v["error"]["code"], -32020, "{v}");

    let call = fixture("tools-call-failing-2026-07-28");
    let r = b.http.raw(&call, &["Mcp-Name"], &[("Mcp-Name", "hearth_list_students")]).await;
    assert_eq!(r.status().as_u16(), 400, "the header must match the body");
    let v: Value = r.json().await.unwrap();
    assert_eq!(v["error"]["code"], -32020, "{v}");
}

/// Case 15 (found by the official suite run, docs/MCP_CONFORMANCE.md): an `MCP-Protocol-Version`
/// header naming a version Hearth does not speak is HTTP 400, even one rmcp knows (rmcp
/// `tower.rs:434-466` refuses only versions it has never heard of). `initialize` is still answered
/// with 2025-11-25 when its header repeats the older version it asks for (ADR-103), and a
/// supported header is served.
#[tokio::test(flavor = "multi_thread")]
async fn case_15_unsupported_protocol_version_header() {
    let b = Both::new().await;
    let list = fixture("tools-list-2025-11-25");
    for old in ["2024-11-05", "2025-03-26", "2025-06-18"] {
        let r = b.http.raw(&list, &["MCP-Protocol-Version"], &[("MCP-Protocol-Version", old)]).await;
        assert_eq!(r.status().as_u16(), 400, "{old}");
        assert!(r.text().await.unwrap().contains(old), "{old}: the answer names the version");
    }
    let r = b.http.raw(&list, &[], &[]).await;
    assert_eq!(r.status().as_u16(), 200, "2025-11-25 is served");

    let init = fixture("initialize-2025-06-18");
    let r = b.http.raw(&init, &[], &[("MCP-Protocol-Version", "2025-06-18")]).await;
    assert_eq!(r.status().as_u16(), 200);
    let v: Value = r.json().await.unwrap();
    assert_eq!(v["result"]["protocolVersion"], "2025-11-25", "{v}");

    let nobody = Http { url: b.http.url.clone(), token: String::new() };
    let r = nobody.raw(&list, &["MCP-Protocol-Version"], &[("MCP-Protocol-Version", "2025-06-18")]).await;
    assert_eq!(r.status().as_u16(), 401, "authentication is still checked first");
}

/// Every conformance request that reached Hearth is in the AI log, under the connection that made
/// it, over both transports; the handshake and `server/discover` are not (ADR-112).
#[tokio::test(flavor = "multi_thread")]
async fn conformance_calls_are_logged() {
    let b = Both::new().await;
    let names = [
        "initialize-2025-11-25",
        "initialized",
        "discover-2026-07-28",
        "tools-list-2026-07-28",
        "tools-call-unknown-2026-07-28",
        "tools-call-failing-2026-07-28",
        "resources-read-unknown-2026-07-28",
    ];
    let expected = [
        ("mcp:tools/list", "ok"),
        ("mcp:unknown_tool", "invalid_input"),
        ("mcp:hearth_get_schedule", "invalid_input"),
        ("mcp:resource:invalid", "not_found"),
    ];
    b.each(&names, |_, _| {}).await;
    for transport in ["http", "stdio"] {
        let id: String = sqlx::query_scalar("SELECT id FROM mcp_connection WHERE transport=?")
            .bind(transport)
            .fetch_one(&b.local.kit.app.pool)
            .await
            .unwrap();
        let got = b.local.log(&id).await;
        let got: Vec<(&str, &str)> = got.iter().map(|(k, o)| (k.as_str(), o.as_str())).collect();
        assert_eq!(got, expected, "{transport}");
    }
}
