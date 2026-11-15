//! Hosted sign-in for AI apps (S311, ADR-110, ADR-163): OAuth 2.1 as the MCP authorization spec
//! describes it, with Hearth as the **protected resource** only.
//!
//! - The authorization server is the operator's (configured in `[mcp.oauth]`; off while `issuer` is
//!   empty). Hearth runs no authorization-server code.
//! - Hearth publishes RFC 9728 protected-resource metadata at
//!   `/.well-known/oauth-protected-resource[/mcp]`, and a 401 names it in `WWW-Authenticate`, so an
//!   app can find the authorization server and sign in.
//! - Each access token is checked by RFC 7662 introspection, or as an RFC 9068 JWT access token
//!   signed with a key from the authorization server's JWK Set, or (mode `both`) a JWT when its
//!   header says `at+jwt` and by introspection otherwise. Either way it must be from the configured
//!   issuer, meant for this Hearth (RFC 8707 audience), unexpired, issued to a client, and carry a
//!   `hearth:*` scope. An introspection answer is cached for 60 s by the token's hash, and the JWK
//!   Set for 5 minutes; everything Hearth decides itself (guardian, revocation, scope, last used)
//!   runs on every request ([`connections::authorize_oauth_at`]).
//! - A valid token that lacks the scope a call needs gets 403 with an `insufficient_scope`
//!   challenge ([`OAuth::scope_challenge`]), so the app can ask for more (step-up).

use std::collections::HashMap;
use std::time::Duration;

use chrono::DateTime;
use hearth_core::config::{Config, McpOAuth};
use hearth_core::db::Pool;
use hearth_core::mcp::connections::{self, OAuthGrant, OAuthRefusal, hash_token};
use hearth_core::mcp::{Caller, Scope};
use hearth_core::time::UtcTime;
use http::HeaderValue;
use jsonwebtoken::jwk::{AlgorithmParameters, EllipticCurve, Jwk, KeyAlgorithm, KeyOperations, PublicKeyUse};
use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use serde_json::{Map, Value, json};

/// How long an introspection answer is reused.
const CACHE_SECS: i64 = 60;
/// The most answers kept; past this the cache starts over (a bound, not a tuning knob).
const CACHE_MAX: usize = 10_000;
/// The largest introspection answer or JWK Set Hearth reads.
const MAX_ANSWER: usize = 64 * 1024;
/// How long a fetched JWK Set is used before it is fetched again.
const JWKS_TTL_SECS: i64 = 300;
/// The least time between two JWK Set fetches, so tokens that name unknown keys can't make Hearth
/// fetch it on every request.
const JWKS_MIN_REFETCH_SECS: i64 = 10;
/// The most keys read from a JWK Set.
const JWKS_MAX_KEYS: usize = 64;
/// The clock difference allowed on a JWT's `exp`, `nbf` and `iat`.
const LEEWAY_SECS: i64 = 30;
/// The signature algorithms a JWT access token may use. `none` and the HMAC algorithms are never
/// accepted: a resource server holds no shared secret, and accepting HS256 would let a token be
/// "signed" with the public key (algorithm confusion).
const JWT_ALGORITHMS: [Algorithm; 3] = [Algorithm::RS256, Algorithm::ES256, Algorithm::EdDSA];
/// The scopes Hearth understands, lowest first (AI_INTEGRATION §3.3).
pub const SCOPES: [(&str, Scope); 3] =
    [("hearth:read", Scope::Read), ("hearth:draft", Scope::Draft), ("hearth:admin", Scope::Admin)];

/// Why a signed-in request is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OAuthFailure {
    /// The token is not active, not for this Hearth, expired, carries no Hearth scope, has a bad
    /// signature, or the authorization server could not be asked: 401 `invalid_token`.
    Invalid,
    /// The token is valid but its login is not a guardian: 403. `user` is `(household id, user
    /// id)` when the login is a Hearth student or co-teacher; that refusal is logged.
    NotGuardian { user: Option<(String, String)> },
    /// A guardian revoked this app since the token was issued: 401 `invalid_token`, and logged.
    Revoked { household_id: String, id: String },
    /// Hearth's own database failed.
    Internal(String),
}

