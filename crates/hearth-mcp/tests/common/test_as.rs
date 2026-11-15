//! A local test authorization server (S311, ADR-163): just enough of an OAuth 2.1 authorization
//! server for Hearth's side of hosted sign-in. It publishes RFC 8414 metadata, answers RFC 7662
//! token introspection from tokens the test registers, publishes a JWK Set and mints RFC 9068 JWT
//! access tokens with the claims a test chooses (RS256, ES256 and EdDSA keys made at start). The
//! authorization and token endpoints are listed but not served: the tests hand the SDK client an
//! access token directly. Loopback only.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Form, Json, Router};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::jwk::Jwk;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use serde_json::{Value, json};

/// Hearth's client credentials at this server.
pub const CLIENT_ID: &str = "hearth";
pub const CLIENT_SECRET: &str = "s3cret";
/// `Basic base64("hearth:s3cret")`.
const BASIC: &str = "Basic aGVhcnRoOnMzY3JldA==";
/// A token this server answers with a 500.
pub const BROKEN: &str = "make-the-server-fail";
/// The keys published at start, one per algorithm Hearth accepts.
pub const RSA_KID: &str = "rsa-1";
pub const EC_KID: &str = "ec-1";
pub const ED_KID: &str = "ed-1";

/// What `GET /jwks` answers.
#[derive(Clone)]
pub enum JwksAnswer {
    /// The published keys.
    Keys,
    /// A 500.
    Fail,
    /// This body, as JSON.
    Raw(String),
}

#[derive(Clone)]
struct Shared {
    tokens: Arc<Mutex<HashMap<String, Value>>>,
    hits: Arc<AtomicUsize>,
    /// The public JWKs `GET /jwks` lists.
    published: Arc<Mutex<Vec<Value>>>,
    jwks_answer: Arc<Mutex<JwksAnswer>>,
    jwks_hits: Arc<AtomicUsize>,
}

/// A signing key: its algorithm, the private key and the public JWK.
struct Signer {
    alg: Algorithm,
    key: EncodingKey,
    jwk: Value,
}

pub struct TestAuthServer {
    pub url: String,
    shared: Shared,
    signers: Mutex<HashMap<String, Signer>>,
}

/// One DER element: its tag, its contents and what follows it.
fn der_item(b: &[u8]) -> (u8, &[u8], &[u8]) {
    let (len, head) = if b[1] < 0x80 {
        (b[1] as usize, 2)
    } else {
        let n = (b[1] & 0x7f) as usize;
        (b[2..2 + n].iter().fold(0usize, |l, x| (l << 8) | *x as usize), 2 + n)
    };
    (b[0], &b[head..head + len], &b[head + len..])
}

/// The PKCS#1 RSA key inside a PKCS#8 `PrivateKeyInfo` (version, algorithm, then the key as an
/// OCTET STRING), which is the form `EncodingKey::from_rsa_der` reads.
fn pkcs1_of(pkcs8: &[u8]) -> Vec<u8> {
    let (_, info, _) = der_item(pkcs8);
    let (_, _, rest) = der_item(info);
    let (_, _, rest) = der_item(rest);
    let (tag, key, _) = der_item(rest);
    assert_eq!(tag, 0x04, "an OCTET STRING");
    key.to_vec()
}

/// A new private key for `alg`.
fn new_key(alg: Algorithm) -> EncodingKey {
    use aws_lc_rs::encoding::{AsDer, Pkcs8V1Der};
    match alg {
        Algorithm::RS256 => {
            let kp = aws_lc_rs::rsa::KeyPair::generate(aws_lc_rs::rsa::KeySize::Rsa2048).unwrap();
            let der: Pkcs8V1Der = kp.as_der().unwrap();
            EncodingKey::from_rsa_der(&pkcs1_of(der.as_ref()))
        }
        Algorithm::ES256 => {
            let rng = aws_lc_rs::rand::SystemRandom::new();
            let doc = aws_lc_rs::signature::EcdsaKeyPair::generate_pkcs8(
                &aws_lc_rs::signature::ECDSA_P256_SHA256_FIXED_SIGNING,
                &rng,
            )
            .unwrap();
            EncodingKey::from_ec_der(doc.as_ref())
        }
        Algorithm::EdDSA => {
            let kp = aws_lc_rs::signature::Ed25519KeyPair::generate().unwrap();
            let der: Pkcs8V1Der = kp.as_der().unwrap();
            EncodingKey::from_ed_der(der.as_ref())
        }
        other => panic!("the test server signs with RS256, ES256 or EdDSA, not {other:?}"),
    }
}

