//! `POST /mcp`: Hearth's Streamable HTTP endpoint for AI apps on the network (S310, ADR-109).
//!
//! A guard runs before the MCP SDK sees anything:
//! 1. a request carrying an `Origin` header that is not in `[mcp] allowed_origins` gets 403, before
//!    any authentication (a web page can never drive the endpoint);
//! 2. no `Authorization: Bearer <token>` gets 401 with a `WWW-Authenticate` challenge;
//! 3. the token must authenticate as an HTTP connection (`hm1_…`), checked on every request, or
//!    the answer is 401 `invalid_token` (a refused known connection is in the AI log);
//! 4. with hosted sign-in configured (`[mcp.oauth]`, S311, ADR-110), any other token is an OAuth
//!    access token, checked by introspection ([`OAuth::verify`]); a valid token whose login is not
//!    a guardian gets 403;
//!    An access token is introspected or verified as an RFC 9068 JWT, as `[mcp.oauth] mode` says
//!    (ADR-163);
//! 5. an `MCP-Protocol-Version` header naming a version Hearth does not speak (such as 2025-06-18)
//!    gets 400, except on `initialize` (docs/MCP_CONFORMANCE.md);
//! 6. a signed-in app whose token lacks the scope a `tools/call` or `resources/read` needs gets
//!    403 with `WWW-Authenticate: Bearer error="insufficient_scope", scope=…, resource_metadata=…`,
//!    so it can ask the guardian for more (step-up, ADR-163). Connection tokens and stdio keep the
//!    tool error, since signing in again can't change them.
//!
//! Cookies are never read: a guardian's signed-in browser session is not an MCP credential. The
//! SDK then serves the request statelessly (no sessions), answering in JSON.
//!
//! `/.well-known/oauth-protected-resource` and `…/mcp` (RFC 9728) sit outside the guard: the
//! metadata when sign-in is configured, else a 404 JSON answer (never the web app).

use std::sync::Arc;

use axum::Router;
use axum::extract::{Request, State};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use hearth_api::{App, Registry};
use hearth_core::CoreError;
use hearth_core::config::Mcp;
use hearth_core::mcp::connections::{AuthFailure, OAUTH_MAX_SCOPE, TOKEN_PREFIX};
use hearth_core::mcp::log::log_login_refusal;
use hearth_core::mcp::log_denial;
use http::{HeaderMap, HeaderValue, StatusCode, header};
use serde_json::json;

use crate::oauth::{OAuth, OAuthFailure, SCOPES};
use crate::surface::{Caller, McpSurface, Transport};
use crate::{RegistrySurface, RmcpServer};

/// The challenge sent with every 401 (RFC 6750).
const CHALLENGE: &str = r#"Bearer realm="Hearth""#;
const CHALLENGE_INVALID: &str = r#"Bearer realm="Hearth", error="invalid_token""#;

/// The `/mcp` route for `app`, behind the Origin and bearer guard, and the protected-resource
/// metadata routes outside it. A `Router<()>`: merge it into a router that already has its state.
pub fn router(app: Arc<App>, registry: Arc<Registry>) -> Router {
    let oauth = OAuth::from_config(&app.config).map(Arc::new);
    let cfg = &app.config.mcp;
    let origins: Vec<AllowedOrigin> = Mcp::list(&cfg.allowed_origins)
        .iter()
        .filter_map(|entry| {
            let parsed = AllowedOrigin::parse(entry);
            if parsed.is_none() {
                // Fail closed: an entry Hearth can't read allows nothing.
                tracing::warn!(
                    entry = entry.as_str(),
                    "[mcp] allowed_origins: ignoring an entry without a scheme and host"
                );
            }
            parsed
        })
        .collect();
    let hosts = Mcp::list(&cfg.allowed_hosts);
    let surface = RegistrySurface::new(app.clone(), registry);
    let mcp = RmcpServer::http_service(surface.clone(), origins.iter().map(AllowedOrigin::to_rmcp).collect(), hosts);
    let g = Guard { app, surface, origins: Arc::new(origins), oauth: oauth.clone() };
    let well_known = Router::new()
        .route("/.well-known/oauth-protected-resource", get(protected_resource))
        .route("/.well-known/oauth-protected-resource/mcp", get(protected_resource))
        .with_state(oauth);
    // `route_layer` guards only `/mcp`; the metadata is merged after it, outside the guard.
    Router::new().route("/mcp", mcp).route_layer(middleware::from_fn_with_state(g, guard)).merge(well_known)
}

