//! A tiny in-process Matrix homeserver for tests: one user (`ana` / `pw`), rooms with names,
//! topics and messages, and just the client-server endpoints Hearth uses.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

pub const USER: &str = "@ana:hearth.test";
pub const TOKEN: &str = "tok-ana";

#[derive(Debug, Clone, Default)]
pub struct MockRoom {
    pub name: Option<String>,
    pub topic: Option<String>,
    /// (event id, sender, body, Hearth payload)
    pub messages: Vec<(String, String, String, Option<Value>)>,
    pub invited: Vec<String>,
    pub direct: bool,
    pub power_users: BTreeMap<String, i64>,
    pub kicked: Vec<(String, Option<String>)>,
}

impl MockRoom {
    /// A message from someone else (for block and moderation tests).
    pub fn say(&mut self, sender: &str, body: &str) -> String {
        let id = format!("$ev{}", self.messages.len() + 1);
        self.messages.push((id.clone(), sender.into(), body.into(), None));
        id
    }
}

#[derive(Debug, Default)]
pub struct State {
    pub rooms: BTreeMap<String, MockRoom>,
    pub logins: usize,
    pub requests: Vec<String>,
    pub ignored: Option<Value>,
    /// (room, event, reason)
    pub reports: Vec<(String, String, Option<String>)>,
}

pub type Shared = Arc<Mutex<State>>;

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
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
    String::from_utf8_lossy(&out).to_string()
}

fn err(status: StatusCode, code: &str, msg: &str) -> Response {
    (status, axum::Json(json!({ "errcode": code, "error": msg }))).into_response()
}

fn ok(v: Value) -> Response {
    axum::Json(v).into_response()
}

