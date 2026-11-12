//! Hearth desktop shell (Tauri 2). The core runs in-process; the UI talks to it over IPC.

/// Build and run the Tauri application.
pub fn run() {
    tauri::Builder::default().run(tauri::generate_context!()).expect("error while running Hearth");
}
