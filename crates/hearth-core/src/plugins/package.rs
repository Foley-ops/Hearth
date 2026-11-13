//! Reading a Plugin API v1 package (`.hpack`, `PLUGIN_API.md` §2): a zip with `manifest.json`,
//! optional `icon.svg`, `content/`, `plugin.wasm`, `ui/` and `SIGNATURE`.
//!
//! Limits: 50 MB package, 64 KB icon (no scripts), bounded unpacked size (zip bombs). Any entry
//! whose path could escape the package (`..`, absolute, drive letters, backslashes) rejects the
//! whole package.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use serde_json::Value;

use super::content;
use super::manifest::{self, Kind, Manifest};
use crate::{CoreError, CoreResult};

pub const MAX_PACKAGE: usize = 50 * 1024 * 1024;
pub const MAX_ICON: usize = 64 * 1024;
/// Unpacked size cap (a 50 MB zip may not inflate to gigabytes).
pub const MAX_UNPACKED: u64 = 200 * 1024 * 1024;
pub const MAX_ENTRIES: usize = 5000;
pub const SIGNATURE_FILE: &str = "SIGNATURE";

/// A package read into memory: its manifest and every file (path → bytes), signature apart.
#[derive(Debug, Clone)]
pub struct Package {
    pub manifest: Manifest,
    pub files: BTreeMap<String, Vec<u8>>,
    pub signature: Option<Vec<u8>>,
}

fn bad(m: impl Into<String>) -> CoreError {
    CoreError::invalid("package", m)
}

/// A zip entry name that stays inside the package.
pub fn safe_path(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('/')
        && !name.contains('\\')
        && !name.contains('\0')
        && !name.split('/').any(|seg| seg == ".." || seg == ".")
        && !name.chars().nth(1).is_some_and(|c| c == ':')
}

fn check_icon(bytes: &[u8]) -> CoreResult<()> {
    if bytes.len() > MAX_ICON {
        return Err(bad("icon.svg is larger than 64 KB"));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| bad("icon.svg is not text"))?.to_ascii_lowercase();
    if !text.contains("<svg") {
        return Err(bad("icon.svg is not an SVG"));
    }
    for needle in [
        "<script",
        "javascript:",
        "<foreignobject",
        " on",
        "\ton",
        "\non",
        "<iframe",
        "<embed",
        "<object",
        "href=\"http",
        "xlink:href=\"http",
    ] {
        let hit = if needle.trim() == "on" {
            // Event handler attributes: onload=, onclick=, …
            text.match_indices(needle).any(|(i, _)| {
                let rest = &text[i + needle.len()..];
                let name: String = rest.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
                !name.is_empty() && rest[name.len()..].trim_start().starts_with('=')
            })
        } else {
            text.contains(needle)
        };
        if hit {
            return Err(bad("icon.svg may not contain scripts, event handlers or external references"));
        }
    }
    Ok(())
}

/// Unzip with the limits above; rejects unsafe names.
pub fn unzip(bytes: &[u8]) -> CoreResult<BTreeMap<String, Vec<u8>>> {
    if bytes.len() > MAX_PACKAGE {
        return Err(bad("The package is larger than 50 MB"));
    }
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| bad("Not a Hearth package (.hpack is a zip)"))?;
    if z.len() > MAX_ENTRIES {
        return Err(bad("The package has too many files"));
    }
    let mut out = BTreeMap::new();
    let mut total: u64 = 0;
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|_| bad("The package is damaged"))?;
        let name = f.name().map_err(|_| bad("The package has a file name that is not UTF-8"))?.to_string();
        if !safe_path(&name) {
            return Err(bad(format!("The package contains an unsafe path: {name}")));
        }
        if f.is_dir() {
            continue;
        }
        let declared = f.size();
        total += declared;
        if total > MAX_UNPACKED {
            return Err(bad("The package unpacks to more than 200 MB"));
        }
        let mut buf = Vec::with_capacity(declared.min(16 * 1024 * 1024) as usize);
        // Never trust the declared size: read at most one byte more than it.
        (&mut f).take(declared + 1).read_to_end(&mut buf).map_err(|_| bad(format!("{name} could not be read")))?;
        if buf.len() as u64 > declared {
            return Err(bad(format!("{name} is larger than it says")));
        }
        out.insert(name, buf);
    }
    Ok(out)
}

/// The package files a `provides` entry names (one file, or every wanted file under a directory).
pub fn provided_files<'a>(
    files: &'a BTreeMap<String, Vec<u8>>,
    kind: &str,
    path: &str,
) -> Vec<(&'a String, &'a Vec<u8>)> {
    if path.ends_with('/') {
        files.iter().filter(|(n, _)| n.starts_with(path) && content::wanted_in_dir(kind, n)).collect()
    } else {
        files.iter().filter(|(n, _)| n.as_str() == path).collect()
    }
}

