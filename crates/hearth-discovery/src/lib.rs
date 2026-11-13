//! `hearth-discovery`: an opt-in directory that helps homeschooling parents find each other.
//!
//! A guardian chooses to publish a profile: a display name, how to reach them on the community
//! (a Matrix id), a coarse area (US state plus a county or metro name, never anything finer),
//! the age bands of their children, teaching approaches and interests. Others search by area,
//! age band, approach and interest. There are no accounts: creating a profile returns a secret
//! that edits or deletes it.
//!
//! Privacy rules enforced here, not just in the UI:
//! - no endpoint accepts coordinates, street addresses or ZIP codes (fields are a closed set;
//!   unknown keys and query parameters are refused, and area names may not contain digits);
//! - children are never described individually, only as age bands;
//! - searches and profile creation are rate limited per client.

// Handlers return `Result<_, Response>` so early exits are one `?`; the size is fine here.
#![allow(clippy::result_large_err)]

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::{ConnectInfo, Path, RawQuery, Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use serde::{Deserialize, Serialize};
use serde_json::json;

pub mod store;

pub use store::Store;

pub const AGE_BANDS: [&str; 5] = ["0-4", "5-7", "8-10", "11-13", "14-18"];
pub const APPROACHES: [&str; 7] =
    ["classical", "charlotte_mason", "montessori", "unit_study", "eclectic", "unschooling", "traditional"];
const STATES: [&str; 51] = [
    "AL", "AK", "AZ", "AR", "CA", "CO", "CT", "DE", "DC", "FL", "GA", "HI", "ID", "IL", "IN", "IA", "KS", "KY", "LA",
    "ME", "MD", "MA", "MI", "MN", "MS", "MO", "MT", "NE", "NV", "NH", "NJ", "NM", "NY", "NC", "ND", "OH", "OK", "OR",
    "PA", "RI", "SC", "SD", "TN", "TX", "UT", "VT", "VA", "WA", "WV", "WI", "WY",
];

/// Where a family is, as coarsely as the directory allows.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Area {
    pub state: String,
    /// "county" or "metro".
    pub kind: String,
    /// "Travis County", "Austin metro".
    pub name: String,
}

/// What a guardian publishes. Closed set of fields: anything else is refused.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ProfileInput {
    pub display_name: String,
    /// How to reach them on the Hearth community (a Matrix id like @name:server).
    pub contact: String,
    pub area: Area,
    #[serde(default)]
    pub age_bands: Vec<String>,
    #[serde(default)]
    pub approaches: Vec<String>,
    #[serde(default)]
    pub interests: Vec<String>,
    #[serde(default)]
    pub bio: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Profile {
    pub id: String,
    #[serde(flatten)]
    pub input: ProfileInput,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Query {
    pub state: String,
    pub area: Option<String>,
    pub age_band: Option<String>,
    pub approach: Option<String>,
    pub interest: Option<String>,
}

fn bad(field: &str, msg: &str) -> Response {
    (StatusCode::BAD_REQUEST, axum::Json(json!({ "error": msg, "field": field }))).into_response()
}

/// Validate a profile; `Err((field, message))`.
pub fn validate(p: &ProfileInput) -> Result<(), (&'static str, String)> {
    let e = |f: &'static str, m: &str| Err((f, m.to_string()));
    let name = p.display_name.trim();
    if name.is_empty() || name.chars().count() > 40 {
        return e("display_name", "A display name of 1 to 40 characters");
    }
    let c = p.contact.trim();
    if !(c.starts_with('@') && c.contains(':') && c.len() <= 255 && !c.contains(char::is_whitespace)) {
        return e("contact", "A Matrix id like @name:example.org");
    }
    if !STATES.contains(&p.area.state.as_str()) {
        return e("area.state", "A two-letter US state code");
    }
    if p.area.kind != "county" && p.area.kind != "metro" {
        return e("area.kind", "county or metro");
    }
    let an = p.area.name.trim();
    if an.is_empty() || an.chars().count() > 60 || an.chars().any(|ch| ch.is_ascii_digit()) {
        return e("area.name", "A county or metro name (no numbers: no ZIP codes or addresses)");
    }
    if p.age_bands.iter().any(|b| !AGE_BANDS.contains(&b.as_str())) {
        return e("age_bands", "Age bands are 0-4, 5-7, 8-10, 11-13, 14-18");
    }
    if p.approaches.iter().any(|a| !APPROACHES.contains(&a.as_str())) {
        return e("approaches", "Unknown approach");
    }
    if p.interests.len() > 10 || p.interests.iter().any(|i| i.trim().is_empty() || i.chars().count() > 40) {
        return e("interests", "Up to 10 interests of up to 40 characters");
    }
    if p.bio.chars().count() > 280 {
        return e("bio", "Bio is at most 280 characters");
    }
    Ok(())
}

/// Keys that would carry a precise location. Refused anywhere, with a clear message.
const PRECISE: [&str; 12] = [
    "lat",
    "lng",
    "lon",
    "latitude",
    "longitude",
    "coordinates",
    "coords",
    "geo",
    "zip",
    "zipcode",
    "postal_code",
    "address",
];

fn precise_key(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::Object(m) => m.iter().find_map(|(k, child)| {
            if PRECISE.contains(&k.to_ascii_lowercase().as_str()) { Some(k.clone()) } else { precise_key(child) }
        }),
        serde_json::Value::Array(a) => a.iter().find_map(precise_key),
        _ => None,
    }
}