/// RFC 9728 metadata, or 404 JSON while sign-in is off.
async fn protected_resource(State(oauth): State<Option<Arc<OAuth>>>) -> Response {
    match oauth {
        Some(o) => axum::Json(o.metadata()).into_response(),
        None => {
            let body = json!({ "error": {
                "code": "not_found",
                "message": "Sign-in for AI apps is not set up on this Hearth",
                "details": {},
            } });
            (StatusCode::NOT_FOUND, axum::Json(body)).into_response()
        }
    }
}

#[derive(Clone)]
struct Guard {
    app: Arc<App>,
    surface: RegistrySurface,
    origins: Arc<Vec<AllowedOrigin>>,
    oauth: Option<Arc<OAuth>>,
}

impl Guard {
    /// The 401 challenge: with sign-in on, it points at the protected-resource metadata.
    fn challenge(&self, error: Option<&str>) -> HeaderValue {
        match (&self.oauth, error) {
            (Some(o), e) => o.challenge(e),
            (None, None) => HeaderValue::from_static(CHALLENGE),
            (None, Some(_)) => HeaderValue::from_static(CHALLENGE_INVALID),
        }
    }
}

async fn guard(State(g): State<Guard>, req: Request, next: Next) -> Response {
    if let Some(origin) = req.headers().get(header::ORIGIN)
        && !origin_allowed(&g.origins, origin)
    {
        let e = CoreError::forbidden("This website may not use Hearth's MCP endpoint");
        return (StatusCode::FORBIDDEN, axum::Json(e.to_json())).into_response();
    }
    let Some(token) = bearer(req.headers()).map(str::to_owned) else {
        let message = if g.oauth.is_some() {
            "Sign in to Hearth from this app"
        } else {
            "Connect with the token Hearth gave this app"
        };
        return unauthorized(g.challenge(None), message);
    };
    let caller = match &g.oauth {
        // Sign-in is configured and this is not a Hearth connection token: an OAuth access token.
        Some(oauth) if !token.starts_with(TOKEN_PREFIX) => {
            match oauth.verify(&g.app.pool, &token, hearth_core::time::now_utc()).await {
                Ok(caller) => caller,
                Err(OAuthFailure::Invalid) => {
                    return unauthorized(g.challenge(Some("invalid_token")), "This sign-in is not valid for Hearth");
                }
                Err(OAuthFailure::Revoked { household_id, id }) => {
                    // The guardian revoked this app: the refusal is in the AI log (ADR-107).
                    if let Err(e) = log_denial(&g.app.pool, &AuthFailure::Revoked { household_id, id }).await {
                        tracing::warn!("MCP: could not log a refused sign-in: {e}");
                    }
                    return unauthorized(g.challenge(Some("invalid_token")), "A guardian revoked this app's access");
                }
                Err(OAuthFailure::NotGuardian { user }) => {
                    // A student or co-teacher tried to connect an app: the guardians see it (gate 23).
                    if let Some((household_id, user_id)) = user
                        && let Err(e) = log_login_refusal(&g.app.pool, &household_id, &user_id).await
                    {
                        tracing::warn!("MCP: could not log a refused sign-in: {e}");
                    }
                    let e = CoreError::forbidden("This sign-in isn't a Hearth guardian");
                    return (StatusCode::FORBIDDEN, axum::Json(e.to_json())).into_response();
                }
                Err(OAuthFailure::Internal(detail)) => {
                    tracing::warn!("MCP sign-in: {detail}");
                    let e = CoreError::internal("sign-in check failed");
                    return (StatusCode::INTERNAL_SERVER_ERROR, axum::Json(e.to_json())).into_response();
                }
            }
        }
        // A Hearth connection token, or sign-in is off: the connection checks (ADR-109).
        _ => match g.surface.authenticate(&token, Transport::Http).await {
            Ok(caller) => caller,
            Err(_) => {
                return unauthorized(g.challenge(Some("invalid_token")), "This connection was revoked or expired");
            }
        },
    };
    let req = match old_protocol_version(req).await {
        Ok(req) => req,
        Err(version) => {
            let text = format!("Bad Request: Unsupported MCP-Protocol-Version: {version}");
            return (StatusCode::BAD_REQUEST, text).into_response();
        }
    };
    let mut req = match &g.oauth {
        Some(oauth) if caller.transport == Transport::Oauth && caller.scope < OAUTH_MAX_SCOPE => {
            match step_up(&g, oauth, &caller, req).await {
                Ok(req) => req,
                Err(refused) => return *refused,
            }
        }
        _ => req,
    };
    req.extensions_mut().insert(caller);
    next.run(req).await
}