/// How access tokens are checked (`[mcp.oauth] mode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// RFC 7662 introspection of every token (the default).
    Introspection,
    /// RFC 9068 JWT access tokens only, verified with the JWK Set.
    Jwt,
    /// A token whose header says `at+jwt` is checked as a JWT; any other token by introspection.
    Both,
}

impl Mode {
    /// `None` for a value Hearth doesn't know (sign-in then stays off: fail closed).
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "introspection" => Some(Self::Introspection),
            "jwt" => Some(Self::Jwt),
            "both" => Some(Self::Both),
            _ => None,
        }
    }

    fn introspects(self) -> bool {
        self != Self::Jwt
    }

    fn reads_jwts(self) -> bool {
        self != Self::Introspection
    }
}

/// An introspection answer and when it was fetched, by the token's hash.
type Cached = (UtcTime, Map<String, Value>);

/// Hosted sign-in, built from `[mcp.oauth]` and `[mcp] public_url`.
pub struct OAuth {
    cfg: McpOAuth,
    mode: Mode,
    /// `<public_url>/mcp`, the protected resource.
    resource: String,
    /// Where the RFC 9728 metadata is.
    metadata_url: String,
    /// The audience a token must carry.
    audience: String,
    /// For introspection; `None` in mode `jwt`.
    introspection: Option<reqwest::Client>,
    cache: tokio::sync::Mutex<HashMap<String, Cached>>,
    /// The authorization server's keys; `None` in mode `introspection`.
    jwks: Option<Jwks>,
}

/// The authorization server's JWK Set (RFC 7517), fetched when first needed, kept for
/// [`JWKS_TTL_SECS`], and fetched again early when a token names a key it doesn't have (key
/// rotation), at most once every [`JWKS_MIN_REFETCH_SECS`].
struct Jwks {
    url: String,
    http: reqwest::Client,
    /// The keys and when they were fetched. Held only to read or change them, never during a
    /// fetch, so a token whose key Hearth has never waits on one.
    state: std::sync::Mutex<JwksState>,
    /// Held while fetching, so requests that arrive together make one fetch.
    fetching: tokio::sync::Mutex<()>,
}

#[derive(Default)]
struct JwksState {
    keys: Vec<Jwk>,
    /// When `keys` were fetched; `None` before the first fetch that worked.
    fetched_at: Option<UtcTime>,
    /// When a fetch was last tried, whether it worked or not.
    tried_at: Option<UtcTime>,
}

/// Whole seconds from `at` to `now`. A time after `now` counts as `now`: requests that arrive
/// together reach the lock in any order, so the last fetch may be later than a request's `now`.
fn age(at: UtcTime, now: UtcTime) -> i64 {
    (now - at).num_seconds().max(0)
}

/// The later of a stored time and `now`, so stored times never move backwards.
fn latest(at: Option<UtcTime>, now: UtcTime) -> UtcTime {
    at.map_or(now, |at| at.max(now))
}

impl JwksState {
    /// Whether the keys are under [`JWKS_TTL_SECS`] old at `now`.
    fn fresh(&self, now: UtcTime) -> bool {
        self.fetched_at.is_some_and(|at| age(at, now) < JWKS_TTL_SECS)
    }

    /// Whether a fetch may be tried at `now`: none was tried in the last [`JWKS_MIN_REFETCH_SECS`].
    fn may_fetch(&self, now: UtcTime) -> bool {
        self.tried_at.is_none_or(|at| age(at, now) >= JWKS_MIN_REFETCH_SECS)
    }

    /// The fresh key for a token signed with `alg` and naming `kid`.
    fn usable(&self, alg: Algorithm, kid: Option<&str>, now: UtcTime) -> Option<Jwk> {
        if !self.fresh(now) {
            return None;
        }
        pick(&self.keys, alg, kid).cloned()
    }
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

/// An HTTP client for one of the authorization server's URLs. A token is never forwarded on a
/// redirect, and loopback stays off any proxy (Critique C9). Anywhere else, only HTTPS is used.
fn client_for(url: &str) -> reqwest::Result<reqwest::Client> {
    let b = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(5));
    let b = if is_loopback(url) { b.no_proxy() } else { b.https_only(true) };
    b.build()
}

