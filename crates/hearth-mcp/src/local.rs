//! The desktop's local MCP endpoint (S309, ADR-108): what `hearth-mcp` (the stdio binary an AI app
//! launches) connects to.
//!
//! While the household has an unrevoked, unexpired stdio connection, the desktop listens on
//! loopback TCP (`127.0.0.1`, a free port) and writes the address to `mcp-endpoint.json` in its
//! config directory. The file holds no secret. `hearth-mcp` connects, sends one handshake line
//! (`{"hearth_mcp":1,"household_id":…,"token":…}`), and after `{"ok":true}` becomes a byte pipe
//! between the AI app and the MCP server running here. The token is re-checked on every request,
//! so a revoked or expired connection stops working at once.
//!
//! No Tauri types here, so it can be tested without a window.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use hearth_api::{App, Registry};
use hearth_core::mcp::connections;
use hearth_core::{CoreError, CoreResult};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::surface::{McpSurface, Transport};
use crate::{RegistrySurface, RmcpServer};

/// The endpoint file's name, in the desktop's config directory.
pub const ENDPOINT_FILE: &str = "mcp-endpoint.json";
/// The desktop app's identifier (`tauri.conf.json`); its config directory is
/// `<OS config dir>/<this>`, the same as Tauri's `app_config_dir`.
pub const DESKTOP_IDENTIFIER: &str = "app.hearth.desktop";
/// The handshake version `hearth-mcp` and the desktop speak.
pub const HANDSHAKE_VERSION: u32 = 1;
/// The longest handshake line accepted, in bytes (a token is 68 characters).
const MAX_HELLO: u64 = 4096;
/// How long a client has to send its handshake line.
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);

/// Where the desktop app keeps its endpoint file on this computer, if the OS has a config dir.
pub fn default_endpoint_file() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join(DESKTOP_IDENTIFIER).join(ENDPOINT_FILE))
}

/// The endpoint file: where the local endpoint listens and for which household. No secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndpointFile {
    pub addr: String,
    pub household_id: String,
    pub pid: u32,
}

/// The one line `hearth-mcp` sends before the MCP messages start. Its `Debug` never shows the token.
#[derive(Clone, Serialize, Deserialize)]
pub struct Hello {
    pub hearth_mcp: u32,
    pub household_id: String,
    pub token: String,
}

impl std::fmt::Debug for Hello {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hello")
            .field("hearth_mcp", &self.hearth_mcp)
            .field("household_id", &self.household_id)
            .field("token", &"<redacted>")
            .finish()
    }
}

/// The desktop's answer to [`Hello`]: `{"ok":true}`, or `{"ok":false,"error":"<plain words>"}`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HelloReply {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

struct Running {
    addr: SocketAddr,
    household_id: String,
    ct: CancellationToken,
    task: JoinHandle<()>,
}

/// The desktop's local MCP endpoint. Call [`LocalEndpoint::sync`] at startup and whenever the
/// household's connections may have changed; it starts or stops the listener to match.
pub struct LocalEndpoint {
    app: Arc<App>,
    surface: RegistrySurface,
    endpoint_file: PathBuf,
    /// Held across `.await` (bind, stop), so a tokio mutex.
    running: tokio::sync::Mutex<Option<Running>>,
}

impl LocalEndpoint {
    /// `config_dir` is the desktop's config directory; the endpoint file is written there.
    pub fn new(app: Arc<App>, registry: Arc<Registry>, config_dir: &Path) -> Self {
        Self {
            surface: RegistrySurface::new(app.clone(), registry),
            app,
            endpoint_file: config_dir.join(ENDPOINT_FILE),
            running: tokio::sync::Mutex::new(None),
        }
    }

    /// The endpoint file this endpoint writes.
    pub fn endpoint_file(&self) -> &Path {
        &self.endpoint_file
    }

    /// Where the endpoint listens now, if it is running.
    pub async fn addr(&self) -> Option<SocketAddr> {
        self.running.lock().await.as_ref().map(|r| r.addr)
    }

    /// Listen on `127.0.0.1:<free port>` while the household has an unrevoked, unexpired stdio
    /// connection; stop otherwise. Returns the address it listens on.
    pub async fn sync(&self) -> CoreResult<Option<SocketAddr>> {
        let mut running = self.running.lock().await;
        let household = connections::stdio_household_at(&self.app.pool, hearth_core::time::now_utc()).await?;
        if let (Some(h), Some(r)) = (&household, running.as_ref())
            && *h == r.household_id
        {
            // Still wanted. Put the file back if something removed it.
            if !self.endpoint_file.exists() {
                self.write_file(r.addr, h)?;
            }
            return Ok(Some(r.addr));
        }
        if let Some(r) = running.take() {
            stop_running(r).await;
        }
        let Some(household_id) = household else {
            self.remove_file();
            return Ok(None);
        };
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.map_err(CoreError::internal)?;
        let addr = listener.local_addr().map_err(CoreError::internal)?;
        self.write_file(addr, &household_id)?;
        let ct = CancellationToken::new();
        let task = tokio::spawn(accept_loop(listener, self.surface.clone(), ct.clone()));
        tracing::info!(%addr, "MCP local endpoint listening");
        *running = Some(Running { addr, household_id, ct, task });
        Ok(Some(addr))
    }

