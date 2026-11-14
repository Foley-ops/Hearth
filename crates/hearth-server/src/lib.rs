//! hearth-server: the Axum HTTP server. Embeddable (desktop household mode) and a binary.

use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use axum::extract::{DefaultBodyLimit, Multipart};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use hearth_api::commands::auth::{LOGOUT_KEY, SESSION_KEY};
use hearth_api::{App, Ctx, Registry};
use hearth_core::CoreError;
use hearth_core::auth::session;
use serde_json::Value;

pub const SESSION_COOKIE: &str = "hearth_session";

/// Commands callable without a CSRF token (they run before a session exists).
/// Import commands are exempt because they run at first-run (no session yet); once a household
/// exists they require its guardian, and applying never succeeds on an install that has data.
pub const CSRF_EXEMPT: [&str; 6] =
    ["auth.status", "auth.setupGuardian", "auth.login", "auth.loginStudentPin", "import.preview", "import.apply"];

/// Exports and imports can be large (photos); only these two routes accept big bodies.
const IMPORT_LIMIT: usize = 1024 * 1024 * 1024;

/// `ai.run` carries photos inline for vision features (a contents page, S343): up to 4 photos of
/// 3.75 MB each, base64-encoded, plus the request. Every other command keeps the 2 MB default.
pub const AI_RUN_LIMIT: usize = 28 * 1024 * 1024;

/// A minute of 16 kHz WAV is about 2.6 MB in base64, more than the default: the speech commands
/// (`helper.dictate`, S352; `a11y.voiceType`, S355) get their own limit.
pub const SPEECH_LIMIT: usize = 4 * 1024 * 1024;
/// Commands that carry a recording inline.
const SPEECH_COMMANDS: &[&str] = &["helper.dictate", "a11y.voiceType"];

#[derive(Clone)]
pub struct ServerState {
    pub app: Arc<App>,
    pub registry: Arc<Registry>,
    /// Add `Secure` to cookies (when served over HTTPS).
    pub secure_cookies: bool,
    /// Built web UI (`web/dist`); `None` serves the API only.
    pub web_dir: Option<PathBuf>,
    /// Largest accepted upload in bytes (`server.max_upload_mb`).
    pub max_upload_bytes: usize,
}

impl ServerState {
    pub fn new(app: Arc<App>) -> Self {
        let max_upload_bytes = app.config.max_upload_bytes();
        Self { app, registry: Arc::new(hearth_api::registry()), secure_cookies: false, web_dir: None, max_upload_bytes }
    }
}

fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).find_map(|kv| {
        let (k, v) = kv.trim().split_once('=')?;
        (k == name).then(|| v.to_string())
    })
}

/// The actor behind the request's session cookie, if valid.
pub async fn session_from_headers(app: &App, headers: &HeaderMap) -> Option<session::Validated> {
    let sid = cookie_value(headers, SESSION_COOKIE)?;
    session::validate(&app.pool, &sid).await.ok()
}

pub fn error_response(e: &CoreError) -> Response {
    let status = StatusCode::from_u16(e.http_status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    if matches!(e, CoreError::Internal(_)) {
        tracing::error!(error = %e, "internal error");
    }
    (status, axum::Json(e.to_json())).into_response()
}

fn session_cookie(state: &ServerState, value: &str, max_age: i64) -> HeaderValue {
    let secure = if state.secure_cookies { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{SESSION_COOKIE}={value}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}"
    ))
    .expect("cookie header")
}

async fn api(
    State(state): State<ServerState>,
    Path(command): Path<String>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let validated = session_from_headers(&state.app, &headers).await;
    if !CSRF_EXEMPT.contains(&command.as_str()) {
        let sent = headers.get("x-csrf-token").and_then(|v| v.to_str().ok());
        let ok = matches!((&validated, sent), (Some(v), Some(t)) if v.session.csrf_token == t);
        if !ok {
            return error_response(&CoreError::forbidden("missing or invalid CSRF token"));
        }
    }
    let payload: Value = if body.is_empty() {
        Value::Null
    } else {
        match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(e) => return error_response(&CoreError::invalid("payload", e.to_string())),
        }
    };
    let ctx = Ctx::new(
        state.app.clone(),
        validated.as_ref().map(|v| v.actor.clone()),
        validated.as_ref().map(|v| v.session.id.clone()),
    );
    match state.registry.call(ctx, &command, payload).await {
        Ok(mut v) => {
            let mut resp_headers = HeaderMap::new();
            if let Some(obj) = v.as_object_mut() {
                if let Some(s) = obj.remove(SESSION_KEY)
                    && let Some(id) = s["id"].as_str()
                {
                    resp_headers.insert(header::SET_COOKIE, session_cookie(&state, id, 60 * 60 * 24 * 30));
                }
                if obj.remove(LOGOUT_KEY).is_some() {
                    resp_headers.insert(header::SET_COOKIE, session_cookie(&state, "", 0));
                }
            }
            (StatusCode::OK, resp_headers, axum::Json(v)).into_response()
        }
        Err(e) => error_response(&e),
    }
}

