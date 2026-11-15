//! HTTP integration tests on random ports (local only, never the network).

use serde_json::{Value, json};

use super::*;

pub async fn spawn() -> (String, reqwest::Client) {
    spawn_with(None).await
}

pub async fn spawn_with(web_dir: Option<std::path::PathBuf>) -> (String, reqwest::Client) {
    let app = App::in_memory().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(ServerState { web_dir, ..ServerState::new(app) })).await.unwrap()
    });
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

#[tokio::test]
async fn spa_fallback_serves_index() {
    let dir = std::env::temp_dir().join(format!("hearth-web-{}", hearth_core::ids::new_id()));
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    std::fs::write(dir.join("index.html"), "<!doctype html><title>Hearth</title><div id=root></div>").unwrap();
    std::fs::write(dir.join("assets/app.js"), "console.log(1)").unwrap();
    let (base, c) = spawn_with(Some(dir.clone())).await;
    let r = c.get(format!("{base}/week")).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert!(r.text().await.unwrap().contains("<title>Hearth</title>"));
    let js = c.get(format!("{base}/assets/app.js")).send().await.unwrap().text().await.unwrap();
    assert_eq!(js, "console.log(1)");
    let api = c.post(format!("{base}/api/auth.status")).json(&json!({})).send().await.unwrap();
    assert_eq!(api.status(), 200);
    let _ = std::fs::remove_dir_all(dir);
}

/// The bundled Atkinson Hyperlegible (ADR-169): Vite copies `web/public` into `web/dist`, and the
/// server serves those files as fonts, with their license, from this Hearth (never a CDN).
#[tokio::test]
async fn bundled_font_and_license_are_served() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/public/fonts/atkinson-hyperlegible");
    let dir = std::env::temp_dir().join(format!("hearth-web-{}", hearth_core::ids::new_id()));
    let fonts = dir.join("fonts/atkinson-hyperlegible");
    std::fs::create_dir_all(&fonts).unwrap();
    std::fs::write(dir.join("index.html"), "<!doctype html><title>Hearth</title><div id=root></div>").unwrap();
    let files = ["Regular", "Italic", "Bold", "BoldItalic"].map(|f| format!("AtkinsonHyperlegible-{f}.ttf"));
    for f in files.iter().map(String::as_str).chain(["OFL.txt"]) {
        std::fs::copy(src.join(f), fonts.join(f)).unwrap_or_else(|e| panic!("web/public font file {f}: {e}"));
    }
    let (base, c) = spawn_with(Some(dir.clone())).await;
    for f in &files {
        let r = c.get(format!("{base}/fonts/atkinson-hyperlegible/{f}")).send().await.unwrap();
        assert_eq!(r.status(), 200, "{f}");
        assert_eq!(r.headers()["content-type"], "font/ttf", "{f}");
        let bytes = r.bytes().await.unwrap();
        assert_eq!(&bytes[..4], &[0, 1, 0, 0], "{f} is a TrueType file");
        assert_eq!(bytes.len() as u64, std::fs::metadata(src.join(f)).unwrap().len(), "{f}");
    }
    let r = c.get(format!("{base}/fonts/atkinson-hyperlegible/OFL.txt")).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert!(r.text().await.unwrap().contains("SIL OPEN FONT LICENSE Version 1.1"));
    let _ = std::fs::remove_dir_all(dir);
}

