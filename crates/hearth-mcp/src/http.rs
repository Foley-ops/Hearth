//! `POST /mcp`: Hearth's Streamable HTTP endpoint for AI apps on the network (S310, ADR-109).
//!
//! A guard runs before the MCP SDK sees anything:
//! 1. a request carrying an `Origin` header that is not in `[mcp] allowed_origins` gets 403, before
//!    any authentication (a web page can never drive the endpoint);
//! 2. no `Authorization: Bearer <token>` gets 401 with a `WWW-Authenticate` challenge;
//! 3. the token must authenticate as an HTTP connection (`hm1_…`), checked on every request, or
//!    the answer is 401 `invalid_token` (a refused known connection is in the AI log).
//!
//! Cookies are never read: a guardian's signed-in browser session is not an MCP credential. The
//! SDK then serves the request statelessly (no sessions), answering in JSON.

use std::sync::Arc;

use axum::Router;
use axum::extract::{Request, State};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use hearth_api::{App, Registry};
use hearth_core::CoreError;
use hearth_core::config::Mcp;
use http::{HeaderMap, HeaderValue, StatusCode, header};
use serde_json::json;

use crate::surface::{McpSurface, Transport};
use crate::{RegistrySurface, RmcpServer};

/// The challenge sent with every 401 (RFC 6750).
const CHALLENGE: &str = r#"Bearer realm="Hearth""#;
const CHALLENGE_INVALID: &str = r#"Bearer realm="Hearth", error="invalid_token""#;

/// The `/mcp` route for `app`, behind the Origin and bearer guard. A `Router<()>`: merge it into a
/// router that already has its state.
pub fn router(app: Arc<App>, registry: Arc<Registry>) -> Router {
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
    let surface = RegistrySurface::new(app, registry);
    let mcp = RmcpServer::http_service(surface.clone(), origins.iter().map(AllowedOrigin::to_rmcp).collect(), hosts);
    let g = Guard { surface, origins: Arc::new(origins) };
    Router::new().route("/mcp", mcp).route_layer(middleware::from_fn_with_state(g, guard))
}

#[derive(Clone)]
struct Guard {
    surface: RegistrySurface,
    origins: Arc<Vec<AllowedOrigin>>,
}

async fn guard(State(g): State<Guard>, mut req: Request, next: Next) -> Response {
    if let Some(origin) = req.headers().get(header::ORIGIN)
        && !origin_allowed(&g.origins, origin)
    {
        let e = CoreError::forbidden("This website may not use Hearth's MCP endpoint");
        return (StatusCode::FORBIDDEN, axum::Json(e.to_json())).into_response();
    }
    let Some(token) = bearer(req.headers()).map(str::to_owned) else {
        return unauthorized(CHALLENGE, "Connect with the token Hearth gave this app");
    };
    match g.surface.authenticate(&token, Transport::Http).await {
        Ok(caller) => {
            req.extensions_mut().insert(caller);
            next.run(req).await
        }
        Err(_) => unauthorized(CHALLENGE_INVALID, "This connection was revoked or expired"),
    }
}

fn unauthorized(challenge: &'static str, message: &str) -> Response {
    let body = json!({ "error": { "code": "unauthenticated", "message": message, "details": {} } });
    (StatusCode::UNAUTHORIZED, [(header::WWW_AUTHENTICATE, HeaderValue::from_static(challenge))], axum::Json(body))
        .into_response()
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
