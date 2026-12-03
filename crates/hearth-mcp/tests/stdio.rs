//! S309: the stdio transport, end to end. The MCP SDK's client launches the real `hearth-mcp`
//! binary as a child process, exactly as an AI app does; the binary connects to the desktop's local
//! endpoint (running in this test) over loopback with a real connection token.

mod common;

use common::Local;
use hearth_core::mcp::connections;
use hearth_core::mcp::{Scope, Transport};
use hearth_core::time::now_utc;
use hearth_mcp::local::EndpointFile;
use rmcp::model::{CallToolRequestParams, ClientConfig, ErrorCode, ProtocolVersion};
use rmcp::transport::TokioChildProcess;
use rmcp::{ClientLifecycleMode, ClientServiceExt, ServiceError, ServiceExt};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// Each test opens a listener on a free local port, and one checks that a stopped endpoint's port no
/// longer answers. A test running beside it could be given that freed port number, so they run one
/// at a time.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn names(tools: &[rmcp::model::Tool]) -> Vec<String> {
    tools.iter().map(|t| t.name.to_string()).collect()
}

/// The Check: an MCP SDK client over stdio lists the tools and calls one, and the call is logged.
#[tokio::test(flavor = "multi_thread")]
async fn sdk_client_over_stdio_lists_and_calls_tools() {
    let _serial = SERIAL.lock().await;
    let (l, c) = Local::connected(Scope::Draft).await;
    let t = TokioChildProcess::new(l.command(l.household(), &c.token)).unwrap();
    // A 2025-11-25 client: it uses `initialize`.
    let client = ClientConfig::default().with_protocol_version(ProtocolVersion::V_2025_11_25).serve(t).await.unwrap();
    let info = client.peer_info().expect("server info");
    assert_eq!(info.server_info.as_ref().map(|i| i.name.as_str()), Some("hearth"));

    let tools = client.list_all_tools().await.unwrap();
    assert_eq!(tools.len(), 15, "draft scope: {:?}", names(&tools));
    assert!(!names(&tools).contains(&"hearth_apply_draft".to_string()), "admin-only tool not listed");

    let r = client.call_tool(CallToolRequestParams::new("hearth_list_students")).await.unwrap();
    assert_eq!(r.is_error, Some(false), "{r:?}");
    let out = r.structured_content.expect("structured content").to_string();
    assert!(out.contains("Eli") && out.contains("June"), "{out}");

    let log = l.log(&c.connection.id).await;
    assert_eq!(
        log,
        [("mcp:tools/list".to_string(), "ok".to_string()), ("mcp:hearth_list_students".to_string(), "ok".to_string())]
    );
    client.cancel().await.unwrap();
}

/// A 2026-07-28 client (stateless, `server/discover`) works over the same pipe.
#[tokio::test(flavor = "multi_thread")]
async fn stdio_2026_client_uses_discover() {
    let _serial = SERIAL.lock().await;
    let (l, c) = Local::connected(Scope::Read).await;
    let t = TokioChildProcess::new(l.command(l.household(), &c.token)).unwrap();
    let client = ClientConfig::default()
        .serve_with_lifecycle(
            t,
            ClientLifecycleMode::Discover { preferred_versions: vec![ProtocolVersion::V_2026_07_28] },
        )
        .await
        .unwrap();
    let tools = client.list_all_tools().await.unwrap();
    assert!(names(&tools).contains(&"hearth_list_students".to_string()));
    assert!(tools.iter().all(|t| t.annotations.as_ref().and_then(|a| a.read_only_hint) == Some(true)), "read scope");
    client.cancel().await.unwrap();
}

/// Revoking a connection stops a session that is already running: the token is re-checked on every
/// request, and the refusal is in the AI log.
#[tokio::test(flavor = "multi_thread")]
async fn revoking_stops_a_running_stdio_session() {
    let _serial = SERIAL.lock().await;
    let (l, c) = Local::connected(Scope::Read).await;
    let t = TokioChildProcess::new(l.command(l.household(), &c.token)).unwrap();
    let client = ClientConfig::default().with_protocol_version(ProtocolVersion::V_2025_11_25).serve(t).await.unwrap();
    let ok = client.call_tool(CallToolRequestParams::new("hearth_list_students")).await.unwrap();
    assert_eq!(ok.is_error, Some(false));

    connections::revoke_at(&l.kit.app.pool, &l.kit.guardian, &c.connection.id, now_utc()).await.unwrap();
    match client.call_tool(CallToolRequestParams::new("hearth_list_students")).await {
        Err(ServiceError::McpError(e)) => {
            assert_eq!(e.code, ErrorCode::INVALID_REQUEST);
            assert!(e.message.contains("revoked or expired"), "{}", e.message);
        }
        other => panic!("a revoked connection is refused: {other:?}"),
    }
    let log = l.log(&c.connection.id).await;
    assert_eq!(log.last(), Some(&("mcp:auth".to_string(), "denied_revoked".to_string())), "{log:?}");
    client.cancel().await.unwrap();
}