    /// Stop listening, close every open session and remove the endpoint file.
    pub async fn stop(&self) {
        if let Some(r) = self.running.lock().await.take() {
            stop_running(r).await;
        }
        self.remove_file();
    }

    /// Write the endpoint file atomically: a temp file in the same directory, then a rename.
    fn write_file(&self, addr: SocketAddr, household_id: &str) -> CoreResult<()> {
        let dir = self.endpoint_file.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir).map_err(CoreError::internal)?;
        let body =
            EndpointFile { addr: addr.to_string(), household_id: household_id.to_string(), pid: std::process::id() };
        let json = serde_json::to_vec_pretty(&body).map_err(CoreError::internal)?;
        let tmp = dir.join(format!("{ENDPOINT_FILE}.{}.tmp", std::process::id()));
        std::fs::write(&tmp, json).map_err(CoreError::internal)?;
        if let Err(e) = std::fs::rename(&tmp, &self.endpoint_file) {
            let _ = std::fs::remove_file(&tmp);
            return Err(CoreError::internal(e));
        }
        Ok(())
    }

    fn remove_file(&self) {
        match std::fs::remove_file(&self.endpoint_file) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => tracing::warn!("could not remove the MCP endpoint file: {e}"),
        }
    }
}

async fn stop_running(r: Running) {
    r.ct.cancel();
    let _ = r.task.await;
    tracing::info!(addr = %r.addr, "MCP local endpoint stopped");
}

async fn accept_loop(listener: TcpListener, surface: RegistrySurface, ct: CancellationToken) {
    loop {
        tokio::select! {
            _ = ct.cancelled() => break,
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => {
                    let (surface, ct) = (surface.clone(), ct.child_token());
                    tokio::spawn(async move { session(stream, surface, ct).await });
                }
                Err(e) => {
                    tracing::warn!("MCP local endpoint: accept failed: {e}");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            },
        }
    }
}

/// Read the handshake line: at most [`MAX_HELLO`] bytes, ending in a newline.
async fn read_hello<R: AsyncRead + Unpin>(r: &mut BufReader<R>) -> Result<Hello, &'static str> {
    let mut line = String::new();
    let n = (&mut *r).take(MAX_HELLO).read_line(&mut line).await.map_err(|_| "Hearth could not read the greeting")?;
    if n == 0 || !line.ends_with('\n') {
        return Err("Hearth did not receive a complete greeting from hearth-mcp");
    }
    serde_json::from_str(line.trim_end()).map_err(|_| "Hearth did not understand the greeting from hearth-mcp")
}

/// One connection from `hearth-mcp`: the handshake, then an MCP session on the same stream.
async fn session(stream: TcpStream, surface: RegistrySurface, ct: CancellationToken) {
    let _ = stream.set_nodelay(true);
    let (r, mut w) = stream.into_split();
    // The same reader serves the handshake and the session, so no buffered bytes are lost.
    let mut r = BufReader::new(r);
    let refused = match tokio::time::timeout(HELLO_TIMEOUT, read_hello(&mut r)).await {
        Err(_) => Err("hearth-mcp took too long to say hello".to_string()),
        Ok(Err(m)) => Err(m.to_string()),
        Ok(Ok(hello)) => check(&surface, &hello).await.map(|()| hello.token),
    };
    let reply = match &refused {
        Ok(_) => HelloReply { ok: true, error: None },
        Err(m) => HelloReply { ok: false, error: Some(m.clone()) },
    };
    let mut line = serde_json::to_vec(&reply).unwrap_or_else(|_| b"{\"ok\":false}".to_vec());
    line.push(b'\n');
    if w.write_all(&line).await.is_err() || w.flush().await.is_err() {
        return;
    }
    let Ok(token) = refused else {
        let _ = w.shutdown().await;
        // Drain what the client already sent (briefly) before closing: closing a socket with
        // unread data resets it, and the client could lose the refusal it hasn't read yet.
        let (mut unread, mut sink) = ((&mut r).take(64 * 1024), tokio::io::sink());
        let _ = tokio::time::timeout(Duration::from_secs(1), tokio::io::copy(&mut unread, &mut sink)).await;
        return;
    };
    if let Err(e) = RmcpServer::local(surface, token).serve_stream(r, w, ct).await {
        tracing::debug!("MCP local session ended: {e}");
    }
}

/// The handshake checks: this handshake version, a stdio token that authenticates now, and the
/// household `hearth-mcp` was started for. Refusals are plain words for the person setting it up.
async fn check(surface: &RegistrySurface, hello: &Hello) -> Result<(), String> {
    if hello.hearth_mcp != HANDSHAKE_VERSION {
        return Err(
            "This hearth-mcp does not match this version of Hearth. Use the hearth-mcp that came with Hearth.".into()
        );
    }
    let caller = surface.authenticate(&hello.token, Transport::Stdio).await.map_err(|_| {
        "This connection token is unknown, revoked or expired. Create a new connection in Hearth's AI settings."
            .to_string()
    })?;
    if caller.actor.household_id != hello.household_id {
        return Err("This connection token belongs to another household. Check --household.".into());
    }
    Ok(())
}