async fn handle(st: Shared, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let path = uri.path().to_string();
    st.lock().unwrap().requests.push(format!("{method} {path}"));
    let seg: Vec<String> = path.trim_start_matches('/').split('/').map(decode).collect();
    let seg: Vec<&str> = seg.iter().map(String::as_str).collect();
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    match (method.as_str(), seg.as_slice()) {
        ("GET", ["_matrix", "client", "versions"]) => {
            return ok(json!({ "versions": ["v1.1", "v1.5", "v1.9", "v1.11", "v1.12"] }));
        }
        ("POST", ["_matrix", "client", _, "login"]) => {
            let user = body["identifier"]["user"].as_str().or(body["user"].as_str()).unwrap_or("");
            if (user == "ana" || user == USER) && body["password"] == "pw" {
                st.lock().unwrap().logins += 1;
                return ok(json!({ "user_id": USER, "access_token": TOKEN, "device_id": "HEARTHDEV" }));
            }
            return err(StatusCode::FORBIDDEN, "M_FORBIDDEN", "Invalid username or password");
        }
        ("GET", ["_matrix", "client", _, "login"]) => return ok(json!({ "flows": [{ "type": "m.login.password" }] })),
        _ => {}
    }
    let authed = headers.get("authorization").and_then(|h| h.to_str().ok()) == Some(&format!("Bearer {TOKEN}"));
    if !authed {
        return err(StatusCode::UNAUTHORIZED, "M_UNKNOWN_TOKEN", "Unknown token");
    }
    let mut s = st.lock().unwrap();
    match (method.as_str(), seg.as_slice()) {
        ("GET", ["_matrix", "client", _, "joined_rooms"]) => {
            ok(json!({ "joined_rooms": s.rooms.keys().collect::<Vec<_>>() }))
        }
        ("GET", ["_matrix", "client", _, "rooms", room, "state", "m.room.power_levels", ..]) => {
            let Some(r) = s.rooms.get(*room) else { return err(StatusCode::FORBIDDEN, "M_FORBIDDEN", "Not joined") };
            let mut users = json!({ USER: 100 });
            for (u, l) in &r.power_users {
                users[u] = json!(l);
            }
            ok(json!({ "users": users, "users_default": 0, "kick": 50, "redact": 50, "ban": 50 }))
        }
        ("PUT", ["_matrix", "client", _, "rooms", room, "state", "m.room.power_levels", ..]) => {
            let Some(r) = s.rooms.get_mut(*room) else {
                return err(StatusCode::FORBIDDEN, "M_FORBIDDEN", "Not joined");
            };
            r.power_users = body["users"]
                .as_object()
                .map(|m| {
                    m.iter()
                        .filter(|(k, _)| k.as_str() != USER)
                        .map(|(k, v)| (k.clone(), v.as_i64().unwrap_or(0)))
                        .collect()
                })
                .unwrap_or_default();
            ok(json!({ "event_id": "$pl" }))
        }
        ("POST", ["_matrix", "client", _, "rooms", room, "report", event]) => {
            let entry = (room.to_string(), event.to_string(), body["reason"].as_str().map(str::to_string));
            s.reports.push(entry);
            ok(json!({}))
        }
        ("POST", ["_matrix", "client", _, "rooms", room, "kick"]) => {
            let Some(r) = s.rooms.get_mut(*room) else {
                return err(StatusCode::FORBIDDEN, "M_FORBIDDEN", "Not joined");
            };
            r.kicked.push((
                body["user_id"].as_str().unwrap_or("").to_string(),
                body["reason"].as_str().map(str::to_string),
            ));
            ok(json!({}))
        }
        ("PUT", ["_matrix", "client", _, "rooms", room, "redact", event, _txn]) => {
            let Some(r) = s.rooms.get_mut(*room) else {
                return err(StatusCode::FORBIDDEN, "M_FORBIDDEN", "Not joined");
            };
            r.messages.retain(|m| m.0 != *event);
            ok(json!({ "event_id": "$redaction" }))
        }
        ("GET", ["_matrix", "client", _, "user", _, "account_data", "m.ignored_user_list"]) => match &s.ignored {
            Some(v) => ok(v.clone()),
            None => err(StatusCode::NOT_FOUND, "M_NOT_FOUND", "No account data"),
        },
        ("PUT", ["_matrix", "client", _, "user", _, "account_data", "m.ignored_user_list"]) => {
            s.ignored = Some(body);
            ok(json!({}))
        }
        ("GET", ["_matrix", "client", _, "rooms", room, "state", kind, ..]) => {
            let Some(r) = s.rooms.get(*room) else { return err(StatusCode::FORBIDDEN, "M_FORBIDDEN", "Not joined") };
            match (*kind, r.name.as_ref(), r.topic.as_ref()) {
                ("m.room.name", Some(n), _) => ok(json!({ "name": n })),
                ("m.room.topic", _, Some(t)) => ok(json!({ "topic": t })),
                _ => err(StatusCode::NOT_FOUND, "M_NOT_FOUND", "No such state"),
            }
        }
        ("PUT", ["_matrix", "client", _, "rooms", room, "send", "m.room.message", _txn]) => {
            let Some(r) = s.rooms.get_mut(*room) else {
                return err(StatusCode::FORBIDDEN, "M_FORBIDDEN", "Not joined");
            };
            let id = format!("$ev{}", r.messages.len() + 1);
            r.messages.push((
                id.clone(),
                USER.to_string(),
                body["body"].as_str().unwrap_or("").to_string(),
                body.get("org.hearth").cloned(),
            ));
            ok(json!({ "event_id": id }))
        }
        ("GET", ["_matrix", "client", _, "rooms", room, "messages"]) => {
            let Some(r) = s.rooms.get(*room) else { return err(StatusCode::FORBIDDEN, "M_FORBIDDEN", "Not joined") };
            let chunk: Vec<Value> = r
                .messages
                .iter()
                .enumerate()
                .rev()
                .map(|(i, (id, sender, b, h))| {
                    let mut content = json!({ "msgtype": "m.text", "body": b });
                    if let Some(h) = h {
                        content["org.hearth"] = h.clone();
                    }
                    json!({
                        "type": "m.room.message", "event_id": id, "sender": sender, "room_id": room,
                        "origin_server_ts": 1_763_000_000_000u64 + i as u64,
                        "content": content
                    })
                })
                .collect();
            ok(json!({ "chunk": chunk, "start": "t0", "end": "t1" }))
        }
        ("POST", ["_matrix", "client", _, "createRoom"]) => {
            let id = format!("!room{}:hearth.test", s.rooms.len() + 1);
            let invited = body["invite"]
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            s.rooms.insert(
                id.clone(),
                MockRoom {
                    name: body["name"].as_str().map(str::to_string),
                    topic: body["topic"].as_str().map(str::to_string),
                    invited,
                    direct: body["is_direct"].as_bool().unwrap_or(false),
                    ..Default::default()
                },
            );
            ok(json!({ "room_id": id }))
        }
        _ => err(StatusCode::NOT_FOUND, "M_UNRECOGNIZED", "Unrecognized request"),
    }
}

/// Start the mock on a random local port. Returns its base URL and shared state.
pub async fn spawn() -> (String, Shared) {
    let st: Shared = Arc::new(Mutex::new(State::default()));
    st.lock().unwrap().rooms.insert(
        "!coop:hearth.test".into(),
        MockRoom {
            name: Some("Hill Country Co-op".into()),
            topic: Some("Park days and field trips".into()),
            ..Default::default()
        },
    );
    let s2 = st.clone();
    let app = Router::new().fallback(move |m: Method, u: Uri, h: HeaderMap, b: Bytes| handle(s2.clone(), m, u, h, b));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, st)
}
