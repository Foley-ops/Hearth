//! Attached files in the desktop app (S387, ADR-199).
//!
//! The browser version serves an attachment at `/api/attachment/<id>`; the desktop window has no
//! HTTP server, so it asks for `hearth-file://localhost/<id>` instead (`http://hearth-file.localhost/<id>`
//! on Windows, where Tauri maps custom schemes onto `http`). The protocol answers with the same
//! authorization as the server's route: the file must be one the window's signed-in person may see,
//! so a student's window gets only that student's own work.
//!
//! Opening a file (a link to it, with or without `target="_blank"`) opens a viewer window inside
//! Hearth: no page, no IPC, no downloads, and no way to go anywhere but that one file. The viewer
//! shows the file as the person who opened it. It closes when that person's window closes, and when
//! that window signs out or someone else signs in there.

use hearth_core::attachments::Attachment;
use hearth_core::auth::session;
use hearth_core::{CoreError, CoreResult};
use tauri::Url;
use tauri::http::{Response, StatusCode, header};

use crate::bridge::DesktopState;

/// The custom URI scheme the desktop window loads attachments from.
pub const SCHEME: &str = "hearth-file";
/// Viewer windows are labelled `file-<n>`.
pub const VIEWER_PREFIX: &str = "file-";

/// An open viewer window: who opened it (the window whose session it uses), the session that window
/// had then, and the one file it shows. When the opener's session changes (signing out, another
/// person signing in), the viewer is closed and reads nothing more.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Viewer {
    pub opener: String,
    pub session: Option<String>,
    pub attachment_id: String,
}

/// Whether a viewer window can show a file of this type. The Windows and Linux webviews can't show
/// HEIC photos; a viewer says so instead of saving the file somewhere.
pub fn viewer_shows(mime: &str) -> bool {
    mime != "image/heic" || cfg!(any(target_os = "macos", target_os = "ios"))
}

/// What a viewer says about a photo it can't show.
pub const CANT_SHOW_HEIC: &str =
    "Hearth can't show HEIC photos on this computer. Export the record to get the photo as a file.";

/// The attachment id an address asks for, if it is one of this protocol's addresses:
/// `hearth-file://localhost/<id>` (macOS, Linux) or `http(s)://hearth-file.localhost/<id>` (Windows).
/// The id is one path segment of letters and digits; anything else is not an attachment address.
pub fn attachment_id(url: &Url) -> Option<String> {
    let ours = match url.scheme() {
        SCHEME => url.host_str() == Some("localhost"),
        "http" | "https" => url.host_str() == Some(&format!("{SCHEME}.localhost")),
        _ => false,
    };
    if !ours || url.port().is_some() || url.query().is_some() || !url.username().is_empty() {
        return None;
    }
    let id = url.path().strip_prefix('/')?;
    let valid = !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric());
    valid.then(|| id.to_string())
}

/// Whether `origin` (a request's `Origin` header) is one of the app's own pages, which may read a
/// file with `fetch` (the guardian's review page turns a recording into text this way).
pub fn app_origin(origin: &str) -> bool {
    let Ok(u) = Url::parse(origin) else { return false };
    matches!(u.scheme(), "tauri" | "http" | "https")
        && matches!(u.host_str(), Some("localhost") | Some("tauri.localhost"))
}

/// One attachment and its bytes, for the window `label`. A viewer window reads as the window that
/// opened it, and only its own file.
pub async fn load(state: &DesktopState, label: &str, id: &str) -> CoreResult<(Attachment, Vec<u8>)> {
    let viewer = state.viewers.lock().expect("viewers").get(label).cloned();
    let sid = match &viewer {
        Some(v) if v.attachment_id != id => return Err(CoreError::forbidden("This window shows another file")),
        Some(v) => {
            let now = state.session_of(&v.opener);
            if now != v.session {
                return Err(CoreError::forbidden("Someone else is signed in now"));
            }
            now
        }
        None => state.session_of(label),
    };
    let sid = sid.ok_or_else(|| CoreError::forbidden("Sign in to open this file"))?;
    let validated = session::validate(&state.app.pool, &sid)
        .await
        .map_err(|_| CoreError::forbidden("Sign in to open this file"))?;
    let a = hearth_core::attachments::get(&state.app.pool, &validated.actor, id).await?;
    if viewer.is_some() && !viewer_shows(&a.mime) {
        return Err(CoreError::Unavailable(CANT_SHOW_HEIC.into()));
    }
    let bytes = state.app.blobs_for(&a.household_id).get(&a.blob_hash)?;
    Ok((a, bytes))
}