/// The most of a request body read to see whether a signed-in app's call needs more scope. Only
/// apps below [`OAUTH_MAX_SCOPE`] are read, and their calls are small.
const STEP_UP_BODY_LIMIT: usize = 1024 * 1024;

/// A signed-in app's `tools/call` or `resources/read` that needs a scope its token lacks gets 403
/// with an `insufficient_scope` challenge naming every scope it needs (MCP authorization, "Scope
/// challenge handling"), and is logged `denied_scope` like the tool error stdio gets. A need above
/// what sign-in can grant ([`OAUTH_MAX_SCOPE`]) is left to the handler's tool error: asking again
/// could never get it.
async fn step_up(g: &Guard, oauth: &OAuth, caller: &Caller, req: Request) -> Result<Request, Box<Response>> {
    let (parts, body) = req.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, STEP_UP_BODY_LIMIT).await else {
        let body = json!({ "error": { "code": "invalid", "message": "This request is too large", "details": {} } });
        return Err(Box::new((StatusCode::PAYLOAD_TOO_LARGE, axum::Json(body)).into_response()));
    };
    let needed = serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()
        .and_then(|v| g.surface.scope_needed(caller, &v))
        .filter(|n| n.scope <= OAUTH_MAX_SCOPE);
    let Some(needed) = needed else {
        return Ok(Request::from_parts(parts, axum::body::Body::from(bytes)));
    };
    let (what, scope) = (&needed.shown, needed.scope);
    // The request is refused either way; a log row that can't be written goes to the server log.
    if let Err(e) = g.surface.log_denied_scope(caller, &needed.log_key, needed.class).await {
        tracing::warn!("MCP: could not log a refused call: {e:?}");
    }
    let wanted = SCOPES.iter().find(|(_, s)| *s == scope).map_or("", |(name, _)| *name);
    let body = json!({ "error": {
        "code": "forbidden",
        "message": format!("This app's access doesn't include {what}. Sign in again and allow {wanted}."),
        "details": { "requiredScope": wanted },
    } });
    let challenge = [(header::WWW_AUTHENTICATE, oauth.scope_challenge(scope))];
    Err(Box::new((StatusCode::FORBIDDEN, challenge, axum::Json(body)).into_response()))
}

/// The most of a request body read to find its method when the `MCP-Protocol-Version` header
/// names an older version (only `initialize` is let through, and it is small).
const OLD_VERSION_BODY_LIMIT: usize = 64 * 1024;

