//! A local test authorization server (S311): just enough of an OAuth 2.1 authorization server for
//! Hearth's side of hosted sign-in. It publishes RFC 8414 metadata and answers RFC 7662 token
//! introspection from tokens the test registers. The authorization and token endpoints are listed
//! but not served: the tests hand the SDK client an access token directly. Loopback only.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Form, Json, Router};
use serde_json::{Value, json};

/// Hearth's client credentials at this server.
pub const CLIENT_ID: &str = "hearth";
pub const CLIENT_SECRET: &str = "s3cret";
/// `Basic base64("hearth:s3cret")`.
const BASIC: &str = "Basic aGVhcnRoOnMzY3JldA==";
/// A token this server answers with a 500.
pub const BROKEN: &str = "make-the-server-fail";

#[derive(Clone, Default)]
struct Shared {
    tokens: Arc<Mutex<HashMap<String, Value>>>,
    hits: Arc<AtomicUsize>,
}

pub struct TestAuthServer {
    pub url: String,
    shared: Shared,
}

impl TestAuthServer {
    pub async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let shared = Shared::default();
        let issuer = url.clone();
        let app = Router::new()
            .route(
                "/.well-known/oauth-authorization-server",
                get(move || async move {
                    Json(json!({
                        "issuer": issuer,
                        "authorization_endpoint": format!("{issuer}/authorize"),
                        "token_endpoint": format!("{issuer}/token"),
                        "introspection_endpoint": format!("{issuer}/introspect"),
                        "response_types_supported": ["code"],
                        "grant_types_supported": ["authorization_code", "refresh_token"],
                        "code_challenge_methods_supported": ["S256"],
                        "scopes_supported": ["hearth:read", "hearth:draft", "hearth:admin"],
                    }))
                }),
            )
            .route("/introspect", post(introspect))
            .with_state(shared.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self { url, shared }
    }

    pub fn issuer(&self) -> String {
        self.url.clone()
    }

    pub fn introspection_url(&self) -> String {
        format!("{}/introspect", self.url)
    }

    /// Answer introspection of `token` with `answer`.
    pub fn add(&self, token: &str, answer: Value) {
        self.shared.tokens.lock().unwrap().insert(token.to_string(), answer);
    }

    /// How many introspection requests Hearth made.
    pub fn hits(&self) -> usize {
        self.shared.hits.load(Ordering::SeqCst)
    }
}

/// RFC 7662: Hearth must authenticate as its client; an unknown token is inactive.
async fn introspect(
    State(s): State<Shared>,
    headers: HeaderMap,
    Form(form): Form<HashMap<String, String>>,
) -> (StatusCode, Json<Value>) {
    s.hits.fetch_add(1, Ordering::SeqCst);
    if headers.get("authorization").and_then(|v| v.to_str().ok()) != Some(BASIC) {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "invalid_client" })));
    }
    let Some(token) = form.get("token") else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "invalid_request" })));
    };
    if token == BROKEN {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": "server_error" })));
    }
    let answer = s.tokens.lock().unwrap().get(token).cloned().unwrap_or_else(|| json!({ "active": false }));
    (StatusCode::OK, Json(answer))
}