/// A response body of at most `max` bytes; `None` when it is longer or can't be read. A longer
/// body is never read to the end.
async fn read_capped(mut r: reqwest::Response, max: usize) -> Option<Vec<u8>> {
    if r.content_length().is_some_and(|n| n > max as u64) {
        return None;
    }
    let mut out = Vec::new();
    while let Some(chunk) = r.chunk().await.ok()? {
        if out.len() + chunk.len() > max {
            return None;
        }
        out.extend_from_slice(&chunk);
    }
    Some(out)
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

/// RFC 9068 §4: a JWT access token's `typ` is `at+jwt` (media types are compared without case,
/// and the `application/` prefix may be written out).
fn is_at_jwt(typ: Option<&str>) -> bool {
    typ.is_some_and(|t| t.eq_ignore_ascii_case("at+jwt") || t.eq_ignore_ascii_case("application/at+jwt"))
}

/// Whether a JWK may verify a token signed with `alg`: a signing key (`use` and `key_ops` allow
/// it), of the algorithm's key type and curve, and naming no other algorithm. A symmetric (`oct`)
/// key never fits.
fn fits(k: &Jwk, alg: Algorithm) -> bool {
    if k.common.public_key_use.as_ref().is_some_and(|u| *u != PublicKeyUse::Signature) {
        return false;
    }
    if k.common.key_operations.as_ref().is_some_and(|ops| !ops.contains(&KeyOperations::Verify)) {
        return false;
    }
    let named = match alg {
        Algorithm::RS256 => KeyAlgorithm::RS256,
        Algorithm::ES256 => KeyAlgorithm::ES256,
        Algorithm::EdDSA => KeyAlgorithm::EdDSA,
        _ => return false,
    };
    if k.common.key_algorithm.is_some_and(|a| a != named) {
        return false;
    }
    match (&k.algorithm, alg) {
        (AlgorithmParameters::RSA(_), Algorithm::RS256) => true,
        (AlgorithmParameters::EllipticCurve(p), Algorithm::ES256) => p.curve == EllipticCurve::P256,
        (AlgorithmParameters::OctetKeyPair(p), Algorithm::EdDSA) => p.curve == EllipticCurve::Ed25519,
        _ => false,
    }
}

/// The key for a token: the one with its `kid`, or, when the token names none, the only key that
/// fits its algorithm.
fn pick<'a>(keys: &'a [Jwk], alg: Algorithm, kid: Option<&str>) -> Option<&'a Jwk> {
    let mut fitting = keys.iter().filter(|k| fits(k, alg));
    match kid {
        Some(kid) => fitting.find(|k| k.common.key_id.as_deref() == Some(kid)),
        None => {
            let only = fitting.next();
            if fitting.next().is_some() { None } else { only }
        }
    }
}

impl Jwks {
    fn state(&self) -> std::sync::MutexGuard<'_, JwksState> {
        // Nothing that holds it can panic midway, so a poisoned lock still holds a valid state.
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The key that verifies a token signed with `alg` and naming `kid`, at `now`.
    async fn key(&self, alg: Algorithm, kid: Option<&str>, now: UtcTime) -> Option<DecodingKey> {
        let decode = |k: Jwk| DecodingKey::from_jwk(&k).ok();
        let fresh = {
            let s = self.state();
            if let Some(k) = s.usable(alg, kid, now) {
                return decode(k);
            }
            // Stale, never fetched, or the token names a key Hearth doesn't have: fetch, unless a
            // fetch was tried a moment ago.
            if !s.may_fetch(now) {
                return None;
            }
            s.fresh(now)
        };
        // While the keys are fresh, a token naming a key they lack does not wait for a fetch that
        // is already running (it may be for a made-up kid): it gets no key. Without fresh keys
        // there is nothing else to use, so it waits for that fetch.
        let _fetching = match fresh {
            true => self.fetching.try_lock().ok()?,
            false => self.fetching.lock().await,
        };
        // Another request may have fetched while this one waited.
        let fresh = {
            let mut s = self.state();
            if let Some(k) = s.usable(alg, kid, now) {
                return decode(k);
            }
            if !s.may_fetch(now) {
                return None;
            }
            s.tried_at = Some(latest(s.tried_at, now));
            s.fresh(now)
        };
        let fetched = self.fetch().await;
        let mut s = self.state();
        match fetched {
            Some(keys) => {
                s.keys = keys;
                s.fetched_at = Some(latest(s.fetched_at, now));
            }
            // Keys past their time are not used: fail closed, like an unreachable introspection
            // endpoint.
            None if !fresh => {
                s.keys.clear();
                s.fetched_at = None;
            }
            None => {}
        }
        s.usable(alg, kid, now).and_then(decode)
    }

