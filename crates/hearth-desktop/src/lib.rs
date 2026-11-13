//! Hearth desktop shell (Tauri 2). The core runs in-process; the UI talks to it over IPC.

pub mod bridge;
pub mod household;
pub mod kiosk;
#[cfg(feature = "mdns")]
pub mod mdns;
pub mod startup;

use tauri::menu::{Menu, MenuItem, Submenu};
use tauri::{Emitter, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

const MENU_OPEN_STUDENT: &str = "open-student-window";

/// Open a window locked to one student's portal (kiosk mode). Navigation outside the
/// student portal is refused while the lock holds.
pub fn open_kiosk_window(app: &tauri::AppHandle, label: &str, title: &str) -> tauri::Result<()> {
    let handle = app.clone();
    let me = label.to_string();
    WebviewWindowBuilder::new(app, label, WebviewUrl::App("index.html".into()))
        .title(format!("Hearth · {title}"))
        .inner_size(1180.0, 820.0)
        .initialization_script("window.__HEARTH_KIOSK__ = true;")
        .on_navigation(move |url| {
            let state = handle.state::<bridge::DesktopState>();
            let kiosks = state.kiosks.lock().expect("kiosks");
            // Only the app's own pages, and within them only the student portal.
            let local = matches!(url.scheme(), "tauri" | "http" | "https")
                && matches!(url.host_str(), Some("localhost") | Some("tauri.localhost"));
            local && kiosks.get(&me).is_none_or(|k| k.allows_path(url.path()))
        })
        .build()?;
    Ok(())
}

/// Build and run the Tauri application.
pub fn run() {
    hearth_core::telemetry::init("info");
    if let Err(e) = hearth_core::ai::keychain::install() {
        tracing::warn!("no system keychain ({e}); AI keys will be kept in an encrypted file");
    }
    tauri::Builder::default()
        .setup(|app| {
            let paths = app.path();
            let config_dir = paths.app_config_dir()?;
            let data_dir = paths.app_data_dir()?;
            let hearth = tauri::async_runtime::block_on(startup::startup(&config_dir, &data_dir))?;
            // Spawned on Tauri's tokio runtime; never blocks the window.
            tauri::async_runtime::block_on(async { hearth.start_background() });
            let state = bridge::DesktopState::new(hearth);
            if let Err(e) = tauri::async_runtime::block_on(state.household.restore()) {
                tracing::warn!("household server not restored: {e}");
            }
            app.manage(state);
            let open = MenuItem::with_id(app, MENU_OPEN_STUDENT, "Open student window…", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&Submenu::with_items(app, "Hearth", true, &[&open])?])?;
            app.set_menu(menu)?;
            app.on_menu_event(|app, e| {
                if e.id() == MENU_OPEN_STUDENT {
                    let _ = app.emit_to(bridge::MAIN, "menu-open-student-window", ());
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<bridge::DesktopState>();
                let mut kiosks = state.kiosks.lock().expect("kiosks");
                if let Some(k) = kiosks.get_mut(window.label())
                    && k.request_close() == kiosk::CloseDecision::Prevent
                {
                    api.prevent_close();
                    let _ = window.emit("kiosk-unlock", ());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![bridge::invoke_api])
        .run(tauri::generate_context!())
        .expect("error while running Hearth");
}
