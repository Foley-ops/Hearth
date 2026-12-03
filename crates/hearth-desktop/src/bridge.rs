//! The one IPC command, `invoke_api(command, payload)`, routed into the same registry the
//! HTTP server uses. Each window keeps its own session (windows have no cookies), so a kiosk
//! window can be signed in as a student while the main window stays with the guardian.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use hearth_api::commands::auth::{LOGOUT_KEY, SESSION_KEY};
use hearth_api::{App, Ctx, Registry};
use hearth_core::auth::{Role, hash, session, users};
use hearth_core::{CoreError, CoreResult};
use serde_json::{Value, json};

use crate::kiosk::{KioskLock, LeaveError};

pub const MAIN: &str = "main";

pub struct DesktopState {
    pub app: Arc<App>,
    pub registry: Registry,
    /// Session id per window label.
    pub sessions: Mutex<HashMap<String, String>>,
    /// Kiosk locks per window label.
    pub kiosks: Mutex<HashMap<String, KioskLock>>,
    /// Open file viewer windows (S387): label -> who opened it and the one file it shows.
    pub viewers: Mutex<HashMap<String, crate::files::Viewer>>,
    next_kiosk: AtomicU32,
    pub household: crate::household::HouseholdServer,
    /// The local endpoint `hearth-mcp` connects to; it runs only while a stdio connection exists
    /// (S309, ADR-108).
    pub mcp_local: Arc<hearth_mcp::local::LocalEndpoint>,
}

impl DesktopState {
    /// `config_dir` is the desktop's config directory (Tauri `app_config_dir`), where the MCP
    /// endpoint file is written.
    pub fn new(app: Arc<App>, config_dir: &Path) -> Self {
        let registry = hearth_api::registry();
        Self {
            mcp_local: Arc::new(hearth_mcp::local::LocalEndpoint::new(
                app.clone(),
                Arc::new(registry.clone()),
                config_dir,
            )),
            household: crate::household::HouseholdServer::new(app.clone(), "0.0.0.0"),
            app,
            registry,
            sessions: Mutex::new(HashMap::new()),
            kiosks: Mutex::new(HashMap::new()),
            viewers: Mutex::new(HashMap::new()),
            next_kiosk: AtomicU32::new(1),
        }
    }

    /// A number for a new window label (`kiosk-<n>`, `file-<n>`).
    pub fn next_window(&self) -> u32 {
        self.next_kiosk.fetch_add(1, Ordering::Relaxed)
    }

    pub fn session_of(&self, label: &str) -> Option<String> {
        self.sessions.lock().expect("sessions").get(label).cloned()
    }

    fn set_session(&self, label: &str, id: Option<String>) {
        let mut m = self.sessions.lock().expect("sessions");
        match id {
            Some(id) => m.insert(label.to_string(), id),
            None => m.remove(label),
        };
    }

    pub fn is_kiosk(&self, label: &str) -> bool {
        self.kiosks.lock().expect("kiosks").contains_key(label)
    }
}

/// Route one call from window `label`. Errors come back as the §B4 JSON error body.
pub async fn bridge(state: &DesktopState, label: &str, command: &str, payload: Value) -> Result<Value, Value> {
    if let Some(lock) = state.kiosks.lock().expect("kiosks").get(label)
        && !lock.allows_command(command)
    {
        return Err(CoreError::forbidden("Not available in the student window").to_json());
    }
    let sid = state.session_of(label);
    let validated = match &sid {
        Some(id) => session::validate(&state.app.pool, id).await.ok(),
        None => None,
    };
    let ctx = Ctx::new(
        state.app.clone(),
        validated.as_ref().map(|v| v.actor.clone()),
        validated.as_ref().map(|v| v.session.id.clone()),
    );
    if command.starts_with("server.") || command.starts_with("kiosk.") {
        return desktop_command(state, label, &ctx, command, payload).await.map_err(|e| e.to_json());
    }
    match state.registry.call(ctx, command, payload).await {
        Ok(mut v) => {
            if SYNCS_MCP.contains(&command) {
                sync_mcp(state).await;
            }
            if let Some(obj) = v.as_object_mut() {
                if let Some(s) = obj.remove(SESSION_KEY) {
                    state.set_session(label, s["id"].as_str().map(str::to_string));
                }
                if obj.remove(LOGOUT_KEY).is_some() {
                    state.set_session(label, None);
                }
            }
            Ok(v)
        }
        Err(e) => Err(e.to_json()),
    }
}