    /// GET the JWK Set. `None` when it can't be reached or isn't a JSON object with a `keys` array;
    /// keys Hearth can't read are skipped.
    async fn fetch(&self) -> Option<Vec<Jwk>> {
        let r = self
            .http
            .get(&self.url)
            .header(http::header::ACCEPT, "application/jwk-set+json, application/json")
            .send()
            .await;
        let r = match r {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                tracing::warn!(status = r.status().as_u16(), "MCP sign-in: the JWK Set fetch was refused");
                return None;
            }
            Err(e) => {
                tracing::warn!("MCP sign-in: the JWK Set fetch failed: {}", e.without_url());
                return None;
            }
        };
        let Some(bytes) = read_capped(r, MAX_ANSWER).await else {
            tracing::warn!("MCP sign-in: the JWK Set is too large or could not be read");
            return None;
        };
        let keys = match serde_json::from_slice::<Value>(&bytes) {
            Ok(Value::Object(mut m)) => match m.remove("keys") {
                Some(Value::Array(keys)) => keys,
                _ => return None,
            },
            _ => {
                tracing::warn!("MCP sign-in: the JWK Set is not a JSON object");
                return None;
            }
        };
        Some(keys.into_iter().take(JWKS_MAX_KEYS).filter_map(|k| serde_json::from_value(k).ok()).collect())
    }
}