/// The binary explains itself on stderr and exits non-zero: a wrong token, another household, an
/// HTTP token, or no Hearth running.
#[tokio::test(flavor = "multi_thread")]
async fn bad_token_or_household_exits_with_a_message() {
    let _serial = SERIAL.lock().await;
    let (l, c) = Local::connected(Scope::Read).await;
    let run = |household: &str, token: &str| {
        let mut cmd = l.command(household, token);
        cmd.stdin(std::process::Stdio::null());
        async move { cmd.output().await.unwrap() }
    };
    let stderr = |o: &std::process::Output| String::from_utf8_lossy(&o.stderr).to_string();

    let wrong = run(l.household(), "hm1_0000000000000000000000000000000000000000000000000000000000000000").await;
    assert_eq!(wrong.status.code(), Some(4), "{}", stderr(&wrong));
    assert!(stderr(&wrong).contains("revoked or expired"), "{}", stderr(&wrong));
    assert!(wrong.stdout.is_empty(), "nothing on stdout but MCP messages");

    let http = l.connect(Transport::Http, Scope::Read).await;
    let o = run(l.household(), &http.token).await;
    assert_eq!(o.status.code(), Some(4), "an HTTP token doesn't work on the local socket: {}", stderr(&o));
    assert_eq!(l.log(&http.connection.id).await, [("mcp:auth".to_string(), "denied_transport".to_string())]);

    let other = run("other-household", &c.token).await;
    assert_eq!(other.status.code(), Some(2));
    assert!(stderr(&other).contains("not other-household"), "{}", stderr(&other));

    let no_token = run(l.household(), "").await;
    assert_eq!(no_token.status.code(), Some(2));
    assert!(stderr(&no_token).contains("HEARTH_MCP_TOKEN"), "{}", stderr(&no_token));

    l.endpoint.stop().await;
    let closed = run(l.household(), &c.token).await;
    assert_eq!(closed.status.code(), Some(3));
    assert!(stderr(&closed).contains("Hearth isn't open on this computer"), "{}", stderr(&closed));
}

/// The endpoint listens only while the household has a live stdio connection, and its file says
/// where (and holds no token).
#[tokio::test(flavor = "multi_thread")]
async fn endpoint_runs_only_while_a_stdio_connection_exists() {
    let _serial = SERIAL.lock().await;
    let l = Local::new().await;
    let file = l.endpoint.endpoint_file().to_path_buf();
    assert_eq!(l.endpoint.sync().await.unwrap(), None);
    assert!(!file.exists());

    l.connect(Transport::Http, Scope::Read).await;
    assert_eq!(l.endpoint.sync().await.unwrap(), None, "an HTTP connection needs no local endpoint");

    let c = l.connect(Transport::Stdio, Scope::Read).await;
    let addr = l.endpoint.sync().await.unwrap().expect("listening");
    assert!(addr.ip().is_loopback(), "{addr}");
    let text = std::fs::read_to_string(&file).unwrap();
    let ep: EndpointFile = serde_json::from_str(&text).unwrap();
    assert_eq!((ep.addr, ep.household_id.as_str(), ep.pid), (addr.to_string(), l.household(), std::process::id()));
    assert!(!text.contains(&c.token), "the endpoint file holds no secret");
    assert_eq!(l.endpoint.sync().await.unwrap(), Some(addr), "a second sync keeps the same endpoint");

    connections::revoke_at(&l.kit.app.pool, &l.kit.guardian, &c.connection.id, now_utc()).await.unwrap();
    assert_eq!(l.endpoint.sync().await.unwrap(), None);
    assert!(!file.exists());
    assert!(tokio::net::TcpStream::connect(addr).await.is_err(), "nothing listens any more");
}

/// A client that isn't `hearth-mcp` gets a plain refusal and the socket closes; nothing reaches
/// the MCP server without a valid token.
#[tokio::test(flavor = "multi_thread")]
async fn handshake_refuses_anything_but_a_valid_greeting() {
    let _serial = SERIAL.lock().await;
    let (l, c) = Local::connected(Scope::Read).await;
    let addr = l.endpoint.addr().await.unwrap();
    let household = l.household().to_string();
    let cases = [
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}\n".to_string(),
        "not json\n".to_string(),
        format!("{{\"hearth_mcp\":2,\"household_id\":\"{household}\",\"token\":\"{}\"}}\n", c.token),
        format!("{{\"hearth_mcp\":1,\"household_id\":\"other\",\"token\":\"{}\"}}\n", c.token),
        format!("{{\"hearth_mcp\":1,\"household_id\":\"{household}\",\"token\":\"{}\"}}\n", "x".repeat(5000)),
    ];
    for line in cases {
        let s = tokio::net::TcpStream::connect(addr).await.unwrap();
        let (r, mut w) = s.into_split();
        w.write_all(line.as_bytes()).await.unwrap();
        let mut r = BufReader::new(r);
        let mut reply = String::new();
        r.read_line(&mut reply).await.unwrap();
        let v: serde_json::Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(v["ok"], false, "{line:.60} -> {reply}");
        assert!(v["error"].as_str().is_some_and(|e| !e.is_empty() && !e.contains(&c.token)));
        let mut rest = String::new();
        assert_eq!(r.read_line(&mut rest).await.unwrap_or(0), 0, "the socket closes after a refusal");
    }
    assert!(l.log(&c.connection.id).await.is_empty(), "no MCP request ran");
}