/// `POST /mcp` is mounted next to the API: the SPA fallback never answers it, and it is behind
/// the bearer guard even for a signed-in browser (its session cookie is not an MCP credential).
#[tokio::test]
async fn mcp_is_mounted_before_the_spa_fallback() {
    let dir = std::env::temp_dir().join(format!("hearth-web-{}", hearth_core::ids::new_id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("index.html"), "<!doctype html><title>Hearth</title><div id=root></div>").unwrap();
    let (base, c) = spawn_with(Some(dir.clone())).await;
    let csrf = signed_in(&base, &c).await;
    let r = c
        .post(format!("{base}/mcp"))
        .header("Accept", "application/json, text/event-stream")
        .header("X-CSRF-Token", &csrf)
        .json(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401, "no bearer token, even with a session cookie");
    assert!(r.headers()["www-authenticate"].to_str().unwrap().starts_with("Bearer"));
    let r = c.get(format!("{base}/mcp")).send().await.unwrap();
    let html = r.headers().get("content-type").is_some_and(|t| t.to_str().unwrap().starts_with("text/html"));
    assert!(!html, "GET /mcp is not the web app");
    assert_eq!(r.status(), 401);
    let r = c.post(format!("{base}/mcp")).header("Origin", "https://evil.example").send().await.unwrap();
    assert_eq!(r.status(), 403);
    // The OAuth protected-resource metadata (S311) is never the web app either: off by default.
    for path in ["/.well-known/oauth-protected-resource", "/.well-known/oauth-protected-resource/mcp"] {
        let r = c.get(format!("{base}{path}")).send().await.unwrap();
        assert_eq!(r.status(), 404, "{path}");
        assert!(r.headers()["content-type"].to_str().unwrap().starts_with("application/json"), "{path}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

async fn signed_in(base: &str, c: &reqwest::Client) -> String {
    let (_, v) = post(c, base, "auth.setupGuardian", setup_body(), None).await;
    v["csrfToken"].as_str().unwrap().to_string()
}

async fn upload_bytes(
    c: &reqwest::Client,
    base: &str,
    csrf: &str,
    bytes: Vec<u8>,
    name: &str,
    mime: &str,
    note_id: &str,
) -> (u16, Value) {
    let part = reqwest::multipart::Part::bytes(bytes).file_name(name.to_string()).mime_str(mime).unwrap();
    let form = reqwest::multipart::Form::new()
        .text("ownerType", "note")
        .text("ownerId", note_id.to_string())
        .part("file", part);
    let r = c.post(format!("{base}/api/upload")).header("X-CSRF-Token", csrf).multipart(form).send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

#[tokio::test]
async fn upload_png_and_reject_disguised_exe() {
    let (base, c) = spawn().await;
    let csrf = signed_in(&base, &c).await;
    let (_, eli) =
        post(&c, &base, "student.create", json!({ "displayName": "Eli", "birthdate": "2015-09-01" }), Some(&csrf))
            .await;
    let (_, note) =
        post(&c, &base, "note.create", json!({ "studentId": eli["id"], "body": "Photo" }), Some(&csrf)).await;
    let n = note["id"].as_str().unwrap().to_string();
    let png = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/uploads/tiny.png")).unwrap();
    let (s, v) = upload_bytes(&c, &base, &csrf, png.clone(), "tiny.png", "image/png", &n).await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["mime"], "image/png");
    let got = c.get(format!("{base}/api/attachment/{}", v["id"].as_str().unwrap())).send().await.unwrap();
    assert_eq!(got.bytes().await.unwrap().to_vec(), png);
    let exe = vec![0x4d, 0x5a, 0x90, 0x00, 0x03, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0xff, 0xff, 0x00, 0x00];
    let (s, v) = upload_bytes(&c, &base, &csrf, exe, "photo.png", "image/png", &n).await;
    assert_eq!(s, 422, "{v}");
    let (s, _) = upload_bytes(&c, &base, "bad-token", vec![1, 2, 3], "x.png", "image/png", &n).await;
    assert_eq!(s, 403);
}

/// A student can download their own attachment but never a sibling's.
#[tokio::test]
async fn sibling_attachments_are_not_downloadable() {
    let (base, g) = spawn().await;
    let csrf = signed_in(&base, &g).await;
    let mut ids = Vec::new();
    for (name, birth, pin) in [("Eli", "2015-09-01", "1111"), ("June", "2020-03-01", "2222")] {
        let (_, s) =
            post(&g, &base, "student.create", json!({ "displayName": name, "birthdate": birth }), Some(&csrf)).await;
        let id = s["id"].as_str().unwrap().to_string();
        let (st, v) = post(&g, &base, "student.setPin", json!({ "id": id, "pin": pin }), Some(&csrf)).await;
        assert_eq!(st, 200, "{v}");
        ids.push(id);
    }
    let (_, book) = post(&g, &base, "book.create", json!({ "title": "Heidi", "kind": "reading" }), Some(&csrf)).await;
    let (_, entry) = post(
        &g,
        &base,
        "reading.start",
        json!({ "studentId": ids[0], "bookId": book["id"], "startedOn": "2026-11-10" }),
        Some(&csrf),
    )
    .await;
    let png = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/uploads/tiny.png")).unwrap();
    let part = reqwest::multipart::Part::bytes(png.clone()).file_name("narration.png").mime_str("image/png").unwrap();
    let form = reqwest::multipart::Form::new()
        .text("ownerType", "reading_entry")
        .text("ownerId", entry["id"].as_str().unwrap().to_string())
        .part("file", part);
    let r = g.post(format!("{base}/api/upload")).header("X-CSRF-Token", &csrf).multipart(form).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let att: Value = r.json().await.unwrap();
    let url = format!("{base}/api/attachment/{}", att["id"].as_str().unwrap());

    let as_student = |id: String, pin: &'static str| {
        let base = base.clone();
        async move {
            let c = reqwest::Client::builder().cookie_store(true).build().unwrap();
            let (s, v) = post(&c, &base, "auth.loginStudentPin", json!({ "studentId": id, "pin": pin }), None).await;
            assert_eq!(s, 200, "{v}");
            c
        }
    };
    let june = as_student(ids[1].clone(), "2222").await;
    let r = june.get(&url).send().await.unwrap();
    assert_eq!(r.status(), 403, "a sibling must not download Eli's file");
    let eli = as_student(ids[0].clone(), "1111").await;
    let r = eli.get(&url).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.bytes().await.unwrap().to_vec(), png);
    let anon = reqwest::Client::new().get(&url).send().await.unwrap();
    assert_eq!(anon.status(), 403);

    // S223: a student session gets 403 on every community path, pages and commands alike.
    for c in [&eli, &june] {
        for path in ["/community", "/community/", "/community/rooms/x", "/community/settings"] {
            assert_eq!(c.get(format!("{base}{path}")).send().await.unwrap().status(), 403, "{path}");
        }
        let st: Value =
            c.post(format!("{base}/api/auth.status")).json(&json!({})).send().await.unwrap().json().await.unwrap();
        let csrf = st["me"]["csrfToken"].as_str().unwrap().to_string();
        for cmd in hearth_api::registry().names().into_iter().filter(|n| hearth_api::registry::is_community(n)) {
            let (s, _) = post(c, &base, cmd, json!({}), Some(&csrf)).await;
            assert_eq!(s, 403, "{cmd}");
        }
    }
    assert_ne!(g.get(format!("{base}/community")).send().await.unwrap().status(), 403, "guardians are not refused");
}

/// A calendar app subscribes with only the token; rotating the token cuts it off.
#[tokio::test]
async fn ics_feed_by_token() {
    let (base, c) = spawn().await;
    let csrf = signed_in(&base, &c).await;
    let (_, eli) =
        post(&c, &base, "student.create", json!({ "displayName": "Eli", "birthdate": "2015-09-01" }), Some(&csrf))
            .await;
    let (_, cats) = post(&c, &base, "category.list", json!({}), Some(&csrf)).await;
    let together = cats.as_array().unwrap().iter().find(|c| c["kind"] == "together").unwrap()["id"].clone();
    let block = json!({ "title": "Read-aloud", "categoryId": together, "startAt": "2026-11-09T15:00:00Z",
        "durationMin": 30, "rrule": "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR", "together": true });
    let (s, v) = post(&c, &base, "schedule.createBlock", block, Some(&csrf)).await;
    assert_eq!(s, 200, "{v}");
    let (_, feed) =
        post(&c, &base, "calendar.icsUrl", json!({ "scope": "student", "studentId": eli["id"] }), Some(&csrf)).await;
    let path = feed["path"].as_str().unwrap().to_string();

    // No cookies: a calendar app.
    let app = reqwest::Client::new();
    let r = app.get(format!("{base}{path}")).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert!(r.headers()["content-type"].to_str().unwrap().starts_with("text/calendar"));
    let body = r.text().await.unwrap();
    assert!(body.starts_with("BEGIN:VCALENDAR"));
    assert!(body.contains("SUMMARY:Read-aloud") && body.contains("RRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR"));

    let (_, rotated) =
        post(&c, &base, "calendar.rotateIcsToken", json!({ "scope": "student", "studentId": eli["id"] }), Some(&csrf))
            .await;
    assert_eq!(app.get(format!("{base}{path}")).send().await.unwrap().status(), 404);
    assert_eq!(app.get(format!("{base}{}", rotated["path"].as_str().unwrap())).send().await.unwrap().status(), 200);
    assert_eq!(app.get(format!("{base}/ics/nope.ics")).send().await.unwrap().status(), 404);
}

/// S210: Docker isn't available on every build machine, so the Dockerfile is checked here (CI
/// also runs `docker build`).
#[test]
fn dockerfile_is_well_formed() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = std::fs::read_to_string(root.join("Dockerfile")).unwrap();
    const KNOWN: [&str; 12] = [
        "FROM",
        "WORKDIR",
        "COPY",
        "RUN",
        "ENV",
        "VOLUME",
        "EXPOSE",
        "USER",
        "HEALTHCHECK",
        "ENTRYPOINT",
        "CMD",
        "ARG",
    ];
    let mut stages = Vec::new();
    let mut env = Vec::new();
    let mut continued = false;
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if !continued {
            let word = l.split_whitespace().next().unwrap();
            assert!(KNOWN.contains(&word), "unknown instruction: {l}");
            if word == "FROM" {
                stages.push(l.rsplit(' ').next().unwrap().to_string());
            }
            if let Some(from) = l.strip_prefix("COPY --from=") {
                let stage = from.split_whitespace().next().unwrap();
                assert!(stages.iter().any(|s| s == stage), "COPY from unknown stage {stage}");
            }
        }
        if l.starts_with("ENV ") || continued && l.contains('=') {
            env.extend(l.trim_start_matches("ENV ").trim_end_matches('\\').split_whitespace().map(str::to_string));
        }
        continued = l.ends_with('\\');
    }
    assert_eq!(stages, ["web", "server", "runtime"]);
    // The ENV names map onto real config keys.
    let lookup = |k: &str| env.iter().find_map(|kv| kv.strip_prefix(&format!("{k}=")).map(str::to_string));
    let config = hearth_core::config::Config::from_toml_with_env("", &lookup).unwrap();
    assert_eq!((config.server.bind.as_str(), config.server.port), ("0.0.0.0", 8737));
    assert_eq!(config.storage.data_dir, "/data");
    assert!(text.contains(&format!("EXPOSE {}", config.server.port)));
    let compose = std::fs::read_to_string(root.join("docker-compose.yml")).unwrap();
    assert!(compose.contains("8737:8737") && compose.contains("hearth-data:/data"));
}

