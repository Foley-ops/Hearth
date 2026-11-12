//! The one IPC command, `invoke_api(command, payload)`, routed into the same registry the
//! HTTP server uses. The desktop keeps its own session (the window has no cookies).

use std::sync::{Arc, Mutex};

use hearth_api::commands::auth::{LOGOUT_KEY, SESSION_KEY};
use hearth_api::{App, Ctx, Registry};
use hearth_core::auth::session;
use serde_json::Value;

pub struct DesktopState {
    pub app: Arc<App>,
    pub registry: Registry,
    pub session_id: Mutex<Option<String>>,
}

impl DesktopState {
    pub fn new(app: Arc<App>) -> Self {
        Self { app, registry: hearth_api::registry(), session_id: Mutex::new(None) }
    }
}

/// Route one call. Errors come back as the §B4 JSON error body.
pub async fn bridge(state: &DesktopState, command: &str, payload: Value) -> Result<Value, Value> {
    let sid = state.session_id.lock().expect("session mutex").clone();
    let validated = match &sid {
        Some(id) => session::validate(&state.app.pool, id).await.ok(),
        None => None,
    };
    let ctx = Ctx {
        app: state.app.clone(),
        actor: validated.as_ref().map(|v| v.actor.clone()),
        session_id: validated.as_ref().map(|v| v.session.id.clone()),
    };
    match state.registry.call(ctx, command, payload).await {
        Ok(mut v) => {
            if let Some(obj) = v.as_object_mut() {
                if let Some(s) = obj.remove(SESSION_KEY) {
                    *state.session_id.lock().expect("session mutex") = s["id"].as_str().map(str::to_string);
                }
                if obj.remove(LOGOUT_KEY).is_some() {
                    *state.session_id.lock().expect("session mutex") = None;
                }
            }
            Ok(v)
        }
        Err(e) => Err(e.to_json()),
    }
}

#[tauri::command]
pub async fn invoke_api(
    state: tauri::State<'_, DesktopState>,
    command: String,
    payload: Value,
) -> Result<Value, Value> {
    bridge(&state, &command, payload).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn bridge_routes_auth_status_and_keeps_session() {
        let state = DesktopState::new(App::in_memory().await);
        let st = bridge(&state, "auth.status", json!({})).await.unwrap();
        assert_eq!(st["setupNeeded"], true);
        let setup = json!({ "guardianName": "Nick", "login": "nick", "password": "a long password", "householdName": "Home", "jurisdictionId": "US-TX", "timezone": "America/Chicago" });
        let v = bridge(&state, "auth.setupGuardian", setup).await.unwrap();
        assert!(v.get(SESSION_KEY).is_none());
        let me = bridge(&state, "auth.me", json!({})).await.unwrap();
        assert_eq!(me["role"], "guardian");
        bridge(&state, "auth.logout", json!({})).await.unwrap();
        let err = bridge(&state, "auth.me", json!({})).await.unwrap_err();
        assert_eq!(err["error"]["code"], "forbidden");
    }
}