/// Commands after which the household's stdio connections may have changed, so the local MCP
/// endpoint is started or stopped to match (S309, Critique C6).
const SYNCS_MCP: [&str; 4] = ["mcp.connection.create", "mcp.connection.revoke", "import.apply", "backup.restore"];

/// Start or stop the local MCP endpoint to match the household's connections. A failure is only
/// logged: the command that triggered it has already succeeded.
pub async fn sync_mcp(state: &DesktopState) {
    if let Err(e) = state.mcp_local.sync().await {
        tracing::warn!("MCP local endpoint not updated: {e}");
    }
}

/// `server.mcpInfo`: how an AI app on this computer launches `hearth-mcp` for this household.
/// `exists` says whether the binary is next to Hearth's own (the installer bundles it from S362,
/// D23), so the UI never shows a command that can't run.
async fn mcp_info(state: &DesktopState, household_id: &str) -> CoreResult<Value> {
    let name = format!("hearth-mcp{}", std::env::consts::EXE_SUFFIX);
    let command = std::env::current_exe().map_err(CoreError::internal)?.with_file_name(name);
    Ok(json!({
        "command": command.to_string_lossy(),
        "exists": command.is_file(),
        "householdId": household_id,
        "running": state.mcp_local.addr().await.is_some(),
    }))
}

/// Does any guardian in the actor's household have this password?
async fn guardian_password_ok(state: &DesktopState, household_id: &str, password: &str) -> CoreResult<bool> {
    let hashes: Vec<String> = sqlx::query_scalar(
        "SELECT password_hash FROM app_user WHERE household_id=? AND role='guardian' AND password_hash IS NOT NULL",
    )
    .bind(household_id)
    .fetch_all(&state.app.pool)
    .await?;
    Ok(hashes.iter().any(|h| hash::verify(password, h)))
}