/// Read and validate a v1 package for this Hearth version.
pub fn read(bytes: &[u8], hearth: &str) -> CoreResult<Package> {
    let mut files = unzip(bytes)?;
    let signature = files.remove(SIGNATURE_FILE);
    let mtext = files.get("manifest.json").ok_or_else(|| bad("manifest.json is missing"))?;
    let mv: Value = serde_json::from_slice(mtext).map_err(|e| bad(format!("manifest.json is not valid JSON: {e}")))?;
    let manifest = manifest::validate(&mv, hearth).map_err(|e| CoreError::invalid("manifest", e.join("; ")))?;
    if let Some(icon) = files.get("icon.svg") {
        check_icon(icon)?;
    }
    let mut errs = Vec::new();
    for (kind, path) in &manifest.provides {
        let dir = content::KINDS.iter().find(|(k, _)| k == kind).map(|(_, d)| *d).unwrap_or(false);
        if dir != path.ends_with('/') {
            errs.push(format!("provides.{kind} must be a {}", if dir { "directory ending in /" } else { "file" }));
            continue;
        }
        let found = provided_files(&files, kind, path);
        if found.is_empty() {
            errs.push(format!("provides.{kind}: {path} is missing from the package"));
        }
        for (name, bytes) in found {
            match std::str::from_utf8(bytes) {
                Ok(text) => {
                    if let Err(e) = content::validate_file(kind, name, text) {
                        errs.extend(e);
                    }
                }
                Err(_) => errs.push(format!("{name} is not UTF-8 text")),
            }
        }
    }
    if let Some(code) = &manifest.code {
        match files.get(&code.module) {
            Some(w) if w.starts_with(b"\0asm") => {}
            Some(_) => errs.push(format!("{} is not a WebAssembly module", code.module)),
            None => errs.push(format!("{} is missing from the package", code.module)),
        }
    } else if files.keys().any(|n| n.ends_with(".wasm")) {
        errs.push("A content pack may not carry a WebAssembly module".into());
    }
    if manifest.kind == Kind::Content && !manifest.capabilities.is_empty() {
        errs.push("Content packs request no capabilities".into());
    }
    for u in &manifest.ui {
        match files.get(&u.view).map(|b| serde_json::from_slice::<Value>(b)) {
            Some(Ok(v)) => {
                if let Err(e) = content::against(content::UI, &v) {
                    errs.extend(e.into_iter().map(|x| format!("{}: {x}", u.view)));
                }
            }
            Some(Err(e)) => errs.push(format!("{}: not valid JSON: {e}", u.view)),
            None => errs.push(format!("{} is missing from the package", u.view)),
        }
    }
    if !errs.is_empty() {
        return Err(CoreError::invalid("package", errs.join("; ")));
    }
    Ok(Package { manifest, files, signature })
}

/// Build a package zip from (path, bytes) pairs (tests and the developer CLI).
pub fn build(files: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write;
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in files {
        z.start_file(*name, o).expect("zip entry");
        z.write_all(bytes).expect("zip write");
    }
    z.finish().expect("zip").into_inner()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    pub fn content_manifest() -> Value {
        json!({ "api": "1", "id": "org.example.faith", "name": "Faith Studies", "version": "1.0.0", "kind": "content",
            "authors": [{ "name": "Hearth" }], "license": "CC0-1.0", "description": "A course.",
            "provides": { "courses": "content/courses.json" } })
    }

    pub fn courses() -> Vec<u8> {
        json!({ "courses": [{ "key": "faith", "title": "Faith", "grading_scheme": "complete",
            "units": [{ "title": "Unit 1", "lessons": [{ "title": "Lesson 1" }] }] }] })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn reads_a_valid_content_package() {
        let m = content_manifest().to_string();
        let p =
            read(&build(&[("manifest.json", m.as_bytes()), ("content/courses.json", &courses())]), "0.6.0").unwrap();
        assert_eq!(p.manifest.id, "org.example.faith");
        assert!(p.signature.is_none());
    }

    #[test]
    fn path_traversal_rejects_the_package() {
        let m = content_manifest().to_string();
        for evil in ["../escape.json", "content/../../etc/passwd", "/abs.json", "C:/win.ini", "content\\x.json", "./x"]
        {
            let zip = build(&[("manifest.json", m.as_bytes()), ("content/courses.json", &courses()), (evil, b"x")]);
            let e = read(&zip, "0.6.0").unwrap_err().to_string();
            assert!(e.contains("unsafe path"), "{evil}: {e}");
        }
        assert!(safe_path("content/templates/aops-section.json"));
    }

    #[test]
    fn limits_and_contents_are_checked() {
        assert!(read(&vec![0u8; MAX_PACKAGE + 1], "0.6.0").unwrap_err().to_string().contains("50 MB"));
        let m = content_manifest().to_string();
        let big = vec![b' '; MAX_ICON + 1];
        let e = read(
            &build(&[("manifest.json", m.as_bytes()), ("content/courses.json", &courses()), ("icon.svg", &big)]),
            "0.6.0",
        );
        assert!(e.unwrap_err().to_string().contains("64 KB"));
        for icon in [
            "<svg><script>alert(1)</script></svg>",
            "<svg onload=\"x()\"></svg>",
            "<svg><a href=\"javascript:x\"/></svg>",
        ] {
            let e = read(
                &build(&[
                    ("manifest.json", m.as_bytes()),
                    ("content/courses.json", &courses()),
                    ("icon.svg", icon.as_bytes()),
                ]),
                "0.6.0",
            );
            assert!(e.unwrap_err().to_string().contains("scripts"), "{icon}");
        }
        let fine =
            b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1 1\"><rect width=\"1\" height=\"1\"/></svg>";
        read(
            &build(&[("manifest.json", m.as_bytes()), ("content/courses.json", &courses()), ("icon.svg", fine)]),
            "0.6.0",
        )
        .unwrap();
        let e = read(&build(&[("manifest.json", m.as_bytes())]), "0.6.0").unwrap_err().to_string();
        assert!(e.contains("missing from the package"), "{e}");
        let e =
            read(&build(&[("manifest.json", m.as_bytes()), ("content/courses.json", b"{\"courses\": []}")]), "0.6.0")
                .unwrap_err()
                .to_string();
        assert!(e.contains("/courses"), "{e}");
        let e = read(
            &build(&[("manifest.json", m.as_bytes()), ("content/courses.json", &courses()), ("x.wasm", b"\0asm")]),
            "0.6.0",
        )
        .unwrap_err()
        .to_string();
        assert!(e.contains("may not carry"), "{e}");
        assert!(read(b"not a zip", "0.6.0").is_err());
    }
}
