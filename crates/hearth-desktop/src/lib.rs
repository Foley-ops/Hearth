//! Hearth desktop shell (Tauri 2). The core runs in-process; the UI talks to it over IPC.

pub mod startup;

use tauri::Manager;

/// Build and run the Tauri application.
pub fn run() {
    hearth_core::telemetry::init("info");
    tauri::Builder::default()
        .setup(|app| {
            let paths = app.path();
            let config_dir = paths.app_config_dir()?;
            let data_dir = paths.app_data_dir()?;
            let hearth = tauri::async_runtime::block_on(startup::startup(&config_dir, &data_dir))?;
            app.manage(hearth);
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Hearth");
}