/// (client, bucket) → (window start, count).
type Hits = HashMap<(String, &'static str), (Instant, u32)>;

/// Fixed-window rate limiter keyed by client.
#[derive(Default)]
pub struct Limiter {
    hits: Mutex<Hits>,
}

impl Limiter {
    /// True if the client may make another `bucket` request (at most `max` per `window`).
    pub fn allow(&self, client: &str, bucket: &'static str, max: u32, window: Duration) -> bool {
        let mut h = self.hits.lock().unwrap();
        let now = Instant::now();
        let e = h.entry((client.to_string(), bucket)).or_insert((now, 0));
        if now.duration_since(e.0) >= window {
            *e = (now, 0);
        }
        e.1 += 1;
        e.1 <= max
    }
}

#[derive(Clone)]
pub struct Limits {
    pub searches_per_minute: u32,
    pub creates_per_hour: u32,
    pub writes_per_minute: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { searches_per_minute: 30, creates_per_hour: 5, writes_per_minute: 20 }
    }
}

#[derive(Clone)]
pub struct AppState {
    pub store: Arc<Store>,
    pub limiter: Arc<Limiter>,
    pub limits: Limits,
    /// Use `X-Forwarded-For` for the client address (behind a reverse proxy).
    pub trust_proxy: bool,
}

impl AppState {
    pub fn new(store: Store) -> Self {
        AppState { store: Arc::new(store), limiter: Arc::default(), limits: Limits::default(), trust_proxy: false }
    }
}

fn client(st: &AppState, headers: &HeaderMap, peer: Option<SocketAddr>) -> String {
    if st.trust_proxy
        && let Some(f) = headers.get("x-forwarded-for").and_then(|h| h.to_str().ok())
    {
        return f.split(',').next().unwrap_or("").trim().to_string();
    }
    peer.map(|p| p.ip().to_string()).unwrap_or_else(|| "unknown".into())
}

fn too_many() -> Response {
    (StatusCode::TOO_MANY_REQUESTS, axum::Json(json!({ "error": "Too many requests; try again later" })))
        .into_response()
}

fn parse_body(body: &str) -> Result<ProfileInput, Response> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|_| bad("body", "Send a JSON profile"))?;
    if let Some(k) = precise_key(&v) {
        return Err(bad(&k, "Discovery never takes a precise location. Use your county or metro area."));
    }
    let p: ProfileInput = serde_json::from_value(v).map_err(|e| bad("body", &e.to_string()))?;
    validate(&p).map_err(|(f, m)| bad(f, &m))?;
    Ok(p)
}

fn new_secret() -> String {
    let mut b = [0u8; 24];
    getrandom::fill(&mut b).expect("random");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn bearer(headers: &HeaderMap) -> Option<String> {
    headers.get("authorization")?.to_str().ok()?.strip_prefix("Bearer ").map(str::to_string)
}

fn peer(req: &Request) -> Option<SocketAddr> {
    req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0)
}