/// Session + CSRF check for routes outside the command registry.
#[allow(clippy::result_large_err)]
async fn require_session(state: &ServerState, headers: &HeaderMap, csrf: bool) -> Result<session::Validated, Response> {
    let v = session_from_headers(&state.app, headers)
        .await
        .ok_or_else(|| error_response(&CoreError::forbidden("not signed in")))?;
    if csrf && headers.get("x-csrf-token").and_then(|h| h.to_str().ok()) != Some(v.session.csrf_token.as_str()) {
        return Err(error_response(&CoreError::forbidden("missing or invalid CSRF token")));
    }
    Ok(v)
}

/// `POST /api/upload` (multipart: ownerType, ownerId, file) -> attachment row.
async fn upload(State(state): State<ServerState>, headers: HeaderMap, mut form: Multipart) -> Response {
    let v = match require_session(&state, &headers, true).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let (mut owner_type, mut owner_id, mut file) = (String::new(), String::new(), None);
    loop {
        let field = match form.next_field().await {
            Ok(Some(f)) => f,
            Ok(None) => break,
            Err(e) => return error_response(&CoreError::invalid("file", format!("upload failed or too large: {e}"))),
        };
        match field.name().unwrap_or("") {
            "ownerType" => owner_type = field.text().await.unwrap_or_default(),
            "ownerId" => owner_id = field.text().await.unwrap_or_default(),
            "file" => {
                let name = field.file_name().map(str::to_string);
                let mime = field.content_type().map(str::to_string);
                match field.bytes().await {
                    Ok(b) => file = Some((b, name, mime)),
                    Err(e) => {
                        return error_response(&CoreError::invalid("file", format!("upload failed or too large: {e}")));
                    }
                }
            }
            _ => {}
        }
    }
    let Some((bytes, name, mime)) = file else {
        return error_response(&CoreError::invalid("file", "No file was sent"));
    };
    if bytes.len() > state.max_upload_bytes {
        return error_response(&CoreError::invalid("file", "File is too large"));
    }
    let app = &state.app;
    match hearth_core::attachments::create(
        &app.pool,
        &app.blobs_for(&v.actor.household_id),
        &v.actor,
        &owner_type,
        &owner_id,
        &bytes,
        mime.as_deref(),
        name.as_deref(),
    )
    .await
    {
        Ok(a) => axum::Json(a).into_response(),
        Err(e) => error_response(&e),
    }
}

/// `GET /api/attachment/{id}` -> the file bytes (same authorization as listing).
async fn download(State(state): State<ServerState>, Path(id): Path<String>, headers: HeaderMap) -> Response {
    let v = match require_session(&state, &headers, false).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let a = match hearth_core::attachments::get(&state.app.pool, &v.actor, &id).await {
        Ok(a) => a,
        Err(e) => return error_response(&e),
    };
    match state.app.blobs_for(&a.household_id).get(&a.blob_hash) {
        Ok(bytes) => ([(header::CONTENT_TYPE, a.mime), (header::CACHE_CONTROL, "private, max-age=3600".into())], bytes)
            .into_response(),
        Err(e) => error_response(&e),
    }
}

/// `GET /ics/{token}.ics`: a read-only calendar feed. The token is the only credential, so
/// calendar apps on the LAN (household mode) can subscribe without signing in.
async fn ics(State(state): State<ServerState>, Path(file): Path<String>) -> Response {
    let Some(token) = file.strip_suffix(".ics") else { return StatusCode::NOT_FOUND.into_response() };
    match hearth_core::calendar::ics::render(&state.app.pool, token).await {
        Ok(Some(body)) => (
            [
                (header::CONTENT_TYPE, "text/calendar; charset=utf-8".to_string()),
                (header::CACHE_CONTROL, "private, max-age=300".to_string()),
            ],
            body,
        )
            .into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(e) => error_response(&e),
    }
}

async fn healthz() -> axum::Json<Value> {
    axum::Json(serde_json::json!({ "ok": true, "version": env!("CARGO_PKG_VERSION") }))
}