impl OAuth {
    /// Sign-in as configured, or `None` while it is off (`issuer` empty). A half-filled
    /// configuration (no public URL, an unknown mode, or no introspection URL or JWK Set URL for
    /// the mode) also leaves it off, with a warning: off means every token that is not a Hearth
    /// connection token gets 401.
    pub fn from_config(c: &Config) -> Option<Self> {
        let cfg = c.mcp.oauth.clone();
        if cfg.issuer.trim().is_empty() {
            return None;
        }
        let Some(mode) = Mode::parse(&cfg.mode) else {
            tracing::warn!("[mcp.oauth] mode must be introspection, jwt or both; AI app sign-in stays off");
            return None;
        };
        let public = c.mcp.public_url.trim().trim_end_matches('/');
        if public.is_empty() {
            tracing::warn!("[mcp.oauth] needs [mcp] public_url; AI app sign-in stays off");
            return None;
        }
        if mode.introspects() && cfg.introspection_url.trim().is_empty() {
            tracing::warn!("[mcp.oauth] needs introspection_url in this mode; AI app sign-in stays off");
            return None;
        }
        if mode.reads_jwts() && cfg.jwks_url.trim().is_empty() {
            tracing::warn!("[mcp.oauth] needs jwks_url in this mode; AI app sign-in stays off");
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
        let client = |url: &str| match client_for(url) {
            Ok(h) => Some(h),
            Err(e) => {
                tracing::warn!("[mcp.oauth] HTTP client: {e}; AI app sign-in stays off");
                None
            }
        };
        let introspection = match mode.introspects() {
            true => Some(client(cfg.introspection_url.trim())?),
            false => None,
        };
        let jwks = match mode.reads_jwts() {
            true => {
                let url = cfg.jwks_url.trim().to_string();
                Some(Jwks { http: client(&url)?, url, state: Default::default(), fetching: Default::default() })
            }
            false => None,
        };
        Some(Self { cfg, mode, resource, metadata_url, audience, introspection, cache: Default::default(), jwks })
    }

    /// The protected resource, `<public_url>/mcp`.
    pub fn resource(&self) -> &str {
        &self.resource
    }

    /// How tokens are checked.
    pub fn mode(&self) -> Mode {
        self.mode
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

    /// The `WWW-Authenticate` value for a 403 when a valid token lacks the scope a request needs
    /// (RFC 6750 §3.1, and "Scope challenge handling" in the MCP authorization spec): every Hearth
    /// scope up to `needed`, so the app asks for all of them when it signs in again.
    pub fn scope_challenge(&self, needed: Scope) -> HeaderValue {
        let scopes: Vec<&str> = SCOPES.iter().filter(|(_, s)| *s <= needed).map(|(name, _)| *name).collect();
        let name = scopes.last().copied().unwrap_or("hearth:read");
        let v = format!(
            r#"Bearer error="insufficient_scope", scope="{}", resource_metadata="{}", error_description="This needs {name}""#,
            scopes.join(" "),
            self.metadata_url
        );
        HeaderValue::from_str(&v).unwrap_or_else(|_| HeaderValue::from_static("Bearer"))
    }

    /// Check an access token at `now` and find the app's [`Caller`].
    pub async fn verify(&self, pool: &Pool, token: &str, now: UtcTime) -> Result<Caller, OAuthFailure> {
        let grant = match &self.jwks {
            Some(jwks) if self.is_jwt(token) => {
                let claims = Self::jwt_claims(jwks, token, now).await.ok_or(OAuthFailure::Invalid)?;
                self.jwt_grant(&claims, now)
            }
            _ => {
                let answer = self.introspect_cached(token, now).await?;
                self.grant(&answer, now)
            }
        }
        .ok_or(OAuthFailure::Invalid)?;
        connections::authorize_oauth_at(pool, &grant, now).await.map_err(|r| match r {
            OAuthRefusal::NotGuardian { user } => OAuthFailure::NotGuardian { user },
            OAuthRefusal::Revoked { household_id, id } => OAuthFailure::Revoked { household_id, id },
            OAuthRefusal::Internal(e) => OAuthFailure::Internal(e),
        })
    }

    /// Whether `token` is checked as a JWT: always in mode `jwt`; in mode `both`, when its header
    /// says it is an RFC 9068 access token (any other token, opaque or not, is introspected).
    fn is_jwt(&self, token: &str) -> bool {
        match self.mode {
            Mode::Introspection => false,
            Mode::Jwt => true,
            Mode::Both => jsonwebtoken::decode_header(token).is_ok_and(|h| is_at_jwt(h.typ.as_deref())),
        }
    }

    /// The claims of an RFC 9068 JWT access token whose signature a key of the JWK Set verifies:
    /// `typ` `at+jwt`, an asymmetric algorithm Hearth accepts ([`JWT_ALGORITHMS`]), and a JSON
    /// object as its payload. `None` for anything else (an unknown algorithm, such as `none`, is
    /// not a header the library reads). The claims themselves are checked by
    /// [`OAuth::jwt_grant`]; keys a token carries in its own header are never used.
    async fn jwt_claims(jwks: &Jwks, token: &str, now: UtcTime) -> Option<Map<String, Value>> {
        let header = jsonwebtoken::decode_header(token).ok()?;
        if !JWT_ALGORITHMS.contains(&header.alg) || !is_at_jwt(header.typ.as_deref()) {
            return None;
        }
        let key = jwks.key(header.alg, header.kid.as_deref(), now).await?;
        let mut v = Validation::new(header.alg);
        // The time, issuer and audience claims are checked by `jwt_grant`, against `now`.
        v.required_spec_claims.clear();
        (v.validate_exp, v.validate_nbf, v.validate_aud) = (false, false, false);
        jsonwebtoken::decode::<Map<String, Value>>(token, &key, &v).ok().map(|d| d.claims)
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
        let http = self.introspection.as_ref()?;
        let body = format!("token={}&token_type_hint=access_token", form_encode(token));
        let r = http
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
        let bytes = read_capped(r, MAX_ANSWER).await?;
        match serde_json::from_slice(&bytes) {
            Ok(Value::Object(m)) => Some(m),
            _ => {
                tracing::warn!("MCP sign-in: token introspection answered something other than a JSON object");
                None
            }
        }
    }

    /// The grant of an introspection answer, if it is active and meets every requirement at `now`.
    fn grant(&self, a: &Map<String, Value>, now: UtcTime) -> Option<OAuthGrant> {
        if a.get("active") != Some(&Value::Bool(true)) {
            return None;
        }
        self.claims_grant(a, now, 0)
    }

    /// The grant of a JWT access token's verified claims at `now`. Besides what introspection
    /// needs, RFC 9068 §2.2 makes `iss` and `iat` required, and `nbf`, when present, must have
    /// passed. Times allow [`LEEWAY_SECS`] of clock difference.
    fn jwt_grant(&self, c: &Map<String, Value>, now: UtcTime) -> Option<OAuthGrant> {
        let latest = now.timestamp() + LEEWAY_SECS;
        if !c.contains_key("iss") || numeric_date(c.get("iat")?)? > latest {
            return None;
        }
        if let Some(nbf) = c.get("nbf")
            && numeric_date(nbf)? > latest
        {
            return None;
        }
        self.claims_grant(c, now, LEEWAY_SECS)
    }

    /// The grant of a token's claims (an introspection answer or a JWT's payload), if they meet
    /// every requirement at `now`, with `leeway` seconds allowed on `exp`.
    fn claims_grant(&self, a: &Map<String, Value>, now: UtcTime, leeway: i64) -> Option<OAuthGrant> {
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
        // Saturating: an `exp` near the largest number (some servers' "never") must not overflow.
        if !for_us || numeric_date(a.get("exp")?)?.saturating_add(leeway) <= now.timestamp() {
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
        assert_eq!(o.mode(), Mode::Introspection, "an empty mode is introspection");
        assert!(o.jwks.is_none());
    }

    #[test]
    fn jwt_modes_need_a_jwks_url() {
        let mut c = Config::default();
        c.mcp.public_url = "https://hearth.example".into();
        c.mcp.oauth.issuer = "https://as.example".into();
        c.mcp.oauth.mode = "jwt".into();
        assert!(OAuth::from_config(&c).is_none(), "jwt without jwks_url: off");
        c.mcp.oauth.jwks_url = "https://as.example/jwks".into();
        let o = OAuth::from_config(&c).unwrap();
        assert_eq!(o.mode(), Mode::Jwt);
        assert!(o.introspection.is_none(), "jwt mode needs no introspection URL");
        c.mcp.oauth.mode = "Both".into();
        assert!(OAuth::from_config(&c).is_none(), "both without introspection_url: off");
        c.mcp.oauth.introspection_url = "https://as.example/introspect".into();
        assert_eq!(OAuth::from_config(&c).unwrap().mode(), Mode::Both);
        c.mcp.oauth.mode = "opaque".into();
        assert!(OAuth::from_config(&c).is_none(), "an unknown mode: off (fail closed)");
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
        assert_eq!(
            o.scope_challenge(Scope::Draft),
            r#"Bearer error="insufficient_scope", scope="hearth:read hearth:draft", resource_metadata="https://hearth.example/.well-known/oauth-protected-resource/mcp", error_description="This needs hearth:draft""#
        );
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

    /// JWT claims are checked like an introspection answer (without `active`), plus RFC 9068's
    /// required `iss` and `iat` and a passed `nbf`, with a little clock leeway.
    #[test]
    fn jwt_claims_are_checked() {
        let o = oauth();
        let claims = |edit: &dyn Fn(&mut Map<String, Value>)| {
            let mut m = answer(|m| _ = m.remove("active"));
            edit(&mut m);
            m
        };
        assert!(o.jwt_grant(&claims(&|_| {}), now()).is_some());
        let t = now().timestamp();
        assert!(
            o.jwt_grant(&claims(&|m| _ = m.insert("exp".into(), json!(t - 10))), now()).is_some(),
            "expired 10 s ago: within the leeway"
        );
        assert!(o.jwt_grant(&claims(&|m| _ = m.insert("nbf".into(), json!(t + 10))), now()).is_some());
        assert!(
            o.jwt_grant(&claims(&|m| _ = m.insert("exp".into(), json!(i64::MAX))), now()).is_some(),
            "an exp of the largest number (\"never\") doesn't overflow with the leeway"
        );
        type Edit = Box<dyn Fn(&mut Map<String, Value>)>;
        let refused: Vec<(&str, Edit)> = vec![
            ("expired past the leeway", Box::new(move |m| _ = m.insert("exp".into(), json!(t - LEEWAY_SECS)))),
            ("not valid yet", Box::new(move |m| _ = m.insert("nbf".into(), json!(t + LEEWAY_SECS + 1)))),
            ("an unreadable nbf", Box::new(|m| _ = m.insert("nbf".into(), json!("soon")))),
            ("issued in the future", Box::new(move |m| _ = m.insert("iat".into(), json!(t + LEEWAY_SECS + 1)))),
            ("no iat", Box::new(|m| _ = m.remove("iat"))),
            ("no iss", Box::new(|m| _ = m.remove("iss"))),
            ("another issuer", Box::new(|m| _ = m.insert("iss".into(), json!("https://evil.example")))),
            ("another audience", Box::new(|m| _ = m.insert("aud".into(), json!("https://hearth.example")))),
            ("no client", Box::new(|m| _ = m.remove("client_id"))),
            ("scope as an array", Box::new(|m| _ = m.insert("scope".into(), json!(["hearth:read"])))),
        ];
        for (what, edit) in refused {
            assert!(o.jwt_grant(&claims(&*edit), now()).is_none(), "{what}");
        }
    }

    #[test]
    fn keys_are_picked_by_kid_type_and_use() {
        let jwk = |v: Value| serde_json::from_value::<Jwk>(v).unwrap();
        let rsa = |kid: &str| jwk(json!({ "kty": "RSA", "kid": kid, "n": "AQAB", "e": "AQAB" }));
        let ec = jwk(json!({ "kty": "EC", "kid": "e1", "crv": "P-256", "x": "AA", "y": "AA" }));
        let p384 = jwk(json!({ "kty": "EC", "kid": "e2", "crv": "P-384", "x": "AA", "y": "AA" }));
        let ed = jwk(json!({ "kty": "OKP", "kid": "d1", "crv": "Ed25519", "x": "AA" }));
        let oct = jwk(json!({ "kty": "oct", "kid": "s1", "k": "c2VjcmV0" }));
        let enc = jwk(json!({ "kty": "RSA", "kid": "x1", "use": "enc", "n": "AQAB", "e": "AQAB" }));
        let ps = jwk(json!({ "kty": "RSA", "kid": "p1", "alg": "PS256", "n": "AQAB", "e": "AQAB" }));
        let keys = vec![rsa("r1"), rsa("r2"), ec, p384, ed, oct, enc, ps];
        let kid = |alg, kid| pick(&keys, alg, Some(kid)).and_then(|k| k.common.key_id.clone());
        assert_eq!(kid(Algorithm::RS256, "r2").as_deref(), Some("r2"));
        assert_eq!(kid(Algorithm::ES256, "e1").as_deref(), Some("e1"));
        assert_eq!(kid(Algorithm::EdDSA, "d1").as_deref(), Some("d1"));
        assert_eq!(kid(Algorithm::ES256, "r1"), None, "a key of another type");
        assert_eq!(kid(Algorithm::ES256, "e2"), None, "another curve");
        assert_eq!(kid(Algorithm::HS256, "s1"), None, "never a symmetric key");
        assert_eq!(kid(Algorithm::RS256, "x1"), None, "an encryption key");
        assert_eq!(kid(Algorithm::RS256, "p1"), None, "a key for another algorithm");
        assert_eq!(kid(Algorithm::RS256, "nope"), None);
        assert!(pick(&keys, Algorithm::RS256, None).is_none(), "no kid and two RSA keys: ambiguous");
        assert_eq!(pick(&keys, Algorithm::EdDSA, None).and_then(|k| k.common.key_id.clone()).as_deref(), Some("d1"));
    }

    /// A JWK Set at `url` already holding the key `r1`, fetched (and last tried) at `at`.
    fn jwks_with_r1(url: &str, at: UtcTime) -> Jwks {
        let jwks = Jwks {
            url: url.into(),
            http: client_for(url).unwrap(),
            state: Default::default(),
            fetching: Default::default(),
        };
        let r1 = json!({ "kty": "RSA", "kid": "r1", "n": "AQAB", "e": "AQAB" });
        *jwks.state() =
            JwksState { keys: vec![serde_json::from_value(r1).unwrap()], fetched_at: Some(at), tried_at: Some(at) };
        jwks
    }

    /// While a fetch for a made-up kid hangs, a token whose key is cached is answered at once, and
    /// another unknown kid gets no key instead of waiting for that fetch.
    #[tokio::test]
    async fn a_known_key_never_waits_on_a_fetch() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/jwks", listener.local_addr().unwrap());
        let (accepted_tx, mut accepted) = tokio::sync::mpsc::channel(1);
        // A JWK Set that never answers: it accepts the connection and holds it.
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((c, _)) = listener.accept().await {
                held.push(c);
                _ = accepted_tx.try_send(());
            }
        });
        let jwks = std::sync::Arc::new(jwks_with_r1(&url, now() - chrono::Duration::seconds(60)));
        let j = jwks.clone();
        let made_up = tokio::spawn(async move { j.key(Algorithm::RS256, Some("made-up"), now()).await.is_some() });
        accepted.recv().await.unwrap();
        let quick = |kid, now| tokio::time::timeout(Duration::from_secs(1), jwks.key(Algorithm::RS256, Some(kid), now));
        assert!(quick("r1", now()).await.expect("no wait for a cached key").is_some());
        let later = now() + chrono::Duration::seconds(11);
        assert!(quick("r1", later).await.expect("no wait for a cached key").is_some());
        assert!(quick("other", later).await.expect("no wait behind a running fetch").is_none());
        made_up.abort();
    }

    /// A fetch later than a request's `now` (requests reach the lock in any order) counts as just
    /// made: the keys are fresh and no second fetch is tried, so a failing one can't drop them.
    #[tokio::test]
    async fn a_fetch_after_now_counts_as_just_made() {
        let closed = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            format!("http://{}/jwks", l.local_addr().unwrap())
        };
        let fetched = now() + chrono::Duration::milliseconds(1);
        let jwks = jwks_with_r1(&closed, fetched);
        assert!(jwks.key(Algorithm::RS256, Some("r1"), now()).await.is_some(), "fresh");
        assert!(jwks.key(Algorithm::RS256, Some("made-up"), now()).await.is_none());
        assert_eq!(jwks.state().tried_at, Some(fetched), "no fetch within 10 s of the last one");
        assert!(jwks.key(Algorithm::RS256, Some("r1"), now()).await.is_some(), "the keys are kept");
        // Ten seconds on, a fetch is tried; it fails, and the keys, still fresh, are kept.
        let at = fetched + chrono::Duration::seconds(JWKS_MIN_REFETCH_SECS);
        assert!(jwks.key(Algorithm::RS256, Some("made-up"), at).await.is_none(), "the fetch fails");
        assert_eq!(jwks.state().tried_at, Some(at));
        assert!(jwks.key(Algorithm::RS256, Some("r1"), at).await.is_some(), "fresh keys survive a failed fetch");
    }

    #[test]
    fn typ_must_say_access_token() {
        assert!(is_at_jwt(Some("at+jwt")));
        assert!(is_at_jwt(Some("AT+JWT")));
        assert!(is_at_jwt(Some("application/at+jwt")));
        assert!(!is_at_jwt(Some("JWT")));
        assert!(!is_at_jwt(None));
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
