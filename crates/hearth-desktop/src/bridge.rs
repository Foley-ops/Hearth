//! The one IPC command, `invoke_api(command, payload)`, routed into the same registry the
//! HTTP server uses. Each window keeps its own session (windows have no cookies), so a kiosk
//! window can be signed in as a student while the main window stays with the guardian.

use std::collections::HashMap;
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
    next_kiosk: AtomicU32,
    pub household: crate::household::HouseholdServer,
}

impl DesktopState {
    pub fn new(app: Arc<App>) -> Self {
        Self {
            household: crate::household::HouseholdServer::new(app.clone(), "0.0.0.0"),
            app,
            registry: hearth_api::registry(),
            sessions: Mutex::new(HashMap::new()),
            kiosks: Mutex::new(HashMap::new()),
            next_kiosk: AtomicU32::new(1),
        }
    }

    fn session_of(&self, label: &str) -> Option<String> {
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
    let ctx = Ctx {
        app: state.app.clone(),
        actor: validated.as_ref().map(|v| v.actor.clone()),
        session_id: validated.as_ref().map(|v| v.session.id.clone()),
    };
    if command.starts_with("server.") || command.starts_with("kiosk.") {
        return desktop_command(state, label, &ctx, command, payload).await.map_err(|e| e.to_json());
    }
    match state.registry.call(ctx, command, payload).await {
        Ok(mut v) => {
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
        let student_id = payload.get("studentId").and_then(Value::as_str).unwrap_or_default();
        let student = hearth_core::students::get(&state.app.pool, student_id).await?;
        if student.household_id != actor.household_id {
            return Err(CoreError::not_found("student"));
        }
        let user = users::student_user(&state.app.pool, student_id)
            .await?
            .ok_or_else(|| CoreError::invalid("studentId", "Set a PIN for this student first"))?;
        let s = session::create(&state.app.pool, &user.id, Role::Student, Some("kiosk")).await?;
        let kiosk_label = format!("kiosk-{}", state.next_kiosk.fetch_add(1, Ordering::Relaxed));
        state.set_session(&kiosk_label, Some(s.id));
        state.kiosks.lock().expect("kiosks").insert(kiosk_label.clone(), KioskLock::new(student_id));
        hearth_core::audit::record(&state.app.pool, Some(&actor), "kiosk.open", student_id, json!({})).await?;
        return Ok(json!({ "label": kiosk_label, "title": student.display_name }));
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
    match command.as_str() {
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
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hearth_core::students::NewStudent;

    async fn setup() -> DesktopState {
        let state = DesktopState::new(App::in_memory().await);
        let setup = json!({ "guardianName": "Nick", "login": "nick", "password": "a long password", "householdName": "Home", "jurisdictionId": "US-TX", "timezone": "America/Chicago" });
        bridge(&state, MAIN, "auth.setupGuardian", setup).await.unwrap();
        state
    }

    #[tokio::test]
    async fn bridge_routes_auth_status_and_keeps_session() {
        let state = DesktopState::new(App::in_memory().await);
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
}