#[tokio::test]
async fn healthz_reports_version() {
    let (base, c) = spawn().await;
    let v: Value = c.get(format!("{base}/healthz")).send().await.unwrap().json().await.unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["version"], env!("CARGO_PKG_VERSION"));
}

#[tokio::test]
async fn start_and_stop_twice_on_random_ports() {
    for _ in 0..2 {
        let app = App::in_memory().await;
        let mut config = app.config.clone();
        config.server.port = 0;
        let app = App::new(app.pool.clone(), config);
        let handle = start(app).await.unwrap();
        let url = handle.url();
        let ok = reqwest::get(format!("{url}/healthz")).await.unwrap();
        assert_eq!(ok.status(), 200);
        handle.stop().await;
        assert!(reqwest::get(format!("{url}/healthz")).await.is_err(), "server must be stopped");
    }
}

/// S343: `ai.run` takes photo-sized bodies (contents-page photos ride inline), up to its own
/// limit; every other command keeps the 2 MB default.
#[tokio::test]
async fn ai_run_takes_photo_sized_bodies() {
    let (base, c) = spawn().await;
    let csrf = signed_in(&base, &c).await;
    let body = |n: usize| {
        let photo = "A".repeat(n);
        json!({ "feature": "toc_to_structure", "input": { "textbookId": "nope", "photos": [photo] } })
    };
    let (s, v) = post(&c, &base, "ai.run", body(3 * 1024 * 1024), Some(&csrf)).await;
    assert_ne!(s, 413, "{v}");
    assert!(v["error"]["code"].is_string(), "the command answered: {v}");
    let (s, _) = post(&c, &base, "ai.run", body(AI_RUN_LIMIT + 1), Some(&csrf)).await;
    assert_eq!(s, 413);
    let (s, _) = post(&c, &base, "student.create", body(3 * 1024 * 1024), Some(&csrf)).await;
    assert_eq!(s, 413, "other commands keep the default limit");
}

