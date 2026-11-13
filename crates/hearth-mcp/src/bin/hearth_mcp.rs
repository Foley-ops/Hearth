//! `hearth-mcp --household <id> [--endpoint <file>]`: launched by an AI app on this computer to
//! reach the running Hearth desktop app (S309, ADR-108). The token comes from the environment
//! (`HEARTH_MCP_TOKEN`), never the command line. After a one-line handshake it is a byte pipe:
//! stdin to the desktop's local socket, the socket to stdout. Everything it says goes to stderr.

use std::path::PathBuf;
use std::process::exit;

use hearth_mcp::local::{EndpointFile, HANDSHAKE_VERSION, Hello, HelloReply, default_endpoint_file};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

const NOT_RUNNING: &str = "Hearth isn't open on this computer, or no app is connected. Open Hearth and try again.";
const USAGE: &str = "Usage: hearth-mcp --household <id> [--endpoint <file>]  (token in HEARTH_MCP_TOKEN)";

fn fail(code: i32, message: &str) -> ! {
    eprintln!("hearth-mcp: {message}");
    exit(code)
}

/// Copy `from` to `to` chunk by chunk, flushing after each one (AI apps read line by line, so a
/// buffered tail would stall them). Returns when `from` ends or `to` fails.
async fn pump(mut from: impl AsyncRead + Unpin, mut to: impl AsyncWrite + Unpin) {
    let mut buf = vec![0u8; 64 * 1024];
    while let Ok(n) = from.read(&mut buf).await {
        if n == 0 || to.write_all(&buf[..n]).await.is_err() || to.flush().await.is_err() {
            break;
        }
    }
}

#[tokio::main]
async fn main() {
    let (mut household, mut endpoint) = (None, None);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--household" => household = args.next(),
            "--endpoint" => endpoint = args.next().map(PathBuf::from),
            _ => fail(2, USAGE),
        }
    }
    let Some(household) = household.filter(|h| !h.is_empty()) else { fail(2, USAGE) };
    let token = std::env::var("HEARTH_MCP_TOKEN").unwrap_or_default();
    if token.is_empty() {
        fail(2, "Set HEARTH_MCP_TOKEN to the connection token Hearth showed you.");
    }
    let file = endpoint
        .or_else(|| std::env::var_os("HEARTH_MCP_ENDPOINT").map(PathBuf::from))
        .or_else(default_endpoint_file)
        .unwrap_or_else(|| fail(3, NOT_RUNNING));
    let ep: EndpointFile =
        std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| fail(3, NOT_RUNNING));
    if ep.household_id != household {
        fail(2, &format!("Hearth on this computer is open for household {}, not {household}.", ep.household_id));
    }
    let stream = TcpStream::connect(&ep.addr).await.unwrap_or_else(|_| fail(3, NOT_RUNNING));
    let _ = stream.set_nodelay(true);
    let (r, mut w) = stream.into_split();
    let mut r = BufReader::new(r);
    let hello = Hello { hearth_mcp: HANDSHAKE_VERSION, household_id: household, token };
    let mut line = serde_json::to_vec(&hello).unwrap_or_else(|_| fail(1, "could not write the greeting"));
    line.push(b'\n');
    if w.write_all(&line).await.is_err() {
        fail(3, NOT_RUNNING);
    }
    // The reply is one short line; read no more than that before the pipe starts.
    let mut reply = String::new();
    if (&mut r).take(4096).read_line(&mut reply).await.unwrap_or(0) == 0 {
        fail(3, NOT_RUNNING);
    }
    match serde_json::from_str::<HelloReply>(reply.trim_end()) {
        Ok(HelloReply { ok: true, .. }) => {}
        Ok(HelloReply { error, .. }) => fail(4, error.as_deref().unwrap_or("Hearth refused this connection.")),
        Err(_) => fail(4, "Hearth answered in a way this hearth-mcp does not understand."),
    }
    // The same reader carries on, so nothing Hearth sent after the reply is lost. Tokio's stdin
    // never returns before EOF, so exit when Hearth closes; when the app closes stdin, the socket's
    // write side is shut and Hearth's last replies get a moment to arrive.
    let mut down = tokio::spawn(pump(r, tokio::io::stdout()));
    tokio::select! {
        _ = pump(tokio::io::stdin(), w) => {
            let _ = tokio::time::timeout(std::time::Duration::from_secs(2), &mut down).await;
        }
        _ = &mut down => {}
    }
    exit(0)
}