/// An `MCP-Protocol-Version` header naming a version Hearth does not speak gets 400, as the
/// Streamable HTTP transport requires ("unsupported MCP-Protocol-Version"). `initialize` is let
/// through, since its header only repeats the version the client asks for and Hearth answers with
/// 2025-11-25 (ADR-103). Requests without the header, or with a supported version, are untouched
/// and their body is not read here. The refused version is the `Err`.
async fn old_protocol_version(req: Request) -> Result<Request, String> {
    let Some(version) = req
        .headers()
        .get("mcp-protocol-version")
        .and_then(|v| v.to_str().ok())
        .filter(|v| crate::rmcp_adapter::header_version_unsupported(v))
        .map(str::to_owned)
    else {
        return Ok(req);
    };
    let (parts, body) = req.into_parts();
    let bytes = axum::body::to_bytes(body, OLD_VERSION_BODY_LIMIT).await.map_err(|_| version.clone())?;
    let method = serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()
        .and_then(|v| v.get("method").and_then(|m| m.as_str()).map(str::to_owned));
    if method.as_deref() != Some("initialize") {
        return Err(version);
    }
    Ok(Request::from_parts(parts, axum::body::Body::from(bytes)))
}

fn unauthorized(challenge: HeaderValue, message: &str) -> Response {
    let body = json!({ "error": { "code": "unauthenticated", "message": message, "details": {} } });
    (StatusCode::UNAUTHORIZED, [(header::WWW_AUTHENTICATE, challenge)], axum::Json(body)).into_response()
}

/// The token of an `Authorization: Bearer <token>` header (the scheme is case-insensitive).
fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?.trim();
    let (scheme, token) = value.split_once(' ')?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty()).then_some(token)
}

/// An Origin as `(scheme, host, port)` (RFC 6454). Hosts are lower-cased without IPv6 brackets,
/// the way the SDK compares them.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Origin {
    scheme: String,
    host: String,
    port: Option<u16>,
}

impl Origin {
    fn parse(value: &str) -> Option<Self> {
        let uri = http::Uri::try_from(value.trim()).ok()?;
        let scheme = uri.scheme_str()?.to_ascii_lowercase();
        let authority = uri.authority()?;
        let host = authority.host().trim_matches(['[', ']']).to_ascii_lowercase();
        (!host.is_empty()).then_some(Self { scheme, host, port: authority.port_u16() })
    }