/// S352: a minute of dictation (about 2.6 MB of base64 WAV) fits `helper.dictate`'s own limit.
#[tokio::test]
async fn dictation_takes_a_minute_of_audio() {
    let (base, c) = spawn().await;
    let csrf = signed_in(&base, &c).await;
    let body = |n: usize| json!({ "audioBase64": "A".repeat(n), "field": "typed" });
    let (s, v) = post(&c, &base, "helper.dictate", body(3 * 1024 * 1024), Some(&csrf)).await;
    assert_ne!(s, 413, "{v}");
    assert!(v["error"]["code"].is_string(), "the command answered (a guardian is refused): {v}");
    let (s, _) = post(&c, &base, "helper.dictate", body(SPEECH_LIMIT + 1), Some(&csrf)).await;
    assert_eq!(s, 413);
}

/// S355: a minute of voice typing fits `a11y.voiceType`'s own limit too.
#[tokio::test]
async fn voice_typing_takes_a_minute_of_audio() {
    let (base, c) = spawn().await;
    let csrf = signed_in(&base, &c).await;
    let body = |n: usize| json!({ "audioBase64": "A".repeat(n), "field": "comment" });
    let (s, v) = post(&c, &base, "a11y.voiceType", body(3 * 1024 * 1024), Some(&csrf)).await;
    assert_ne!(s, 413, "{v}");
    assert!(v["error"]["code"].is_string(), "the command answered (voice typing is off): {v}");
    let (s, _) = post(&c, &base, "a11y.voiceType", body(SPEECH_LIMIT + 1), Some(&csrf)).await;
    assert_eq!(s, 413);
}