/// Desktop-only commands: the household-server toggle (guardian) and kiosk windows.
async fn desktop_command(
    state: &DesktopState,
    label: &str,
    ctx: &Ctx,
    command: &str,
    payload: Value,
) -> CoreResult<Value> {
    match command {
        "kiosk.status" => {
            let k = state.kiosks.lock().expect("kiosks").get(label).map(|k| k.student_id.clone());
            return Ok(json!({ "kiosk": k.is_some(), "studentId": k }));
        }
        "kiosk.cancel" => {
            if let Some(k) = state.kiosks.lock().expect("kiosks").get_mut(label) {
                k.cancel();
            }
            return Ok(json!({ "ok": true }));
        }
        "kiosk.leave" => {
            let actor = ctx.actor()?.clone();
            if !state.is_kiosk(label) {
                return Err(CoreError::invalid("window", "This isn't a student window"));
            }
            let password = payload.get("password").and_then(Value::as_str).unwrap_or_default();
            let ok = guardian_password_ok(state, &actor.household_id, password).await?;
            let res = {
                let mut m = state.kiosks.lock().expect("kiosks");
                let k = m.get_mut(label).expect("kiosk present");
                if k.phase() == crate::kiosk::Phase::Locked {
                    k.request_close();
                }
                k.submit(ok, Instant::now())
            };
            return match res {
                Ok(()) => {
                    if let Some(sid) = state.session_of(label) {
                        session::revoke(&state.app.pool, &sid).await?;
                    }
                    state.set_session(label, None);
                    Ok(json!({ "ok": true }))
                }
                Err(LeaveError::WrongPassword { remaining }) => Err(CoreError::invalid(
                    "password",
                    format!("That isn't a guardian password. {remaining} tries left."),
                )),
                Err(LeaveError::CoolingDown { seconds }) => {
                    Err(CoreError::forbidden(format!("Too many tries. Wait {seconds} seconds.")))
                }
                Err(LeaveError::NotAsked) => Ok(json!({ "ok": true })),
            };
        }
        _ => {}
    }
    let actor = ctx.actor()?.clone();
    actor.require_guardian()?;
    if label != MAIN {
        return Err(CoreError::forbidden("Only from the main window"));
    }
    if command == "kiosk.open" {
        if !crate::KIOSK_WINDOWS {
            return Err(CoreError::Unavailable(
                "Student windows open on a computer. On a tablet, the student signs in to the student portal.".into(),
            ));
        }
        let student_id = payload.get("studentId").and_then(Value::as_str).unwrap_or_default();
        let student = hearth_core::students::get(&state.app.pool, student_id).await?;
        if student.household_id != actor.household_id {
            return Err(CoreError::not_found("student"));
        }
        let user = users::student_user(&state.app.pool, student_id)
            .await?
            .ok_or_else(|| CoreError::invalid("studentId", "Set a PIN for this student first"))?;
        let s = session::create(&state.app.pool, &user.id, Role::Student, Some("kiosk")).await?;
        let kiosk_label = format!("kiosk-{}", state.next_window());
        state.set_session(&kiosk_label, Some(s.id));
        state.kiosks.lock().expect("kiosks").insert(kiosk_label.clone(), KioskLock::new(student_id));
        hearth_core::audit::record(&state.app.pool, Some(&actor), "kiosk.open", student_id, json!({})).await?;
        return Ok(json!({ "label": kiosk_label, "title": student.display_name }));
    }
    if command == "server.mcpInfo" {
        return mcp_info(state, &actor.household_id).await;
    }
    let status = match command {
        "server.status" => state.household.status().await?,
        "server.enableHousehold" => {
            let port = payload.get("port").and_then(Value::as_u64).unwrap_or(crate::household::DEFAULT_PORT as u64);
            let port = u16::try_from(port).map_err(|_| CoreError::invalid("port", "Port must be 1–65535"))?;
            state.household.enable(port).await?
        }
        "server.disableHousehold" => state.household.disable().await?,
        other => return Err(CoreError::not_found(format!("command {other}"))),
    };
    serde_json::to_value(status).map_err(CoreError::internal)
}