/// The protocol's answer: the file with its stored type, or a short plain-text refusal. A file is
/// readable by `fetch` only from the app's own pages.
pub fn response(loaded: CoreResult<(Attachment, Vec<u8>)>, origin: Option<&str>) -> Response<Vec<u8>> {
    let (status, mime, body) = match loaded {
        Ok((a, bytes)) => (StatusCode::OK, a.mime, bytes),
        Err(e) => {
            let (status, words) = match e {
                CoreError::NotFound(_) => (StatusCode::NOT_FOUND, "This file isn't in Hearth any more.".to_string()),
                CoreError::Forbidden(_) => (StatusCode::FORBIDDEN, "This window can't open that file.".to_string()),
                CoreError::Unavailable(m) => (StatusCode::UNSUPPORTED_MEDIA_TYPE, m),
                _ => (StatusCode::INTERNAL_SERVER_ERROR, "Hearth couldn't open this file.".to_string()),
            };
            (status, "text/plain; charset=utf-8".to_string(), words.into_bytes())
        }
    };
    let mut r = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CACHE_CONTROL, "private, no-store");
    if let Some(o) = origin.filter(|o| app_origin(o)) {
        r = r.header(header::ACCESS_CONTROL_ALLOW_ORIGIN, o).header(header::VARY, "Origin");
    }
    r.body(body).expect("a valid response")
}

/// A viewer for file `id` opened from `opener`: `(label, true)` for a new one, recorded now with the
/// opener's current session, or `(label, false)` for one already open (or still being built) to
/// bring forward. One lock covers the check and the insert, so two quick clicks open one window.
pub fn claim_viewer(state: &DesktopState, opener: &str, id: &str) -> (String, bool) {
    let session = state.session_of(opener);
    let mut viewers = state.viewers.lock().expect("viewers");
    if let Some((label, _)) =
        viewers.iter().find(|(_, v)| v.opener == opener && v.attachment_id == id && v.session == session)
    {
        return (label.clone(), false);
    }
    let label = format!("{VIEWER_PREFIX}{}", state.next_window());
    viewers.insert(label.clone(), Viewer { opener: opener.to_string(), session, attachment_id: id.to_string() });
    (label, true)
}

/// Viewers whose opener is no longer signed in as it was when they opened (signed out, or someone
/// else signed in): forgotten here and returned so their windows can be closed.
pub fn stale_viewers(state: &DesktopState) -> Vec<String> {
    let sessions = state.sessions.lock().expect("sessions").clone();
    let mut viewers = state.viewers.lock().expect("viewers");
    let stale: Vec<String> =
        viewers.iter().filter(|(_, v)| sessions.get(&v.opener) != v.session.as_ref()).map(|(l, _)| l.clone()).collect();
    for l in &stale {
        viewers.remove(l);
    }
    stale
}

/// Forget a closed window: if it was a viewer, drop it; if it opened viewers, return their labels
/// so they can be closed with it.
pub fn window_closed(state: &DesktopState, label: &str) -> Vec<String> {
    let mut viewers = state.viewers.lock().expect("viewers");
    viewers.remove(label);
    let orphans: Vec<String> = viewers.iter().filter(|(_, v)| v.opener == label).map(|(l, _)| l.clone()).collect();
    for l in &orphans {
        viewers.remove(l);
    }
    orphans
}

