//! Links the page follows in the desktop app: to a web address, or to an attached file.
//!
//! A webview has no tabs, and without a handler Tauri drops a new-window request, so the Compliance
//! page's source links and the College targets search links (COLLEGE_PREP §4.1: "opening in the
//! system browser") did nothing in the app (S385). A web address outside the app goes to the system
//! browser; the app's own pages and every other scheme are refused, as before. The address is passed
//! to the system's opener as one argument, never through a shell. Hearth itself fetches nothing.
//!
//! A link to an attached file opens it in a viewer window inside Hearth (S387, [`crate::files`]),
//! whether or not the link asks for a new window, so the app's own window never navigates away.

use std::process::Command;
use tauri::Url;
use tauri::webview::NewWindowResponse;

use crate::files;

/// Where a link goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkTarget {
    /// An attached file: a viewer window inside Hearth.
    File,
    /// A web address outside the app: the system browser (guardian windows only).
    SystemBrowser,
    /// Anything else: the window's own rules decide.
    App,
}

/// Where a link to `url` goes.
pub fn link_target(url: &Url) -> LinkTarget {
    if files::attachment_id(url).is_some() {
        LinkTarget::File
    } else if opens_in_system_browser(url) {
        LinkTarget::SystemBrowser
    } else {
        LinkTarget::App
    }
}

/// Whether a link goes to the system browser: an `http` or `https` address that is not one of the
/// app's own (`localhost`, `tauri.localhost`, or any other `*.localhost` such as the file protocol's).
pub fn opens_in_system_browser(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some_and(|h| h != "localhost" && !h.ends_with(".localhost"))
}

/// The program and arguments that open `url` in the system browser on this platform.
pub fn browser_command(url: &Url) -> (&'static str, Vec<String>) {
    if cfg!(windows) {
        ("rundll32", vec!["url.dll,FileProtocolHandler".into(), url.as_str().into()])
    } else if cfg!(target_os = "macos") {
        ("open", vec![url.as_str().into()])
    } else {
        ("xdg-open", vec![url.as_str().into()])
    }
}

/// Hand `url` to the system browser.
fn open_in_system_browser(url: &Url) {
    let (program, args) = browser_command(url);
    match Command::new(program).args(&args).spawn() {
        // Reap the opener when it exits; it returns as soon as the browser has the address.
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(e) => tracing::warn!("could not open a link in the system browser: {e}"),
    }
}

/// The main window's new-window handler: a file opens in a viewer window, a web address outside
/// the app in the system browser; no other window is ever opened.
pub fn new_window<R: tauri::Runtime>(app: &tauri::AppHandle<R>, opener: &str, url: Url) -> NewWindowResponse<R> {
    match link_target(&url) {
        LinkTarget::File => files::open_viewer(app, opener, url),
        LinkTarget::SystemBrowser => open_in_system_browser(&url),
        LinkTarget::App => {}
    }
    NewWindowResponse::Deny
}

/// The main window's navigation handler: a file opens in a viewer window and a web address outside
/// the app in the system browser, so the app's own window stays on the app; everything else as before.
pub fn navigate<R: tauri::Runtime>(app: &tauri::AppHandle<R>, opener: &str, url: &Url) -> bool {
    match link_target(url) {
        LinkTarget::File => files::open_viewer(app, opener, url.clone()),
        LinkTarget::SystemBrowser => open_in_system_browser(url),
        LinkTarget::App => return true,
    }
    false
}

/// A student window's new-window handler: its own files open in a viewer window; nothing else opens,
/// and nothing goes to the system browser.
pub fn kiosk_new_window<R: tauri::Runtime>(app: &tauri::AppHandle<R>, opener: &str, url: Url) -> NewWindowResponse<R> {
    if link_target(&url) == LinkTarget::File {
        files::open_viewer(app, opener, url);
    }
    NewWindowResponse::Deny
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn web_addresses_outside_the_app_go_to_the_system_browser() {
        // The College targets search links (ADR-189) and a Compliance source link.
        for s in [
            "https://duckduckgo.com/?q=Sample%20State%20University%20homeschool%20admission%20requirements",
            "https://duckduckgo.com/?q=Sample%20State%20University%20common%20data%20set",
            "https://tea.texas.gov/texas-schools/general-information/school-choice",
            "http://example.org/a?b=1&c=2",
        ] {
            assert!(opens_in_system_browser(&url(s)), "{s}");
            assert_eq!(link_target(&url(s)), LinkTarget::SystemBrowser, "{s}");
        }
    }

    #[test]
    fn the_apps_own_pages_and_other_schemes_stay_refused() {
        for s in [
            "tauri://localhost/api/attachment/abc",
            "http://tauri.localhost/api/attachment/abc",
            "https://tauri.localhost/transcript/1",
            "http://localhost:5173/progress",
            "http://hearth-file.localhost/abc",
            "http://hearth-file.localhost/a/b",
            "file:///C:/Users/x/secret.txt",
            "javascript:alert(1)",
            "mailto:someone@example.org",
            "about:blank",
            "data:text/html,hi",
            // Schemes with a host: only the scheme check keeps these from the system opener.
            "file://server/share/setup.exe",
            "smb://server/share/setup.exe",
            "ftp://example.org/setup.exe",
            "ws://example.org/socket",
            "ms-settings://privacy",
        ] {
            assert!(!opens_in_system_browser(&url(s)), "{s}");
        }
    }

    #[test]
    fn links_to_attached_files_open_inside_hearth() {
        for s in ["hearth-file://localhost/01JF8ZQ3K2", "http://hearth-file.localhost/01JF8ZQ3K2"] {
            assert_eq!(link_target(&url(s)), LinkTarget::File, "{s}");
        }
        // The app's own pages, and file-protocol addresses that aren't one file, stay with the window.
        for s in [
            "http://tauri.localhost/progress",
            "tauri://localhost/student",
            "http://localhost:5173/review/1",
            "http://hearth-file.localhost/a/b",
            "hearth-file://localhost/",
            "about:blank",
        ] {
            assert_eq!(link_target(&url(s)), LinkTarget::App, "{s}");
        }
    }

    #[test]
    fn the_address_is_one_argument_to_the_platform_opener() {
        let u = url("https://duckduckgo.com/?q=a%20b&x=\"y\"");
        let (program, args) = browser_command(&u);
        assert_eq!(args.last().map(String::as_str), Some(u.as_str()));
        if cfg!(windows) {
            assert_eq!(program, "rundll32");
            assert_eq!(args, vec!["url.dll,FileProtocolHandler".to_string(), u.as_str().to_string()]);
        } else if cfg!(target_os = "macos") {
            assert_eq!((program, args.len()), ("open", 1));
        } else {
            assert_eq!((program, args.len()), ("xdg-open", 1));
        }
    }
}