    /// The port in use: the explicit one, else the scheme's default.
    fn effective_port(&self) -> Option<u16> {
        self.port.or(match self.scheme.as_str() {
            "http" => Some(80),
            "https" => Some(443),
            _ => None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AllowedPort {
    /// `:*`
    Any,
    /// An explicit port, or the scheme's default when the entry names none.
    Exact(u16),
    /// A scheme with no default port and no port given: only an Origin without a port matches.
    Absent,
}

/// One `[mcp] allowed_origins` entry. An entry without a port means the scheme's default port
/// (`https://a.example` is `https://a.example:443`), and the SDK is given it in that form, so the
/// guard and the SDK agree.
#[derive(Debug, Clone, PartialEq, Eq)]
struct AllowedOrigin {
    scheme: String,
    host: String,
    port: AllowedPort,
}

impl AllowedOrigin {
    /// `None` for an entry without a scheme and host (`app.example.com`, `null`).
    fn parse(entry: &str) -> Option<Self> {
        let entry = entry.trim();
        if let Some(base) = entry.strip_suffix(":*") {
            let o = Origin::parse(base).filter(|o| o.port.is_none())?;
            return Some(Self { scheme: o.scheme, host: o.host, port: AllowedPort::Any });
        }
        let o = Origin::parse(entry)?;
        let port = o.effective_port().map_or(AllowedPort::Absent, AllowedPort::Exact);
        Some(Self { scheme: o.scheme, host: o.host, port })
    }

    fn matches(&self, o: &Origin) -> bool {
        self.scheme == o.scheme
            && self.host == o.host
            && match self.port {
                AllowedPort::Any => true,
                AllowedPort::Exact(p) => o.effective_port() == Some(p),
                AllowedPort::Absent => o.port.is_none(),
            }
    }

    /// The entry as the SDK reads it.
    fn to_rmcp(&self) -> String {
        let host = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        match self.port {
            AllowedPort::Any => format!("{}://{host}:*", self.scheme),
            AllowedPort::Exact(p) => format!("{}://{host}:{p}", self.scheme),
            AllowedPort::Absent => format!("{}://{host}", self.scheme),
        }
    }
}

/// Whether a request's `Origin` header names an allowed origin. An unreadable header, `null`, or
/// an empty list: not allowed.
fn origin_allowed(list: &[AllowedOrigin], origin: &HeaderValue) -> bool {
    let Some(o) = origin.to_str().ok().and_then(Origin::parse) else { return false };
    list.iter().any(|a| a.matches(&o))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed(entries: &[&str], origin: &str) -> bool {
        let list: Vec<AllowedOrigin> = entries.iter().filter_map(|e| AllowedOrigin::parse(e)).collect();
        origin_allowed(&list, &HeaderValue::from_str(origin).unwrap())
    }

    #[test]
    fn origins_match_scheme_host_and_port() {
        assert!(!allowed(&[], "https://app.example.com"), "an empty list allows no Origin");
        assert!(allowed(&["https://app.example.com"], "https://app.example.com"));
        assert!(allowed(&["https://app.example.com"], "https://APP.example.com:443"), "default port, any case");
        assert!(!allowed(&["https://app.example.com"], "https://app.example.com:8443"), "no port = the default");
        assert!(!allowed(&["https://app.example.com"], "http://app.example.com"), "scheme matters");
        assert!(!allowed(&["https://app.example.com"], "https://evil.example"));
        assert!(!allowed(&["https://app.example.com"], "https://app.example.com.evil.example"));
        assert!(allowed(&["http://localhost:*"], "http://localhost:5173"));
        assert!(allowed(&["http://localhost:*"], "http://localhost"));
        assert!(allowed(&["http://127.0.0.1:8737"], "http://127.0.0.1:8737"));
        assert!(!allowed(&["http://127.0.0.1:8737"], "http://127.0.0.1:8738"));
        assert!(allowed(&["http://[::1]:*"], "http://[::1]:9000"));
        assert!(!allowed(&["https://app.example.com"], "null"));
        assert!(!allowed(&["https://app.example.com"], "garbage"));
    }

    #[test]
    fn entries_without_a_scheme_are_rejected() {
        assert_eq!(AllowedOrigin::parse("app.example.com"), None);
        assert_eq!(AllowedOrigin::parse("null"), None);
        assert_eq!(AllowedOrigin::parse(""), None);
        assert_eq!(AllowedOrigin::parse("https://a.example:8443:*"), None);
    }

    #[test]
    fn the_sdk_gets_the_same_list_with_ports_filled_in() {
        let rmcp = |e: &str| AllowedOrigin::parse(e).unwrap().to_rmcp();
        assert_eq!(rmcp("https://App.example.com"), "https://app.example.com:443");
        assert_eq!(rmcp("http://localhost:*"), "http://localhost:*");
        assert_eq!(rmcp("http://192.168.1.20:8737"), "http://192.168.1.20:8737");
        assert_eq!(rmcp("http://[::1]:*"), "http://[::1]:*");
    }

    #[test]
    fn bearer_tokens_are_read_from_the_authorization_header() {
        let h = |v: &str| HeaderMap::from_iter([(header::AUTHORIZATION, HeaderValue::from_str(v).unwrap())]);
        assert_eq!(bearer(&h("Bearer hm1_abc")), Some("hm1_abc"));
        assert_eq!(bearer(&h("bearer  hm1_abc ")), Some("hm1_abc"));
        assert_eq!(bearer(&h("Basic dXNlcjpwYXNz")), None);
        assert_eq!(bearer(&h("Bearer ")), None);
        assert_eq!(bearer(&h("hm1_abc")), None);
        assert_eq!(bearer(&HeaderMap::new()), None);
    }
}