impl TestAuthServer {
    pub async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let shared = Shared {
            tokens: Default::default(),
            hits: Default::default(),
            published: Default::default(),
            jwks_answer: Arc::new(Mutex::new(JwksAnswer::Keys)),
            jwks_hits: Default::default(),
        };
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
                        "jwks_uri": format!("{issuer}/jwks"),
                        "response_types_supported": ["code"],
                        "grant_types_supported": ["authorization_code", "refresh_token"],
                        "code_challenge_methods_supported": ["S256"],
                        "scopes_supported": ["hearth:read", "hearth:draft", "hearth:admin"],
                    }))
                }),
            )
            .route("/introspect", post(introspect))
            .route("/jwks", get(jwks))
            .with_state(shared.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let s = Self { url, shared, signers: Default::default() };
        s.add_key(Algorithm::RS256, RSA_KID);
        s.add_key(Algorithm::ES256, EC_KID);
        s.add_key(Algorithm::EdDSA, ED_KID);
        s
    }

    pub fn issuer(&self) -> String {
        self.url.clone()
    }

    pub fn introspection_url(&self) -> String {
        format!("{}/introspect", self.url)
    }

    pub fn jwks_url(&self) -> String {
        format!("{}/jwks", self.url)
    }

    /// Answer introspection of `token` with `answer`.
    pub fn add(&self, token: &str, answer: Value) {
        self.shared.tokens.lock().unwrap().insert(token.to_string(), answer);
    }

    /// How many introspection requests Hearth made.
    pub fn hits(&self) -> usize {
        self.shared.hits.load(Ordering::SeqCst)
    }

    /// How many times Hearth fetched the JWK Set.
    pub fn jwks_hits(&self) -> usize {
        self.shared.jwks_hits.load(Ordering::SeqCst)
    }

    /// What `GET /jwks` answers from now on.
    pub fn set_jwks(&self, answer: JwksAnswer) {
        *self.shared.jwks_answer.lock().unwrap() = answer;
    }

    /// Make a new signing key for `alg` named `kid`, and publish it in the JWK Set.
    pub fn add_key(&self, alg: Algorithm, kid: &str) {
        self.add_unpublished_key(alg, kid);
        let jwk = self.signers.lock().unwrap()[kid].jwk.clone();
        self.shared.published.lock().unwrap().push(jwk);
    }

    /// Make a new signing key the JWK Set does not list (a forger's key).
    pub fn add_unpublished_key(&self, alg: Algorithm, kid: &str) {
        let key = new_key(alg);
        let mut jwk = serde_json::to_value(Jwk::from_encoding_key(&key, alg).unwrap()).unwrap();
        jwk["kid"] = json!(kid);
        jwk["use"] = json!("sig");
        self.signers.lock().unwrap().insert(kid.to_string(), Signer { alg, key, jwk });
    }

    /// Take `kid` out of the JWK Set (rotated out); tokens can still be signed with it.
    pub fn unpublish(&self, kid: &str) {
        self.shared.published.lock().unwrap().retain(|k| k["kid"] != kid);
    }

    /// The published public JWK named `kid`.
    pub fn public_jwk(&self, kid: &str) -> Value {
        self.signers.lock().unwrap()[kid].jwk.clone()
    }

    /// A JWT access token (`typ` `at+jwt`) with `claims`, signed with the key `kid` and naming it.
    pub fn mint(&self, kid: &str, claims: &Value) -> String {
        let alg = self.signers.lock().unwrap()[kid].alg;
        let mut h = Header::new(alg);
        h.typ = Some("at+jwt".into());
        h.kid = Some(kid.into());
        self.mint_with(&h, kid, claims)
    }

    /// A JWT with this header and `claims`, signed with the key `signer` (whatever the header says).
    pub fn mint_with(&self, header: &Header, signer: &str, claims: &Value) -> String {
        let signers = self.signers.lock().unwrap();
        jsonwebtoken::encode(header, claims, &signers[signer].key).unwrap()
    }
}

/// An unsigned JWT (`alg` `none`, RFC 7519 §6), which Hearth must never accept.
pub fn unsigned(kid: &str, claims: &Value) -> String {
    let b64 = |v: &Value| URL_SAFE_NO_PAD.encode(serde_json::to_vec(v).unwrap());
    format!("{}.{}.", b64(&json!({ "alg": "none", "typ": "at+jwt", "kid": kid })), b64(claims))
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

/// The JWK Set (RFC 7517 §5), or what the test asked for instead.
async fn jwks(State(s): State<Shared>) -> Response {
    s.jwks_hits.fetch_add(1, Ordering::SeqCst);
    let answer = s.jwks_answer.lock().unwrap().clone();
    match answer {
        JwksAnswer::Keys => Json(json!({ "keys": *s.published.lock().unwrap() })).into_response(),
        JwksAnswer::Fail => {
            (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": "server_error" }))).into_response()
        }
        JwksAnswer::Raw(body) => ([("content-type", "application/json")], body).into_response(),
    }
}
