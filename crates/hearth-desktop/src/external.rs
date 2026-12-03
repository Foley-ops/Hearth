//! Links the page opens in a new window (`<a target="_blank">`, `window.open`) in the desktop app.
//!
//! A webview has no tabs, and without a handler Tauri drops such a request, so the Compliance page's
//! source links and the College targets search links (COLLEGE_PREP §4.1: "opening in the system
//! browser") did nothing in the app (S385). A web address outside the app goes to the system
//! browser; the app's own pages and every other scheme are refused, as before. The address is passed
//! to the system's opener as one argument, never through a shell. Hearth itself fetches nothing.

use std::process::Command;
use tauri::Url;
use tauri::webview::NewWindowResponse;

/// Whether a new-window request goes to the system browser: an `http` or `https` address that is
/// not one of the app's own pages (`localhost`, `tauri.localhost`).
pub fn opens_in_system_browser(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && !matches!(url.host_str(), None | Some("localhost") | Some("tauri.localhost"))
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

/// The main window's new-window handler: a web address outside the app opens in the system
/// browser; no new app window is ever opened.
pub fn new_window<R: tauri::Runtime>(url: &Url) -> NewWindowResponse<R> {
    if opens_in_system_browser(url) {
        let (program, args) = browser_command(url);
        match Command::new(program).args(&args).spawn() {
            // Reap the opener when it exits; it returns as soon as the browser has the address.
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
            }
            Err(e) => tracing::warn!("could not open a link in the system browser: {e}"),
        }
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
        }
    }

    #[test]
    fn the_apps_own_pages_and_other_schemes_stay_refused() {
        for s in [
            "tauri://localhost/api/attachment/abc",
            "http://tauri.localhost/api/attachment/abc",
            "https://tauri.localhost/transcript/1",
            "http://localhost:5173/progress",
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