async fn body_text(req: Request) -> Result<String, Response> {
    let bytes = axum::body::to_bytes(req.into_body(), 64 * 1024).await.map_err(|_| bad("body", "Body too large"))?;
    String::from_utf8(bytes.to_vec()).map_err(|_| bad("body", "Send UTF-8 JSON"))
}

async fn create(State(st): State<AppState>, req: Request) -> Response {
    let headers = req.headers().clone();
    let who = client(&st, &headers, peer(&req));
    if !st.limiter.allow(&who, "create", st.limits.creates_per_hour, Duration::from_secs(3600)) {
        return too_many();
    }
    let body = match body_text(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let p = match parse_body(&body) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let secret = new_secret();
    match st.store.create(&p, &secret).await {
        Ok(id) => (StatusCode::CREATED, axum::Json(json!({ "id": id, "secret": secret }))).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, axum::Json(json!({ "error": e }))).into_response(),
    }
}

async fn update(State(st): State<AppState>, Path(id): Path<String>, req: Request) -> Response {
    let headers = req.headers().clone();
    let who = client(&st, &headers, peer(&req));
    if !st.limiter.allow(&who, "write", st.limits.writes_per_minute, Duration::from_secs(60)) {
        return too_many();
    }
    let body = match body_text(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let p = match parse_body(&body) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let Some(secret) = bearer(&headers) else { return StatusCode::UNAUTHORIZED.into_response() };
    match st.store.update(&id, &secret, &p).await {
        Ok(true) => axum::Json(Profile { id, input: p }).into_response(),
        Ok(false) => StatusCode::NOT_FOUND.into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, axum::Json(json!({ "error": e }))).into_response(),
    }
}

async fn remove(State(st): State<AppState>, Path(id): Path<String>, headers: HeaderMap) -> Response {
    let Some(secret) = bearer(&headers) else { return StatusCode::UNAUTHORIZED.into_response() };
    match st.store.delete(&id, &secret).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => StatusCode::NOT_FOUND.into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, axum::Json(json!({ "error": e }))).into_response(),
    }
}

/// Parse the search query string; only the known parameters are accepted.
pub fn parse_query(raw: Option<&str>) -> Result<Query, (String, String)> {
    let mut q = Query::default();
    let mut seen = BTreeMap::new();
    for pair in raw.unwrap_or("").split('&').filter(|p| !p.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let v = percent_decode(&v.replace('+', " "));
        seen.insert(k.to_string(), ());
        match k {
            "state" => q.state = v,
            "area" => q.area = Some(v),
            "age_band" => q.age_band = Some(v),
            "approach" => q.approach = Some(v),
            "interest" => q.interest = Some(v),
            other if PRECISE.contains(&other.to_ascii_lowercase().as_str()) => {
                return Err((other.into(), "Discovery never takes a precise location".into()));
            }
            other => return Err((other.into(), format!("Unknown search parameter {other}"))),
        }
    }
    if !STATES.contains(&q.state.as_str()) {
        return Err(("state".into(), "Search within a US state (state=TX)".into()));
    }
    if q.area.as_deref().is_some_and(|a| a.chars().any(|c| c.is_ascii_digit())) {
        return Err(("area".into(), "Search by county or metro name, not a ZIP code".into()));
    }
    Ok(q)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(x) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(x);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

async fn search(State(st): State<AppState>, RawQuery(raw): RawQuery, req: Request) -> Response {
    let who = client(&st, req.headers(), peer(&req));
    if !st.limiter.allow(&who, "search", st.limits.searches_per_minute, Duration::from_secs(60)) {
        return too_many();
    }
    let q = match parse_query(raw.as_deref()) {
        Ok(q) => q,
        Err((f, m)) => return bad(&f, &m),
    };
    match st.store.search(&q).await {
        Ok(list) => axum::Json(json!({ "profiles": list })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, axum::Json(json!({ "error": e }))).into_response(),
    }
}

async fn meta() -> Response {
    axum::Json(json!({ "service": "hearth-discovery", "age_bands": AGE_BANDS, "approaches": APPROACHES }))
        .into_response()
}

pub fn router(st: AppState) -> Router {
    Router::new()
        .route("/v1", get(meta))
        .route("/v1/profiles", post(create))
        .route("/v1/profiles/{id}", put(update).delete(remove))
        .route("/v1/search", get(search))
        .with_state(st)
}

#[cfg(test)]
mod tests;
