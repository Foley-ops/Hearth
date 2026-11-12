//! HTTP integration tests on random ports (local only, never the network).

use serde_json::{Value, json};

use super::*;

pub async fn spawn() -> (String, reqwest::Client) {
    let app = App::in_memory().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router(ServerState::new(app))).await.unwrap() });
    let client = reqwest::Client::builder().cookie_store(true).build().unwrap();
    (format!("http://{addr}"), client)
}

pub async fn post(c: &reqwest::Client, base: &str, cmd: &str, body: Value, csrf: Option<&str>) -> (u16, Value) {
    let mut req = c.post(format!("{base}/api/{cmd}")).json(&body);
    if let Some(t) = csrf {
        req = req.header("X-CSRF-Token", t);
    }
    let r = req.send().await.unwrap();
    let status = r.status().as_u16();
    (status, r.json().await.unwrap_or(Value::Null))
}

pub fn setup_body() -> Value {
    json!({ "guardianName": "Nick", "login": "nick", "password": "a long password", "householdName": "Demo Homeschool", "jurisdictionId": "US-TX", "timezone": "America/Chicago" })
}

#[tokio::test]
async fn setup_login_and_csrf() {
    let (base, c) = spawn().await;
    let (s, v) = post(&c, &base, "auth.setupGuardian", setup_body(), None).await;
    assert_eq!(s, 200, "{v}");
    assert!(v.get("_session").is_none(), "session id must not be in the body");
    let (s, v) = post(&c, &base, "auth.login", json!({ "login": "nick", "password": "a long password" }), None).await;
    assert_eq!(s, 200);
    let csrf = v["csrfToken"].as_str().unwrap().to_string();
    let student = json!({ "displayName": "Eli", "birthdate": "2015-09-01" });
    let (s, _) = post(&c, &base, "student.create", student.clone(), None).await;
    assert_eq!(s, 403, "no CSRF header must be rejected");
    let (s, _) = post(&c, &base, "student.create", student.clone(), Some("wrong")).await;
    assert_eq!(s, 403);
    let (s, v) = post(&c, &base, "student.create", student, Some(&csrf)).await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["displayName"], "Eli");
    let (s, v) = post(&c, &base, "nope.nothing", json!({}), Some(&csrf)).await;
    assert_eq!((s, v["error"]["code"].as_str()), (404, Some("not_found")));
    let (s, v) = post(&c, &base, "student.create", json!({ "displayName": "", "birthdate": "x" }), Some(&csrf)).await;
    assert_eq!((s, v["error"]["code"].as_str()), (422, Some("invalid")));
    let (s, _) = post(&c, &base, "auth.logout", json!({}), Some(&csrf)).await;
    assert_eq!(s, 200);
    let (_, st) = post(&c, &base, "auth.status", json!({}), None).await;
    assert_eq!(st["signedIn"], false);
}