/// Locate the built web UI: `HEARTH_WEB_DIR`, else `web/dist` next to the workspace.
pub fn default_web_dir() -> Option<PathBuf> {
    if let Ok(d) = std::env::var("HEARTH_WEB_DIR") {
        return Some(PathBuf::from(d));
    }
    let candidates = [PathBuf::from("web/dist"), PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../web/dist")];
    candidates.into_iter().find(|p| p.join("index.html").exists())
}

/// `/community` pages: refused outright for student sessions (403), the app shell otherwise.
async fn community_page(State(state): State<ServerState>, headers: HeaderMap) -> Response {
    if session_from_headers(&state.app, &headers).await.is_some_and(|v| v.actor.is_student()) {
        return (
            StatusCode::FORBIDDEN,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            "<!doctype html><title>Not for students</title><p>The community is for parents.</p>",
        )
            .into_response();
    }
    match state.web_dir.as_ref().map(|d| std::fs::read_to_string(d.join("index.html"))) {
        Some(Ok(html)) => ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], html).into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

/// The full router: `/api/*`, `POST /mcp` for AI apps (behind its own Origin and bearer guard,
/// ADR-109), then static files with an SPA fallback to `index.html`.
pub fn router(state: ServerState) -> Router {
    let web_dir = state.web_dir.clone();
    let mcp = hearth_mcp::http::router(state.app.clone(), state.registry.clone());
    let limit = state.max_upload_bytes + 64 * 1024;
    let mut r = Router::new()
        .route("/api/upload", post(upload).layer(DefaultBodyLimit::max(limit)))
        .route("/api/attachment/{id}", get(download))
        .route(
            "/api/import.preview",
            post(|s, h, b| api(s, Path("import.preview".to_string()), h, b)).layer(DefaultBodyLimit::max(IMPORT_LIMIT)),
        )
        .route(
            "/api/import.apply",
            post(|s, h, b| api(s, Path("import.apply".to_string()), h, b)).layer(DefaultBodyLimit::max(IMPORT_LIMIT)),
        )
        .route(
            "/api/ai.run",
            post(|s, h, b| api(s, Path("ai.run".to_string()), h, b)).layer(DefaultBodyLimit::max(AI_RUN_LIMIT)),
        )
        .route("/api/{command}", post(api))
        .route("/ics/{file}", get(ics))
        .route("/healthz", get(healthz))
        .route("/community", get(community_page))
        .route("/community/", get(community_page))
        .route("/community/{*rest}", get(community_page));
    for cmd in SPEECH_COMMANDS {
        let name = cmd.to_string();
        r = r.route(
            &format!("/api/{cmd}"),
            post(move |s, h, b| api(s, Path(name.clone()), h, b)).layer(DefaultBodyLimit::max(SPEECH_LIMIT)),
        );
    }
    if let Some(dir) = web_dir {
        let index = dir.join("index.html");
        let serve = tower_http::services::ServeDir::new(&dir).fallback(tower_http::services::ServeFile::new(index));
        r = r.fallback_service(serve);
    }
    // Explicit routes win over the SPA fallback, so `/mcp` never serves `index.html`.
    r.with_state(state).merge(mcp)
}

/// A running server; dropping it does not stop it, call [`Handle::stop`].
pub struct Handle {
    pub addr: std::net::SocketAddr,
    shutdown: Option<tokio::sync::oneshot::Sender<()>>,
    task: tokio::task::JoinHandle<()>,
}

impl Handle {
    /// `http://<addr>`.
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Stop accepting connections and wait for the server task to finish.
    pub async fn stop(mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        let _ = self.task.await;
    }
}

/// Start the server for `app` on `config.server.bind:port` (port 0 picks a free port).
pub async fn start(app: Arc<App>) -> hearth_core::CoreResult<Handle> {
    let addr = format!("{}:{}", app.config.server.bind, app.config.server.port);
    let mut state = ServerState::new(app);
    state.web_dir = default_web_dir();
    start_with(state, &addr).await
}

pub async fn start_with(state: ServerState, addr: &str) -> hearth_core::CoreResult<Handle> {
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| CoreError::Unavailable(format!("could not listen on {addr}: {e}")))?;
    let addr = listener.local_addr().map_err(CoreError::internal)?;
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let router = router(state);
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                let _ = rx.await;
            })
            .await;
    });
    Ok(Handle { addr, shutdown: Some(tx), task })
}

#[cfg(test)]
mod tests;
