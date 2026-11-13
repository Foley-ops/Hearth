//! Hosted sign-in for AI apps (S311, ADR-110): OAuth 2.1 as the MCP authorization spec describes
//! it, with Hearth as the **protected resource** only.
//!
//! - The authorization server is the operator's (configured in `[mcp.oauth]`; off while `issuer` is
//!   empty). Hearth runs no authorization-server code.
//! - Hearth publishes RFC 9728 protected-resource metadata at
//!   `/.well-known/oauth-protected-resource[/mcp]`, and a 401 names it in `WWW-Authenticate`, so an
//!   app can find the authorization server and sign in.
//! - Each access token is checked by RFC 7662 introspection: it must be active, from the configured
//!   issuer, meant for this Hearth (RFC 8707 audience), unexpired, issued to a client, and carry a
//!   `hearth:*` scope. The introspection answer is cached for 60 s by the token's hash; everything
//!   Hearth decides itself (guardian, revocation, scope, last used) runs on every request
//!   ([`connections::authorize_oauth_at`]).

use std::collections::HashMap;
use std::time::Duration;

use chrono::DateTime;
use hearth_core::config::{Config, McpOAuth};
use hearth_core::db::Pool;
use hearth_core::mcp::connections::{self, OAuthGrant, OAuthRefusal, hash_token};
use hearth_core::mcp::{Caller, Scope};
use hearth_core::time::UtcTime;
use http::HeaderValue;
use serde_json::{Map, Value, json};

/// How long an introspection answer is reused.
const CACHE_SECS: i64 = 60;
/// The most answers kept; past this the cache starts over (a bound, not a tuning knob).
const CACHE_MAX: usize = 10_000;
/// The largest introspection answer Hearth reads.
const MAX_ANSWER: usize = 64 * 1024;
/// The scopes Hearth understands, lowest first (AI_INTEGRATION §3.3).
pub const SCOPES: [(&str, Scope); 3] =
    [("hearth:read", Scope::Read), ("hearth:draft", Scope::Draft), ("hearth:admin", Scope::Admin)];

/// Why a signed-in request is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OAuthFailure {
    /// The token is not active, not for this Hearth, expired, carries no Hearth scope, or the
    /// authorization server could not be asked: 401 `invalid_token`.
    Invalid,
    /// The token is valid but its login is not a guardian: 403. `user` is `(household id, user
    /// id)` when the login is a Hearth student or co-teacher; that refusal is logged.
    NotGuardian { user: Option<(String, String)> },
    /// A guardian revoked this app since the token was issued: 401 `invalid_token`, and logged.
    Revoked { household_id: String, id: String },
    /// Hearth's own database failed.
    Internal(String),
}

/// An introspection answer and when it was fetched, by the token's hash.
type Cached = (UtcTime, Map<String, Value>);

/// Hosted sign-in, built from `[mcp.oauth]` and `[mcp] public_url`.
pub struct OAuth {
    cfg: McpOAuth,
    /// `<public_url>/mcp`, the protected resource.
    resource: String,
    /// Where the RFC 9728 metadata is.
    metadata_url: String,
    /// The audience a token must carry.
    audience: String,
    http: reqwest::Client,
    cache: tokio::sync::Mutex<HashMap<String, Cached>>,
}

/// Whether `url` names this machine (so the client may skip proxies and plain HTTP is allowed).
fn is_loopback(url: &str) -> bool {
    http::Uri::try_from(url)
        .ok()
        .and_then(|u| u.host().map(|h| h.trim_matches(['[', ']']).to_ascii_lowercase()))
        .is_some_and(|h| {
            h == "localhost" || h == "::1" || h.parse::<std::net::Ipv4Addr>().is_ok_and(|ip| ip.is_loopback())
        })
}

/// RFC 3986 unreserved characters pass; everything else is %-encoded
/// (`application/x-www-form-urlencoded`, RFC 6749 §2.3.1 for the client credentials).
fn form_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// What the connected-apps screen calls an app: the host of a URL client id (as with Client ID
/// Metadata Documents), else the client id itself.
fn app_name(client_id: &str) -> String {
    let host = http::Uri::try_from(client_id)
        .ok()
        .filter(|u| matches!(u.scheme_str(), Some("https" | "http")))
        .and_then(|u| u.host().map(str::to_string));
    host.unwrap_or_else(|| client_id.to_string())
}

/// An RFC 7519 NumericDate (seconds since the epoch; it may have a fraction), whole seconds.
fn numeric_date(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_f64().filter(|f| f.is_finite() && f.abs() < 1e15).map(|f| f.floor() as i64))
}

fn string<'a>(m: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    m.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