/// S356: a student never connects to MCP. Her signed-in session is not a credential, a revoked or
/// never-issued token is refused, and she can't make a connection; the guardian's live token is
/// served, so the refusals are about who asks. (The stdio server takes only guardian-issued tokens:
/// `hearth-mcp` `tests/stdio.rs`.)
#[tokio::test]
async fn students_never_connect_to_mcp() {
    let (base, g) = spawn().await;
    let csrf = signed_in(&base, &g).await;
    let (_, eli) =
        post(&g, &base, "student.create", json!({ "displayName": "Eli", "birthdate": "2015-09-01" }), Some(&csrf))
            .await;
    let eli = eli["id"].as_str().unwrap().to_string();
    let (s, v) = post(&g, &base, "student.setPin", json!({ "id": eli, "pin": "1111" }), Some(&csrf)).await;
    assert_eq!(s, 200, "{v}");
    let conn = json!({ "appName": "Desk app", "scope": "read", "transport": "http" });
    let (s, live) = post(&g, &base, "mcp.connection.create", conn.clone(), Some(&csrf)).await;
    assert_eq!(s, 200, "{live}");
    let live = live["token"].as_str().unwrap().to_string();
    let (_, gone) = post(&g, &base, "mcp.connection.create", conn.clone(), Some(&csrf)).await;
    let (s, _) = post(&g, &base, "mcp.connection.revoke", json!({ "id": gone["connection"]["id"] }), Some(&csrf)).await;
    assert_eq!(s, 200);
    let revoked = gone["token"].as_str().unwrap().to_string();

    let mcp = |c: &reqwest::Client, bearer: Option<&str>| {
        let mut req = c
            .post(format!("{base}/mcp"))
            .header("Accept", "application/json, text/event-stream")
            .header("Content-Type", "application/json")
            .header("MCP-Protocol-Version", "2025-11-25")
            .body(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#);
        if let Some(t) = bearer {
            req = req.header("Authorization", format!("Bearer {t}"));
        }
        req
    };
    let app = reqwest::Client::new();
    assert_eq!(mcp(&app, Some(&live)).send().await.unwrap().status(), 200, "the guardian's live token is served");

    let student = reqwest::Client::builder().cookie_store(true).build().unwrap();
    let (s, v) = post(&student, &base, "auth.loginStudentPin", json!({ "studentId": eli, "pin": "1111" }), None).await;
    assert_eq!(s, 200, "{v}");
    let never = format!("{}{}", hearth_core::mcp::connections::TOKEN_PREFIX, "0".repeat(64));
    for bearer in [None, Some(revoked.as_str()), Some(never.as_str())] {
        let status = mcp(&student, bearer).send().await.unwrap().status().as_u16();
        assert!(matches!(status, 401 | 403), "{bearer:?}: {status}");
    }
    let st: Value =
        student.post(format!("{base}/api/auth.status")).json(&json!({})).send().await.unwrap().json().await.unwrap();
    let student_csrf = st["me"]["csrfToken"].as_str().unwrap().to_string();
    for (cmd, body) in [("mcp.connection.create", conn), ("mcp.connection.list", json!({}))] {
        let (s, v) = post(&student, &base, cmd, body, Some(&student_csrf)).await;
        assert_eq!(s, 403, "{cmd}: {v}");
    }
}