/// Open (or bring forward) a viewer window for the file at `url`, opened from window `opener`.
/// Runs on the async runtime: building a window from a navigation callback can deadlock on Windows.
#[cfg(desktop)]
pub fn open_viewer<R: tauri::Runtime>(app: &tauri::AppHandle<R>, opener: &str, url: Url) {
    use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};
    let Some(id) = attachment_id(&url) else { return };
    let (app, opener) = (app.clone(), opener.to_string());
    tauri::async_runtime::spawn(async move {
        let state = app.state::<DesktopState>();
        let (label, new) = claim_viewer(&state, &opener, &id);
        if !new {
            // Bring it forward; if it is still being built, it will appear on its own.
            if let Some(w) = app.get_webview_window(&label) {
                let _ = w.set_focus();
            }
            return;
        }
        let title = match load(&state, &label, &id).await {
            Ok((a, _)) => format!("Hearth · {}", a.original_name.unwrap_or_else(|| "Attached file".into())),
            Err(_) => "Hearth · Attached file".to_string(),
        };
        let webview_url = match url.scheme() {
            "http" | "https" => WebviewUrl::External(url),
            _ => WebviewUrl::CustomProtocol(url),
        };
        let only = id.clone();
        let built = WebviewWindowBuilder::new(&app, &label, webview_url)
            .title(title)
            .inner_size(960.0, 1000.0)
            // Only this file: no links out of it, no new windows.
            .on_navigation(move |u| attachment_id(u).as_deref() == Some(only.as_str()))
            .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
            // Nothing is saved to the computer from a viewer; a file it can't show says so instead.
            .on_download(|_, _| false)
            .build();
        if let Err(e) = built {
            state.viewers.lock().expect("viewers").remove(&label);
            tracing::warn!("could not open a file window: {e}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::{MAIN, bridge};
    use hearth_api::App;
    use hearth_core::auth::{Actor, Role, users};
    use hearth_core::students::NewStudent;
    use serde_json::json;

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn the_protocols_addresses_name_one_attachment() {
        for (s, id) in [
            ("hearth-file://localhost/01JF8ZQ3K2", "01JF8ZQ3K2"),
            ("http://hearth-file.localhost/01JF8ZQ3K2", "01JF8ZQ3K2"),
            ("https://hearth-file.localhost/abc123", "abc123"),
        ] {
            assert_eq!(attachment_id(&url(s)).as_deref(), Some(id), "{s}");
        }
        for s in [
            "hearth-file://localhost/",
            "hearth-file://localhost/a/b",
            "hearth-file://localhost/a%2Fb",
            "hearth-file://localhost/..%2Fsecret",
            "hearth-file://other/abc",
            "hearth-file://localhost/abc?x=1",
            "http://hearth-file.localhost:8080/abc",
            "http://user@hearth-file.localhost/abc",
            "http://hearth-file.localhost.example.org/abc",
            "http://tauri.localhost/api/attachment/abc",
            "tauri://localhost/abc",
            "asset://localhost/abc",
            "file:///C:/abc",
            "https://example.org/abc",
        ] {
            assert_eq!(attachment_id(&url(s)), None, "{s}");
        }
        let long = format!("hearth-file://localhost/{}", "a".repeat(65));
        assert_eq!(attachment_id(&url(&long)), None);
    }

    /// The web page builds its file addresses with Tauri's `convertFileSrc` and this scheme's name.
    #[test]
    fn the_web_page_asks_for_this_scheme() {
        let call_ts = include_str!("../../../web/src/api/call.ts");
        assert!(call_ts.contains(&format!("convertFileSrc(id, '{SCHEME}')")), "web/src/api/call.ts");
    }

    #[test]
    fn only_the_apps_own_pages_may_fetch_a_file() {
        for o in ["tauri://localhost", "http://tauri.localhost", "https://tauri.localhost", "http://localhost:5173"] {
            assert!(app_origin(o), "{o}");
        }
        for o in ["https://example.org", "http://hearth-file.localhost", "null", "file://", ""] {
            assert!(!app_origin(o), "{o}");
        }
    }

    fn attachment(mime: &str) -> Attachment {
        Attachment {
            id: "f1".into(),
            household_id: "h".into(),
            owner_type: "note".into(),
            owner_id: "n".into(),
            blob_hash: "x".into(),
            mime: mime.into(),
            bytes: 3,
            original_name: Some("page.pdf".into()),
            created_at: "2026-12-03T00:00:00Z".into(),
        }
    }

    #[test]
    fn the_answer_carries_the_stored_type_and_never_sniffs() {
        let r = response(Ok((attachment("application/pdf"), b"%PD".to_vec())), None);
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(r.headers()[header::CONTENT_TYPE], "application/pdf");
        assert_eq!(r.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(r.body(), b"%PD");
        assert!(r.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN).is_none());

        let r = response(Ok((attachment("audio/webm"), vec![1])), Some("http://tauri.localhost"));
        assert_eq!(r.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN], "http://tauri.localhost");
        let r = response(Ok((attachment("audio/webm"), vec![1])), Some("https://example.org"));
        assert!(r.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN).is_none());

        for (e, status) in [
            (CoreError::not_found("attachment"), StatusCode::NOT_FOUND),
            (CoreError::forbidden("no"), StatusCode::FORBIDDEN),
            (CoreError::internal("disk"), StatusCode::INTERNAL_SERVER_ERROR),
            (CoreError::Unavailable(CANT_SHOW_HEIC.into()), StatusCode::UNSUPPORTED_MEDIA_TYPE),
        ] {
            let r = response(Err(e), None);
            assert_eq!(r.status(), status);
            assert_eq!(r.headers()[header::CONTENT_TYPE], "text/plain; charset=utf-8");
            assert_eq!(r.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        }
        let r = response(Err(CoreError::Unavailable(CANT_SHOW_HEIC.into())), None);
        assert_eq!(r.body(), CANT_SHOW_HEIC.as_bytes(), "the viewer says why it shows nothing");
    }

    struct Home {
        state: DesktopState,
        guardian: Actor,
        students: Vec<String>,
    }

    async fn home() -> Home {
        let dir = std::env::temp_dir().join(format!("hearth-desktop-{}", hearth_core::ids::new_id()));
        let state = DesktopState::new(App::in_memory().await, &dir);
        let setup = json!({ "guardianName": "Nick", "login": "nick", "password": "a long password", "householdName": "Home", "jurisdictionId": "US-TX", "timezone": "America/Chicago" });
        bridge(&state, MAIN, "auth.setupGuardian", setup).await.unwrap();
        let me = bridge(&state, MAIN, "auth.me", json!({})).await.unwrap();
        let guardian = Actor {
            user_id: me["user"]["id"].as_str().unwrap().into(),
            role: Role::Guardian,
            household_id: me["household"]["id"].as_str().unwrap().into(),
            student_id: None,
        };
        let mut students = vec![];
        for (name, pin) in [("Eli", "1111"), ("June", "2222")] {
            let s = hearth_core::students::create(
                &state.app.pool,
                &guardian,
                NewStudent { display_name: name.into(), birthdate: "2015-09-01".into(), ..Default::default() },
            )
            .await
            .unwrap();
            users::set_student_pin(&state.app.pool, &guardian, &s.id, pin).await.unwrap();
            students.push(s.id);
        }
        Home { state, guardian, students }
    }

    /// A page Eli turned in with his reading (his own work), as the guardian uploads it.
    async fn elis_page(h: &Home) -> (String, Vec<u8>) {
        let book = bridge(&h.state, MAIN, "book.create", json!({ "title": "Heidi", "kind": "reading" })).await.unwrap();
        let entry = bridge(
            &h.state,
            MAIN,
            "reading.start",
            json!({ "studentId": h.students[0], "bookId": book["id"], "startedOn": "2026-11-10" }),
        )
        .await
        .unwrap();
        let png = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/uploads/tiny.png")).unwrap();
        let a = hearth_core::attachments::create(
            &h.state.app.pool,
            &h.state.app.blobs_for(&h.guardian.household_id),
            &h.guardian,
            "reading_entry",
            entry["id"].as_str().unwrap(),
            &png,
            Some("image/png"),
            Some("narration.png"),
        )
        .await
        .unwrap();
        (a.id, png)
    }

    async fn kiosk(h: &Home, student: usize) -> String {
        let opened = bridge(&h.state, MAIN, "kiosk.open", json!({ "studentId": h.students[student] })).await.unwrap();
        opened["label"].as_str().unwrap().to_string()
    }

    #[tokio::test]
    async fn a_window_opens_only_files_its_person_may_see() {
        let h = home().await;
        let (id, png) = elis_page(&h).await;

        let (a, bytes) = load(&h.state, MAIN, &id).await.unwrap();
        assert_eq!((a.mime.as_str(), bytes), ("image/png", png.clone()));

        let eli = kiosk(&h, 0).await;
        let june = kiosk(&h, 1).await;
        assert_eq!(load(&h.state, &eli, &id).await.unwrap().1, png, "Eli opens his own work");
        let refused = load(&h.state, &june, &id).await.unwrap_err();
        assert!(matches!(refused, CoreError::Forbidden(_)), "a sibling must not open Eli's file: {refused:?}");

        // A window nobody signed in to, and a file that isn't there.
        assert!(matches!(load(&h.state, "kiosk-99", &id).await.unwrap_err(), CoreError::Forbidden(_)));
        assert!(matches!(load(&h.state, MAIN, "NOSUCHFILE").await.unwrap_err(), CoreError::NotFound(_)));

        // Signed out: the main window opens nothing.
        bridge(&h.state, MAIN, "auth.logout", json!({})).await.unwrap();
        assert!(matches!(load(&h.state, MAIN, &id).await.unwrap_err(), CoreError::Forbidden(_)));
    }

    #[tokio::test]
    async fn a_viewer_reads_as_its_opener_and_shows_only_its_file() {
        let h = home().await;
        let (id, png) = elis_page(&h).await;
        let (other, _) = elis_page(&h).await;
        let june = kiosk(&h, 1).await;

        let (v, new) = claim_viewer(&h.state, MAIN, &id);
        assert!(new && v.starts_with(VIEWER_PREFIX), "{v}");
        // A second click (even before the window exists) brings the same viewer forward.
        assert_eq!(claim_viewer(&h.state, MAIN, &id), (v.clone(), false));
        assert_eq!(load(&h.state, &v, &id).await.unwrap().1, png);
        let wrong = load(&h.state, &v, &other).await.unwrap_err();
        assert!(matches!(wrong, CoreError::Forbidden(_)), "{wrong:?}");

        // A viewer June opened reads as June, so Eli's file stays closed to it.
        let (jv, new) = claim_viewer(&h.state, &june, &id);
        assert!(new && jv != v);
        assert!(matches!(load(&h.state, &jv, &id).await.unwrap_err(), CoreError::Forbidden(_)));

        // Closing the opener closes its viewers; closing a viewer forgets it.
        assert_eq!(window_closed(&h.state, &june), vec![jv.clone()]);
        assert!(!h.state.viewers.lock().unwrap().contains_key(&jv), "June's viewer is forgotten with her window");
        assert!(matches!(load(&h.state, &jv, &id).await.unwrap_err(), CoreError::Forbidden(_)));
        assert_eq!(window_closed(&h.state, &v), Vec::<String>::new());
        assert!(h.state.viewers.lock().unwrap().is_empty());
        assert!(stale_viewers(&h.state).is_empty());
    }

    /// The review of a759d44: a viewer must not outlive the person who opened it. Signing out, or
    /// another person signing in on the same window, closes it, and it reads nothing more.
    #[tokio::test]
    async fn a_viewer_closes_when_its_window_changes_hands() {
        let h = home().await;
        let (id, _) = elis_page(&h).await;
        let login = json!({ "login": "nick", "password": "a long password" });

        // The guardian opens Eli's page, then signs out.
        let (v, _) = claim_viewer(&h.state, MAIN, &id);
        assert!(stale_viewers(&h.state).is_empty(), "nothing changed yet");
        bridge(&h.state, MAIN, "auth.logout", json!({})).await.unwrap();
        assert!(matches!(load(&h.state, &v, &id).await.unwrap_err(), CoreError::Forbidden(_)));
        assert_eq!(stale_viewers(&h.state), vec![v.clone()]);
        assert!(stale_viewers(&h.state).is_empty(), "closed once");

        // The same guardian signs in again, before the app has closed an older viewer: that viewer
        // belonged to the previous sign-in, so it reads nothing and a click opens a new one.
        bridge(&h.state, MAIN, "auth.login", login.clone()).await.unwrap();
        let (old, _) = claim_viewer(&h.state, MAIN, &id);
        bridge(&h.state, MAIN, "auth.login", login.clone()).await.unwrap();
        assert!(matches!(load(&h.state, &old, &id).await.unwrap_err(), CoreError::Forbidden(_)));
        let (v2, new) = claim_viewer(&h.state, MAIN, &id);
        assert!(new && v2 != old, "a viewer from another sign-in is never brought forward");
        assert_eq!(load(&h.state, &v2, &id).await.unwrap().0.id, id);
        assert_eq!(stale_viewers(&h.state), vec![old]);
        // June signs in on the main window with her PIN: the guardian's viewer closes before she
        // can see it, and could not read the file even if it were still open.
        bridge(&h.state, MAIN, "auth.loginStudentPin", json!({ "studentId": h.students[1], "pin": "2222" }))
            .await
            .unwrap();
        assert!(matches!(load(&h.state, &v2, &id).await.unwrap_err(), CoreError::Forbidden(_)));
        assert_eq!(stale_viewers(&h.state), vec![v2]);

        // Other windows' viewers are untouched by the main window's change.
        let eli = kiosk_as(&h, 0, login).await;
        let (ev, _) = claim_viewer(&h.state, &eli, &id);
        bridge(&h.state, MAIN, "auth.logout", json!({})).await.unwrap();
        assert!(stale_viewers(&h.state).is_empty());
        assert!(load(&h.state, &ev, &id).await.is_ok(), "Eli's own viewer still shows his page");
    }

    /// A guardian signs in again on the main window and opens a student window for `student`.
    async fn kiosk_as(h: &Home, student: usize, login: serde_json::Value) -> String {
        let _ = bridge(&h.state, MAIN, "auth.logout", json!({})).await;
        bridge(&h.state, MAIN, "auth.login", login).await.unwrap();
        kiosk(h, student).await
    }

    #[tokio::test]
    async fn a_viewer_says_so_when_it_cant_show_a_photo() {
        let h = home().await;
        let (id, png) = elis_page(&h).await;
        sqlx::query("UPDATE attachment SET mime='image/heic' WHERE id=?")
            .bind(&id)
            .execute(&h.state.app.pool)
            .await
            .unwrap();
        // The page itself still gets the file (an image tag, an export).
        assert_eq!(load(&h.state, MAIN, &id).await.unwrap().1, png);
        let (v, _) = claim_viewer(&h.state, MAIN, &id);
        let got = load(&h.state, &v, &id).await;
        if cfg!(target_os = "macos") {
            assert!(got.is_ok(), "the macOS webview shows HEIC");
        } else {
            assert!(matches!(got, Err(CoreError::Unavailable(ref m)) if m == CANT_SHOW_HEIC), "{got:?}");
        }
        assert!(viewer_shows("application/pdf") && viewer_shows("image/png") && viewer_shows("audio/webm"));
    }
}