impl OAuth {
    /// Sign-in as configured, or `None` while it is off (`issuer` empty). A half-filled
    /// configuration (no introspection URL or public URL) also leaves it off, with a warning: off
    /// means every token that is not a Hearth connection token gets 401.
    pub fn from_config(c: &Config) -> Option<Self> {
        let cfg = c.mcp.oauth.clone();
        if cfg.issuer.trim().is_empty() {
            return None;
        }
        let public = c.mcp.public_url.trim().trim_end_matches('/');
        if public.is_empty() || cfg.introspection_url.trim().is_empty() {
            tracing::warn!("[mcp.oauth] needs [mcp] public_url and introspection_url; AI app sign-in stays off");
            return None;
        }
        let resource = format!("{public}/mcp");
        let metadata_url = format!("{public}/.well-known/oauth-protected-resource/mcp");
        if HeaderValue::from_str(&metadata_url).is_err() {
            tracing::warn!("[mcp] public_url can't go in a header; AI app sign-in stays off");
            return None;
        }
        let audience = match cfg.audience.trim() {
            "" => resource.clone(),
            a => a.to_string(),
        };
        // A token is never forwarded on a redirect, and loopback stays off any proxy (Critique C9).
        // Anywhere else, the token travels over HTTPS only.
        let b = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(5));
        let b = if is_loopback(&cfg.introspection_url) { b.no_proxy() } else { b.https_only(true) };
        let http = match b.build() {
            Ok(h) => h,
            Err(e) => {
                tracing::warn!("[mcp.oauth] HTTP client: {e}; AI app sign-in stays off");
                return None;
            }
        };
        Some(Self { cfg, resource, metadata_url, audience, http, cache: Default::default() })
    }

    /// The protected resource, `<public_url>/mcp`.
    pub fn resource(&self) -> &str {
        &self.resource
    }

    /// RFC 9728 protected-resource metadata.
    pub fn metadata(&self) -> Value {
        json!({
            "resource": self.resource,
            "authorization_servers": [self.cfg.issuer.trim()],
            "scopes_supported": SCOPES.iter().map(|(s, _)| *s).collect::<Vec<_>>(),
            "bearer_methods_supported": ["header"],
            "resource_name": "Hearth",
        })
    }

    /// The `WWW-Authenticate` value for a 401: where the metadata is, the scope to ask for, and
    /// optionally an RFC 6750 error code.
    pub fn challenge(&self, error: Option<&str>) -> HeaderValue {
        let mut v = format!(r#"Bearer resource_metadata="{}", scope="hearth:read""#, self.metadata_url);
        if let Some(e) = error {
            v.push_str(&format!(r#", error="{e}""#));
        }
        // `from_config` checked the URL can go in a header; the rest is fixed text.
        HeaderValue::from_str(&v).unwrap_or_else(|_| HeaderValue::from_static("Bearer"))
    }

    /// Check an access token at `now` and find the app's [`Caller`].
    pub async fn verify(&self, pool: &Pool, token: &str, now: UtcTime) -> Result<Caller, OAuthFailure> {
        let answer = self.introspect_cached(token, now).await?;
        let grant = self.grant(&answer, now).ok_or(OAuthFailure::Invalid)?;
        connections::authorize_oauth_at(pool, &grant, now).await.map_err(|r| match r {
            OAuthRefusal::NotGuardian { user } => OAuthFailure::NotGuardian { user },
            OAuthRefusal::Revoked { household_id, id } => OAuthFailure::Revoked { household_id, id },
            OAuthRefusal::Internal(e) => OAuthFailure::Internal(e),
        })
    }

    /// The introspection answer for `token`: from the cache when under 60 s old, else from the
    /// authorization server. Only active answers are cached.
    async fn introspect_cached(&self, token: &str, now: UtcTime) -> Result<Map<String, Value>, OAuthFailure> {
        let key = hash_token(token);
        let fresh = |at: &UtcTime| (now - *at).num_seconds() < CACHE_SECS && *at <= now;
        if let Some((at, answer)) = self.cache.lock().await.get(&key)
            && fresh(at)
        {
            return Ok(answer.clone());
        }
        let answer = self.introspect(token).await.ok_or(OAuthFailure::Invalid)?;
        if answer.get("active") == Some(&Value::Bool(true)) {
            let mut cache = self.cache.lock().await;
            cache.retain(|_, (at, _)| fresh(at));
            if cache.len() >= CACHE_MAX {
                cache.clear();
            }
            cache.insert(key, (now, answer.clone()));
        }
        Ok(answer)
    }

    /// RFC 7662: POST the token with Hearth's client credentials. `None` when the server can't be
    /// reached or answers anything but a JSON object. Never logs the token.
    async fn introspect(&self, token: &str) -> Option<Map<String, Value>> {
        let body = format!("token={}&token_type_hint=access_token", form_encode(token));
        let r = self
            .http
            .post(self.cfg.introspection_url.trim())
            .basic_auth(form_encode(&self.cfg.client_id), Some(form_encode(&self.cfg.client_secret)))
            .header(http::header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(http::header::ACCEPT, "application/json")
            .body(body)
            .send()
            .await;
        let r = match r {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                tracing::warn!(status = r.status().as_u16(), "MCP sign-in: token introspection refused");
                return None;
            }
            Err(e) => {
                tracing::warn!("MCP sign-in: token introspection failed: {}", e.without_url());
                return None;
            }
        };
        let bytes = r.bytes().await.ok().filter(|b| b.len() <= MAX_ANSWER)?;
        match serde_json::from_slice(&bytes) {
            Ok(Value::Object(m)) => Some(m),
            _ => {
                tracing::warn!("MCP sign-in: token introspection answered something other than a JSON object");
                None
            }
        }
    }

    /// The token's grant, if the answer meets every requirement at `now`.
    fn grant(&self, a: &Map<String, Value>, now: UtcTime) -> Option<OAuthGrant> {
        if a.get("active") != Some(&Value::Bool(true)) {
            return None;
        }
        if let Some(iss) = a.get("iss")
            && iss.as_str().map(|s| s.trim_end_matches('/')) != Some(self.cfg.issuer.trim().trim_end_matches('/'))
        {
            return None;
        }
        // RFC 8707: the token must be meant for this Hearth.
        let for_us = match a.get("aud")? {
            Value::String(s) => *s == self.audience,
            Value::Array(list) => list.iter().any(|v| v.as_str() == Some(self.audience.as_str())),
            _ => false,
        };
        if !for_us || numeric_date(a.get("exp")?)? <= now.timestamp() {
            return None;
        }
        let client_id = string(a, "client_id")?;
        let login = match self.cfg.login_claim.trim() {
            "" => string(a, "username").or_else(|| string(a, "sub")),
            claim => string(a, claim),
        }?;
        let scope = string(a, "scope")?
            .split_ascii_whitespace()
            .filter_map(|s| SCOPES.iter().find(|(name, _)| *name == s).map(|(_, scope)| *scope))
            .max()?;
        let issued_at = match a.get("iat") {
            None | Some(Value::Null) => None,
            Some(v) => Some(DateTime::from_timestamp(numeric_date(v)?, 0)?),
        };
        Some(OAuthGrant {
            login: login.to_string(),
            client_id: client_id.to_string(),
            app_name: app_name(client_id),
            scope,
            issued_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn oauth() -> OAuth {
        let mut c = Config::default();
        c.mcp.public_url = "https://hearth.example/".into();
        c.mcp.oauth.issuer = "https://as.example".into();
        c.mcp.oauth.introspection_url = "https://as.example/introspect".into();
        OAuth::from_config(&c).unwrap()
    }

    fn now() -> UtcTime {
        "2026-11-13T15:00:00Z".parse().unwrap()
    }

    fn answer(edit: impl FnOnce(&mut Map<String, Value>)) -> Map<String, Value> {
        let mut m = json!({
            "active": true, "iss": "https://as.example", "aud": ["https://hearth.example/mcp"],
            "exp": now().timestamp() + 600, "iat": now().timestamp() - 5,
            "client_id": "https://claude.example/app", "username": "nick", "sub": "u-1",
            "scope": "openid hearth:read hearth:draft",
        })
        .as_object()
        .unwrap()
        .clone();
        edit(&mut m);
        m
    }

    #[test]
    fn off_unless_fully_configured() {
        let mut c = Config::default();
        assert!(OAuth::from_config(&c).is_none(), "no issuer: off");
        c.mcp.oauth.issuer = "https://as.example".into();
        assert!(OAuth::from_config(&c).is_none(), "no introspection URL or public URL: off");
        c.mcp.oauth.introspection_url = "https://as.example/introspect".into();
        assert!(OAuth::from_config(&c).is_none(), "no public URL: off");
        c.mcp.public_url = "https://hearth.example".into();
        let o = OAuth::from_config(&c).unwrap();
        assert_eq!(o.resource(), "https://hearth.example/mcp");
        assert_eq!(o.audience, "https://hearth.example/mcp", "the audience defaults to the resource");
    }

    #[test]
    fn metadata_and_challenge() {
        let o = oauth();
        assert_eq!(
            o.metadata(),
            json!({
                "resource": "https://hearth.example/mcp",
                "authorization_servers": ["https://as.example"],
                "scopes_supported": ["hearth:read", "hearth:draft", "hearth:admin"],
                "bearer_methods_supported": ["header"],
                "resource_name": "Hearth",
            })
        );
        assert_eq!(
            o.challenge(None),
            r#"Bearer resource_metadata="https://hearth.example/.well-known/oauth-protected-resource/mcp", scope="hearth:read""#
        );
        assert!(o.challenge(Some("invalid_token")).to_str().unwrap().ends_with(r#", error="invalid_token""#));
    }

    #[test]
    fn a_good_answer_becomes_a_grant() {
        let g = oauth().grant(&answer(|_| {}), now()).unwrap();
        assert_eq!((g.login.as_str(), g.client_id.as_str()), ("nick", "https://claude.example/app"));
        assert_eq!(g.app_name, "claude.example");
        assert_eq!(g.scope, Scope::Draft, "the highest Hearth scope; others are ignored");
        assert_eq!(g.issued_at, Some(now() - chrono::Duration::seconds(5)));
        // `aud` may be one string; `iss` may be absent; `sub` stands in for `username`.
        let g = oauth()
            .grant(
                &answer(|m| {
                    m.insert("aud".into(), json!("https://hearth.example/mcp"));
                    m.remove("iss");
                    m.remove("username");
                    m.remove("iat");
                }),
                now(),
            )
            .unwrap();
        assert_eq!((g.login.as_str(), g.issued_at), ("u-1", None));
        // A NumericDate may carry a fraction (RFC 7519).
        let iat = now().timestamp() as f64 - 4.5;
        let g = oauth().grant(&answer(|m| _ = m.insert("iat".into(), json!(iat))), now()).unwrap();
        assert_eq!(g.issued_at, Some(now() - chrono::Duration::seconds(5)));
        assert_eq!(app_name("my-cli-app"), "my-cli-app");
    }

    #[test]
    fn answers_that_fail_a_requirement_are_refused() {
        let o = oauth();
        type Edit = Box<dyn Fn(&mut Map<String, Value>)>;
        let cases: Vec<(&str, Edit)> = vec![
            ("inactive", Box::new(|m| _ = m.insert("active".into(), json!(false)))),
            ("active as a string", Box::new(|m| _ = m.insert("active".into(), json!("true")))),
            ("another issuer", Box::new(|m| _ = m.insert("iss".into(), json!("https://evil.example")))),
            ("another audience", Box::new(|m| _ = m.insert("aud".into(), json!(["https://other.example/mcp"])))),
            ("no audience", Box::new(|m| _ = m.remove("aud"))),
            ("expired", Box::new(|m| _ = m.insert("exp".into(), json!(now().timestamp())))),
            ("no expiry", Box::new(|m| _ = m.remove("exp"))),
            ("an expiry that is not a date", Box::new(|m| _ = m.insert("exp".into(), json!("tomorrow")))),
            ("no client", Box::new(|m| _ = m.remove("client_id"))),
            ("no Hearth scope", Box::new(|m| _ = m.insert("scope".into(), json!("openid profile")))),
            ("no scope", Box::new(|m| _ = m.remove("scope"))),
            (
                "no login",
                Box::new(|m| {
                    m.remove("username");
                    m.remove("sub");
                }),
            ),
            ("a bad iat", Box::new(|m| _ = m.insert("iat".into(), json!("yesterday")))),
        ];
        for (what, edit) in cases {
            assert!(o.grant(&answer(|m| edit(m)), now()).is_none(), "{what}");
        }
    }

    #[test]
    fn a_configured_login_claim_is_the_only_one_read() {
        let mut c = Config::default();
        c.mcp.public_url = "https://hearth.example".into();
        c.mcp.oauth.issuer = "https://as.example".into();
        c.mcp.oauth.introspection_url = "https://as.example/introspect".into();
        c.mcp.oauth.login_claim = "preferred_username".into();
        let o = OAuth::from_config(&c).unwrap();
        assert!(o.grant(&answer(|_| {}), now()).is_none(), "username is not read");
        let g = o.grant(&answer(|m| _ = m.insert("preferred_username".into(), json!("sam"))), now()).unwrap();
        assert_eq!(g.login, "sam");
    }

    #[test]
    fn form_encoding_and_loopback() {
        assert_eq!(form_encode("a b+c/=~"), "a%20b%2Bc%2F%3D~");
        assert!(is_loopback("http://127.0.0.1:9000/introspect"));
        assert!(is_loopback("http://localhost/x"));
        assert!(is_loopback("http://[::1]:80/x"));
        assert!(!is_loopback("https://as.example/introspect"));
    }
}
