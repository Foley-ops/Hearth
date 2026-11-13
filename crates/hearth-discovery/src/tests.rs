use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::*;

fn app() -> Router {
    let mut st = AppState::new(Store::memory());
    st.trust_proxy = true;
    st.limits = Limits { searches_per_minute: 5, creates_per_hour: 3, writes_per_minute: 20 };
    router(st)
}

fn profile() -> Value {
    json!({
        "display_name": "Ana R.",
        "contact": "@ana:hearth.test",
        "area": { "state": "TX", "kind": "county", "name": "Travis County" },
        "age_bands": ["5-7", "8-10"],
        "approaches": ["classical"],
        "interests": ["Chess", "nature walks"],
        "bio": "Two kids, AoPS fans."
    })
}

async fn call(
    app: &Router,
    method: &str,
    uri: &str,
    body: Option<Value>,
    auth: Option<&str>,
    ip: &str,
) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri).header("x-forwarded-for", ip);
    if let Some(a) = auth {
        req = req.header("authorization", format!("Bearer {a}"));
    }
    let body = body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty);
    let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

#[tokio::test]
async fn publish_search_edit_and_delete() {
    let app = app();
    let (s, created) = call(&app, "POST", "/v1/profiles", Some(profile()), None, "10.0.0.1").await;
    assert_eq!(s, StatusCode::CREATED);
    let (id, secret) = (created["id"].as_str().unwrap().to_string(), created["secret"].as_str().unwrap().to_string());
    let (s, found) = call(
        &app,
        "GET",
        "/v1/search?state=TX&area=travis+county&age_band=8-10&interest=chess",
        None,
        None,
        "10.0.0.2",
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(found["profiles"][0]["display_name"], "Ana R.");
    assert!(found.to_string().find("secret").is_none(), "secrets never appear in search");
    let (_, none) = call(&app, "GET", "/v1/search?state=TX&approach=montessori", None, None, "10.0.0.2").await;
    assert_eq!(none["profiles"].as_array().unwrap().len(), 0);
    let mut edited = profile();
    edited["bio"] = json!("Now with a garden.");
    assert_eq!(
        call(&app, "PUT", &format!("/v1/profiles/{id}"), Some(edited.clone()), Some("wrong"), "10.0.0.1").await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(&app, "PUT", &format!("/v1/profiles/{id}"), Some(edited), Some(&secret), "10.0.0.1").await.0,
        StatusCode::OK
    );
    assert_eq!(
        call(&app, "DELETE", &format!("/v1/profiles/{id}"), None, None, "10.0.0.1").await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(&app, "DELETE", &format!("/v1/profiles/{id}"), None, Some(&secret), "10.0.0.1").await.0,
        StatusCode::NO_CONTENT
    );
    let (_, gone) = call(&app, "GET", "/v1/search?state=TX", None, None, "10.0.0.3").await;
    assert_eq!(gone["profiles"].as_array().unwrap().len(), 0);
}

/// The S221 check: no endpoint accepts precise coordinates (or an address or ZIP code).
#[tokio::test]
async fn no_endpoint_accepts_precise_coordinates() {
    let app = app();
    let (_, created) = call(&app, "POST", "/v1/profiles", Some(profile()), None, "10.1.0.1").await;
    let (id, secret) = (created["id"].as_str().unwrap().to_string(), created["secret"].as_str().unwrap().to_string());
    let precise: Vec<(&str, Value)> = vec![
        ("lat", json!(30.2672)),
        ("lng", json!(-97.7431)),
        ("latitude", json!(30.2672)),
        ("longitude", json!(-97.7431)),
        ("coordinates", json!([30.2672, -97.7431])),
        ("geo", json!({ "lat": 30.2, "lon": -97.7 })),
        ("zip", json!("78701")),
        ("postal_code", json!("78701")),
        ("address", json!("100 Congress Ave")),
    ];
    for (n, (k, v)) in precise.iter().enumerate() {
        for nest in [false, true] {
            let mut p = profile();
            if nest {
                p["area"][*k] = v.clone();
            } else {
                p[*k] = v.clone();
            }
            let (s, _) =
                call(&app, "POST", "/v1/profiles", Some(p.clone()), None, &format!("10.2.{n}.{}", u8::from(nest)))
                    .await;
            assert_eq!(s, StatusCode::BAD_REQUEST, "create accepted {k} (nested: {nest})");
            let (s, _) = call(&app, "PUT", &format!("/v1/profiles/{id}"), Some(p), Some(&secret), "10.3.0.1").await;
            assert_eq!(s, StatusCode::BAD_REQUEST, "update accepted {k} (nested: {nest})");
        }
        let (s, _) = call(&app, "GET", &format!("/v1/search?state=TX&{k}=1"), None, None, &format!("10.4.{n}.1")).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "search accepted {k}");
    }
    // Area names cannot smuggle numbers (ZIP codes, street numbers, decimal degrees).
    for name in ["78701", "30.2672,-97.7431", "100 Congress Ave"] {
        let mut p = profile();
        p["area"]["name"] = json!(name);
        assert_eq!(call(&app, "POST", "/v1/profiles", Some(p), None, "10.5.0.1").await.0, StatusCode::BAD_REQUEST);
    }
    let (s, _) = call(&app, "GET", "/v1/search?state=TX&area=78701", None, None, "10.6.0.1").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn validation_and_rate_limits() {
    let app = app();
    let mut p = profile();
    p["age_bands"] = json!(["9"]);
    assert_eq!(call(&app, "POST", "/v1/profiles", Some(p), None, "10.9.0.1").await.0, StatusCode::BAD_REQUEST);
    let mut p = profile();
    p["area"]["state"] = json!("Texas");
    assert_eq!(call(&app, "POST", "/v1/profiles", Some(p), None, "10.9.0.2").await.0, StatusCode::BAD_REQUEST);
    let mut p = profile();
    p["children"] = json!([{ "name": "Eli", "age": 10 }]);
    assert_eq!(
        call(&app, "POST", "/v1/profiles", Some(p), None, "10.9.0.3").await.0,
        StatusCode::BAD_REQUEST,
        "no per-child data"
    );
    // Searches: 5 per minute per client, then 429; another client is unaffected.
    for _ in 0..5 {
        assert_eq!(call(&app, "GET", "/v1/search?state=TX", None, None, "10.7.0.1").await.0, StatusCode::OK);
    }
    assert_eq!(call(&app, "GET", "/v1/search?state=TX", None, None, "10.7.0.1").await.0, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(call(&app, "GET", "/v1/search?state=TX", None, None, "10.7.0.2").await.0, StatusCode::OK);
    // New profiles: 3 per hour per client.
    for _ in 0..3 {
        assert_eq!(call(&app, "POST", "/v1/profiles", Some(profile()), None, "10.8.0.1").await.0, StatusCode::CREATED);
    }
    assert_eq!(
        call(&app, "POST", "/v1/profiles", Some(profile()), None, "10.8.0.1").await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        call(&app, "GET", "/v1/search", None, None, "10.7.0.3").await.0,
        StatusCode::BAD_REQUEST,
        "state is required"
    );
}

/// Runs only with `--features postgres` and `HEARTH_PG_URL` (CI's Postgres service).
#[cfg(feature = "postgres")]
#[tokio::test]
async fn postgres_store_round_trip() {
    let Ok(url) = std::env::var("HEARTH_PG_URL") else { return };
    let store = Store::postgres(&url).await.unwrap();
    let p: ProfileInput = serde_json::from_value(profile()).unwrap();
    let id = store.create(&p, "s3cret").await.unwrap();
    let q = Query { state: "TX".into(), interest: Some("chess".into()), ..Default::default() };
    assert!(store.search(&q).await.unwrap().iter().any(|x| x.id == id));
    assert!(store.delete(&id, "s3cret").await.unwrap());
}
