//! hearth-server: the Axum HTTP server. Embeddable (desktop household mode) and a binary.

use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use hearth_api::commands::auth::{LOGOUT_KEY, SESSION_KEY};
use hearth_api::{App, Ctx, Registry};
use hearth_core::CoreError;
use hearth_core::auth::session;
use serde_json::Value;

pub const SESSION_COOKIE: &str = "hearth_session";

/// Commands callable without a CSRF token (they run before a session exists).
pub const CSRF_EXEMPT: [&str; 4] = ["auth.status", "auth.setupGuardian", "auth.login", "auth.loginStudentPin"];

#[derive(Clone)]
pub struct ServerState {
    pub app: Arc<App>,
    pub registry: Arc<Registry>,
    /// Add `Secure` to cookies (when served over HTTPS).
    pub secure_cookies: bool,
    /// Built web UI (`web/dist`); `None` serves the API only.
    pub web_dir: Option<PathBuf>,
}

impl ServerState {
    pub fn new(app: Arc<App>) -> Self {
        Self { app, registry: Arc::new(hearth_api::registry()), secure_cookies: false, web_dir: None }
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
    let ctx = Ctx {
        app: state.app.clone(),
        actor: validated.as_ref().map(|v| v.actor.clone()),
        session_id: validated.as_ref().map(|v| v.session.id.clone()),
    };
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

/// Locate the built web UI: `HEARTH_WEB_DIR`, else `web/dist` next to the workspace.
pub fn default_web_dir() -> Option<PathBuf> {
    if let Ok(d) = std::env::var("HEARTH_WEB_DIR") {
        return Some(PathBuf::from(d));
    }
    let candidates = [PathBuf::from("web/dist"), PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../web/dist")];
    candidates.into_iter().find(|p| p.join("index.html").exists())
}

/// The full router: `/api/*`, then static files with an SPA fallback to `index.html`.
pub fn router(state: ServerState) -> Router {
    let web_dir = state.web_dir.clone();
    let mut r = Router::new().route("/api/{command}", post(api));
    if let Some(dir) = web_dir {
        let index = dir.join("index.html");
        let serve = tower_http::services::ServeDir::new(&dir).fallback(tower_http::services::ServeFile::new(index));
        r = r.fallback_service(serve);
    }
    r.with_state(state)
}

#[cfg(test)]
mod tests;
