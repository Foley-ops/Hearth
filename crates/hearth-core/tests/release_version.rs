//! The release version is the same everywhere it is written (the S386 bump touches each by hand):
//! the workspace crates, the web package, the desktop app's config and the README status line.

use std::path::PathBuf;

fn read(rel: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").join(rel);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn json_version(rel: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(&read(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
    v["version"].as_str().unwrap_or_else(|| panic!("{rel} has no version")).to_string()
}

#[test]
fn one_version_everywhere() {
    // hearth-core takes the workspace version, which every workspace crate shares.
    let v = env!("CARGO_PKG_VERSION");
    assert_eq!(json_version("web/package.json"), v, "web/package.json");
    let lock: serde_json::Value = serde_json::from_str(&read("web/package-lock.json")).unwrap();
    assert_eq!(lock["version"].as_str(), Some(v), "web/package-lock.json");
    assert_eq!(lock["packages"][""]["version"].as_str(), Some(v), "web/package-lock.json root package");
    assert_eq!(json_version("crates/hearth-desktop/tauri.conf.json"), v, "tauri.conf.json");
    let status = format!("Status: **v{v}**.");
    assert!(read("README.md").lines().any(|l| l.starts_with(&status)), "README.md has no line starting {status:?}");
    // Internal path dependencies carry the same version.
    let crates = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut seen = 0;
    for entry in std::fs::read_dir(&crates).unwrap() {
        let krate = entry.unwrap().file_name().into_string().unwrap();
        if !crates.join(&krate).join("Cargo.toml").exists() {
            continue;
        }
        let toml = read(&format!("crates/{krate}/Cargo.toml"));
        for line in toml.lines().filter(|l| l.contains("path = \"../hearth-") && l.contains("version")) {
            assert!(line.contains(&format!("version = \"{v}\"")), "crates/{krate}/Cargo.toml: {line}");
            seen += 1;
        }
    }
    assert!(seen > 5, "found only {seen} internal path dependencies with a version");
}