#[tauri::command]
pub async fn invoke_api(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    state: tauri::State<'_, DesktopState>,
    command: String,
    payload: Value,
) -> Result<Value, Value> {
    let label = window.label().to_string();
    let out = bridge(&state, &label, &command, payload).await?;
    #[cfg(mobile)]
    let _ = &app; // used only to open kiosk windows, which mobile builds don't have
    match command.as_str() {
        #[cfg(desktop)]
        "kiosk.open" => {
            let kiosk_label = out["label"].as_str().unwrap_or_default().to_string();
            let title = out["title"].as_str().unwrap_or("Student").to_string();
            crate::open_kiosk_window(&app, &kiosk_label, &title).map_err(|e| CoreError::internal(e).to_json())?;
        }
        "kiosk.leave" => {
            state.kiosks.lock().expect("kiosks").remove(&label);
            let _ = window.destroy();
        }
        _ => {}
    }
    // A file viewer closes as soon as the window that opened it is signed in as someone else, or
    // signed out, so the next person never sees the last one's file (S387).
    #[cfg(desktop)]
    for viewer in crate::files::stale_viewers(&state) {
        use tauri::Manager;
        if let Some(w) = app.get_webview_window(&viewer) {
            let _ = w.destroy();
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hearth_core::students::NewStudent;

    fn temp_dir() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("hearth-desktop-{}", hearth_core::ids::new_id()))
    }

    async fn setup() -> DesktopState {
        let state = DesktopState::new(App::in_memory().await, &temp_dir());
        let setup = json!({ "guardianName": "Nick", "login": "nick", "password": "a long password", "householdName": "Home", "jurisdictionId": "US-TX", "timezone": "America/Chicago" });
        bridge(&state, MAIN, "auth.setupGuardian", setup).await.unwrap();
        state
    }

    #[tokio::test]
    async fn bridge_routes_auth_status_and_keeps_session() {
        let state = DesktopState::new(App::in_memory().await, &temp_dir());
        let st = bridge(&state, MAIN, "auth.status", json!({})).await.unwrap();
        assert_eq!(st["setupNeeded"], true);
        let setup = json!({ "guardianName": "Nick", "login": "nick", "password": "a long password", "householdName": "Home", "jurisdictionId": "US-TX", "timezone": "America/Chicago" });
        let v = bridge(&state, MAIN, "auth.setupGuardian", setup).await.unwrap();
        assert!(v.get(SESSION_KEY).is_none());
        let me = bridge(&state, MAIN, "auth.me", json!({})).await.unwrap();
        assert_eq!(me["role"], "guardian");
        let st = bridge(&state, MAIN, "server.status", json!({})).await.unwrap();
        assert_eq!(st["enabled"], false);
        bridge(&state, MAIN, "auth.logout", json!({})).await.unwrap();
        assert!(bridge(&state, MAIN, "server.status", json!({})).await.is_err());
        let err = bridge(&state, MAIN, "auth.me", json!({})).await.unwrap_err();
        assert_eq!(err["error"]["code"], "forbidden");
    }

    #[tokio::test]
    async fn kiosk_window_is_the_student_until_a_guardian_password() {
        let state = setup().await;
        let me = bridge(&state, MAIN, "auth.me", json!({})).await.unwrap();
        let hh = me["household"]["id"].as_str().unwrap().to_string();
        let actor = hearth_core::auth::Actor {
            user_id: me["user"]["id"].as_str().unwrap().into(),
            role: Role::Guardian,
            household_id: hh,
            student_id: None,
        };
        let eli = hearth_core::students::create(
            &state.app.pool,
            &actor,
            NewStudent { display_name: "Eli".into(), birthdate: "2015-09-01".into(), ..Default::default() },
        )
        .await
        .unwrap()
        .id;
        let no_pin = bridge(&state, MAIN, "kiosk.open", json!({ "studentId": eli })).await.unwrap_err();
        assert_eq!(no_pin["error"]["code"], "invalid");
        users::set_student_pin(&state.app.pool, &actor, &eli, "1111").await.unwrap();
        let opened = bridge(&state, MAIN, "kiosk.open", json!({ "studentId": eli })).await.unwrap();
        let k = opened["label"].as_str().unwrap().to_string();
        assert!(k.starts_with("kiosk-"));

        // The kiosk window is Eli; the main window is still the guardian.
        assert_eq!(bridge(&state, &k, "auth.me", json!({})).await.unwrap()["role"], "student");
        assert_eq!(bridge(&state, MAIN, "auth.me", json!({})).await.unwrap()["role"], "guardian");
        assert_eq!(bridge(&state, &k, "kiosk.status", json!({})).await.unwrap()["studentId"], eli);
        // No signing out, and no guardian commands, from the kiosk.
        assert_eq!(bridge(&state, &k, "auth.logout", json!({})).await.unwrap_err()["error"]["code"], "forbidden");
        assert!(bridge(&state, &k, "kiosk.open", json!({ "studentId": eli })).await.is_err());
        assert!(bridge(&state, &k, "student.update", json!({ "id": eli, "canSeeGrades": true })).await.is_err());

        let bad = bridge(&state, &k, "kiosk.leave", json!({ "password": "1111" })).await.unwrap_err();
        assert_eq!(bad["error"]["code"], "invalid");
        bridge(&state, &k, "kiosk.leave", json!({ "password": "a long password" })).await.unwrap();
        // The kiosk session is gone.
        assert_eq!(bridge(&state, &k, "auth.me", json!({})).await.unwrap_err()["error"]["code"], "forbidden");
    }

    /// S312: the connected-apps screen reads `server.mcpInfo`; only a guardian in the main window
    /// gets it (a student's kiosk window and a co-teacher are refused).
    #[tokio::test]
    async fn server_mcp_info_is_guardian_only() {
        let state = setup().await;
        let me = bridge(&state, MAIN, "auth.me", json!({})).await.unwrap();
        let hh = me["household"]["id"].as_str().unwrap().to_string();
        let user_id = me["user"]["id"].as_str().unwrap().to_string();
        let info = bridge(&state, MAIN, "server.mcpInfo", json!({})).await.unwrap();
        assert_eq!(info["householdId"], json!(hh));

        let actor = hearth_core::auth::Actor {
            user_id: user_id.clone(),
            role: Role::Guardian,
            household_id: hh,
            student_id: None,
        };
        let eli = hearth_core::students::create(
            &state.app.pool,
            &actor,
            NewStudent { display_name: "Eli".into(), birthdate: "2015-09-01".into(), ..Default::default() },
        )
        .await
        .unwrap()
        .id;
        users::set_student_pin(&state.app.pool, &actor, &eli, "1111").await.unwrap();
        let k = bridge(&state, MAIN, "kiosk.open", json!({ "studentId": eli })).await.unwrap()["label"]
            .as_str()
            .unwrap()
            .to_string();
        let err = bridge(&state, &k, "server.mcpInfo", json!({})).await.unwrap_err();
        assert_eq!(err["error"]["code"], "forbidden");

        sqlx::query("UPDATE app_user SET role='coteacher' WHERE id=?")
            .bind(&user_id)
            .execute(&state.app.pool)
            .await
            .unwrap();
        let err = bridge(&state, MAIN, "server.mcpInfo", json!({})).await.unwrap_err();
        assert_eq!(err["error"]["code"], "forbidden");
    }

    /// S309: creating a stdio connection starts the local MCP endpoint, `server.mcpInfo` says how
    /// to launch `hearth-mcp`, and revoking the last stdio connection stops the endpoint.
    #[tokio::test]
    async fn stdio_connections_start_and_stop_the_local_mcp_endpoint() {
        let state = setup().await;
        let file = state.mcp_local.endpoint_file().to_path_buf();
        let info = bridge(&state, MAIN, "server.mcpInfo", json!({})).await.unwrap();
        assert_eq!(info["running"], false);
        assert!(info["command"].as_str().unwrap().contains("hearth-mcp"), "{info}");
        assert!(info["exists"].is_boolean());

        let http = json!({ "appName": "Web app", "scope": "read", "transport": "http" });
        bridge(&state, MAIN, "mcp.connection.create", http).await.unwrap();
        assert_eq!(bridge(&state, MAIN, "server.mcpInfo", json!({})).await.unwrap()["running"], false);

        let stdio = json!({ "appName": "Desk app", "scope": "read", "transport": "stdio" });
        let created = bridge(&state, MAIN, "mcp.connection.create", stdio).await.unwrap();
        let info = bridge(&state, MAIN, "server.mcpInfo", json!({})).await.unwrap();
        assert_eq!(info["running"], true);
        assert_eq!(info["householdId"], created["householdId"]);
        assert!(file.exists());

        let id = created["connection"]["id"].clone();
        bridge(&state, MAIN, "mcp.connection.revoke", json!({ "id": id })).await.unwrap();
        assert_eq!(bridge(&state, MAIN, "server.mcpInfo", json!({})).await.unwrap()["running"], false);
        assert!(!file.exists());
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }
}
