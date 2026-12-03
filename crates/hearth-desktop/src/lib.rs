//! Hearth desktop shell (Tauri 2). The core runs in-process; the UI talks to it over IPC.

pub mod bridge;
#[cfg(desktop)]
pub mod external;
pub mod files;
pub mod household;
pub mod kiosk;
#[cfg(feature = "mdns")]
pub mod mdns;
pub mod startup;

#[cfg(desktop)]
use tauri::WebviewUrl;
#[cfg(desktop)]
use tauri::menu::{Menu, MenuItem, Submenu};
use tauri::{Emitter, Manager, WebviewWindowBuilder, WindowEvent};

#[cfg(desktop)]
const MENU_OPEN_STUDENT: &str = "open-student-window";

/// Whether this build can open separate student (kiosk) windows. Phones and tablets have one
/// window; there a child uses the student portal instead, and `kiosk.open` is refused.
pub const KIOSK_WINDOWS: bool = cfg!(desktop);

/// Open a window locked to one student's portal (kiosk mode). Navigation outside the
/// student portal is refused while the lock holds. Desktop only.
#[cfg(desktop)]
pub fn open_kiosk_window(app: &tauri::AppHandle, label: &str, title: &str) -> tauri::Result<()> {
    let handle = app.clone();
    let me = label.to_string();
    let (opener_handle, opener) = (app.clone(), label.to_string());
    WebviewWindowBuilder::new(app, label, WebviewUrl::App("index.html".into()))
        .title(format!("Hearth · {title}"))
        .inner_size(1180.0, 820.0)
        .initialization_script("window.__HEARTH_KIOSK__ = true;")
        .on_navigation(move |url| {
            // The student's own files open in a viewer window (S387); this window stays put.
            if external::link_target(url) == external::LinkTarget::File {
                files::open_viewer(&handle, &me, url.clone());
                return false;
            }
            let state = handle.state::<bridge::DesktopState>();
            let kiosks = state.kiosks.lock().expect("kiosks");
            // Only the app's own pages, and within them only the student portal.
            let local = matches!(url.scheme(), "tauri" | "http" | "https")
                && matches!(url.host_str(), Some("localhost") | Some("tauri.localhost"));
            local && kiosks.get(&me).is_none_or(|k| k.allows_path(url.path()))
        })
        .on_new_window(move |url, _| external::kiosk_new_window(&opener_handle, &opener, url))
        .build()?;
    Ok(())
}

/// Build and run the Tauri application. On Android and iOS this is the app's entry point.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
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
            let state = bridge::DesktopState::new(hearth, &config_dir);
            if let Err(e) = tauri::async_runtime::block_on(state.household.restore()) {
                tracing::warn!("household server not restored: {e}");
            }
            // The local MCP endpoint runs while a stdio connection exists (S309); the hourly check
            // closes it once the last one expires.
            if let Err(e) = tauri::async_runtime::block_on(state.mcp_local.sync()) {
                tracing::warn!("MCP local endpoint not started: {e}");
            }
            let mcp_local = state.mcp_local.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
                    if let Err(e) = mcp_local.sync().await {
                        tracing::warn!("MCP local endpoint not updated: {e}");
                    }
                }
            });
            app.manage(state);
            // The main window is built here, not from tauri.conf.json ("create": false), so a link the
            // page opens in a new window (`target="_blank"`: the Compliance page's sources, the College
            // targets search links) goes to the system browser instead of nowhere (S385).
            let main = app
                .config()
                .app
                .windows
                .iter()
                .find(|w| w.label == bridge::MAIN)
                .cloned()
                .ok_or("tauri.conf.json has no main window")?;
            let builder = WebviewWindowBuilder::from_config(app, &main)?;
            #[cfg(desktop)]
            // Attached files open in a viewer window, never in this one (S387).
            let builder = {
                let (nav, open) = (app.handle().clone(), app.handle().clone());
                builder
                    .on_navigation(move |url| external::navigate(&nav, bridge::MAIN, url))
                    .on_new_window(move |url, _| external::new_window(&open, bridge::MAIN, url))
            };
            builder.build()?;
            // The app menu exists on desktop only (Tauri has no menu bar on Android or iOS).
            #[cfg(desktop)]
            {
                let open = MenuItem::with_id(app, MENU_OPEN_STUDENT, "Open student window…", true, None::<&str>)?;
                let menu = Menu::with_items(app, &[&Submenu::with_items(app, "Hearth", true, &[&open])?])?;
                app.set_menu(menu)?;
                app.on_menu_event(|app, e| {
                    if e.id() == MENU_OPEN_STUDENT {
                        let _ = app.emit_to(bridge::MAIN, "menu-open-student-window", ());
                    }
                });
            }
            Ok(())
        })
        // Attached files, served to the window that asks for them (S387, ADR-199).
        .register_asynchronous_uri_scheme_protocol(files::SCHEME, |ctx, request, responder| {
            let (app, label) = (ctx.app_handle().clone(), ctx.webview_label().to_string());
            let origin = request.headers().get("origin").and_then(|o| o.to_str().ok()).map(str::to_string);
            let id = tauri::Url::parse(&request.uri().to_string()).ok().and_then(|u| files::attachment_id(&u));
            tauri::async_runtime::spawn(async move {
                let loaded = match (id, app.try_state::<bridge::DesktopState>()) {
                    (Some(id), Some(state)) => files::load(&state, &label, &id).await,
                    (None, _) => Err(hearth_core::CoreError::not_found("attachment")),
                    (_, None) => Err(hearth_core::CoreError::internal("Hearth is still starting")),
                };
                responder.respond(files::response(loaded, origin.as_deref()));
            });
        })
        .on_window_event(|window, event| {
            // Closing a window closes the file viewers it opened (S387).
            if let WindowEvent::Destroyed = event
                && let Some(state) = window.try_state::<bridge::DesktopState>()
            {
                for viewer in files::window_closed(&state, window.label()) {
                    if let Some(w) = window.app_handle().get_webview_window(&viewer) {
                        let _ = w.destroy();
                    }
                }
            }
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
        .build(tauri::generate_context!())
        .expect("error while running Hearth")
        .run(|app, event| {
            // Close the local MCP endpoint and remove its file on the way out (S309, ADR-108), so a
            // later `hearth-mcp` never sends its token to whatever reuses the port.
            if let tauri::RunEvent::Exit = event
                && let Some(state) = app.try_state::<bridge::DesktopState>()
            {
                tauri::async_runtime::block_on(state.mcp_local.stop());
            }
        });
}
