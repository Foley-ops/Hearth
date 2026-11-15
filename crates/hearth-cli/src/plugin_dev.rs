//! The plugin developer kit (Plugin API v1 §11): `hearth-cli plugin new|validate|test|pack`.
//! (`sign`, `verify` and `keygen` are in [`crate::plugin`].)

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use hearth_core::blobs::BlobStore;
use hearth_core::plugins::{self, InstallOptions, package, runtime::RunOptions};
use serde_json::{Value, json};

/// The Hearth version packages are checked against.
const HEARTH: &str = env!("CARGO_PKG_VERSION");

/// The fake clock `plugin test` runs on: a school-day morning in the demo household's week.
pub const TEST_NOW: &str = "2026-11-10T15:00:00Z";

fn last_segment(id: &str) -> &str {
    id.rsplit('.').next().unwrap_or(id)
}

fn title_case(s: &str) -> String {
    s.split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn write(path: &Path, text: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, text).with_context(|| format!("write {}", path.display()))
}

fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default() + "\n"
}

/// `plugin new <id> --kind content|code`: scaffold a project in `<parent>/<last id segment>`.
pub fn new(parent: &Path, id: &str, kind: &str) -> Result<PathBuf> {
    let valid_id = id.split('.').count() >= 3
        && id
            .split('.')
            .all(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'));
    if !valid_id {
        bail!("the id is reverse-DNS in lower case, like org.example.reading-report");
    }
    let dir = parent.join(last_segment(id));
    if dir.exists() {
        bail!("{} already exists", dir.display());
    }
    let name = title_case(last_segment(id));
    match kind {
        "content" => {
            let m = json!({
                "api": "1", "id": id, "name": name, "version": "0.1.0", "kind": "content",
                "authors": [{ "name": "Your name" }], "license": "MIT",
                "description": "Describe what this pack adds.",
                "provides": { "courses": "content/courses.json" }
            });
            write(&dir.join("manifest.json"), &pretty(&m))?;
            let courses = json!({ "courses": [{
                "key": "my-course", "title": format!("{name} (sample course)"), "subject": "Electives",
                "compliance_subjects": [], "grade_band": "1-6", "grading_scheme": "complete",
                "units": [{ "title": "Unit 1", "lessons": [{ "title": "Lesson 1", "objectives": "Write your own objectives.", "est_minutes": 20 }] }]
            }] });
            write(&dir.join("content/courses.json"), &pretty(&courses))?;
            write(
                &dir.join("README.md"),
                &format!(
                    "# {name}\n\nA Hearth content pack (Plugin API v1).\n\n```\nhearth-cli plugin validate .\nhearth-cli plugin pack .\n```\n\nStore a book's structure only, never its text or problems.\n"
                ),
            )?;
        }
        "code" => {
            let m = json!({
                "api": "1", "id": id, "name": name, "version": "0.1.0", "kind": "code",
                "authors": [{ "name": "Your name" }], "license": "MIT",
                "description": "Describe what this plugin shows or proposes.",
                "code": { "module": "plugin.wasm", "exports": ["hearth_init", "run_report", "run_action"],
                          "limits": { "memory_mb": 32, "timeout_ms": 2000 } },
                "capabilities": ["read:students", "ui:report"],
                "ui": [{ "slot": "progress.report", "view": "ui/students.json", "title": format!("{name} report") }],
                "actions": [{ "id": "say_hello", "label": "Say hello", "confirm": null }]
            });
            write(&dir.join("manifest.json"), &pretty(&m))?;
            let crate_name = format!("hearth-plugin-{}", last_segment(id));
            write(
                &dir.join("Cargo.toml"),
                &format!(
                    "[package]\nname = \"{crate_name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\nlicense = \"MIT\"\n\n# A Hearth code plugin, built on its own (not part of any workspace).\n[workspace]\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n[dependencies]\nextism-pdk = \"1\"\nserde_json = \"1\"\n\n[profile.release]\nopt-level = \"s\"\nlto = true\nstrip = true\n"
                ),
            )?;
            write(&dir.join("src/lib.rs"), PDK_TEMPLATE)?;
            // The view's declaration; `run_report` returns the live document.
            let view = json!({ "ui": "1", "title": "Students", "blocks": [{ "type": "text", "text": "Filled in by run_report." }] });
            write(&dir.join("ui/students.json"), &pretty(&view))?;
            write(
                &dir.join("README.md"),
                &format!(
                    "# {name}\n\nA Hearth code plugin (Plugin API v1), written with the Rust PDK (`extism-pdk`).\n\n```\nrustup target add wasm32-unknown-unknown\ncargo build --release --target wasm32-unknown-unknown\nhearth-cli plugin validate .\nhearth-cli plugin test .\nhearth-cli plugin pack .\n```\n\n`plugin pack` takes the module from `plugin.wasm` or, if that is missing, from the release build in `target/`.\nThe plugin can only use the capabilities in `manifest.json` that the guardian grants. Everything it wants to change is proposed with `hearth_draft` and waits for the guardian.\n"
                ),
            )?;
        }
        other => bail!("--kind is content or code, not {other}"),
    }
    Ok(dir)
}

/// The Rust PDK starter: every export reads JSON and returns JSON. Like the starters' manifests
/// above, it is MIT (`plugins/LICENSE`, ADR-165), not AGPL, and it carries that notice itself.
const PDK_TEMPLATE: &str = r#"// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Hearth contributors (Hearth plugin starter, see plugins/LICENSE)
//! A Hearth code plugin (Plugin API v1). Data crosses the boundary as UTF-8 JSON.
use extism_pdk::*;
use serde_json::{Value, json};

#[host_fn("extism:host/user")]
extern "ExtismHost" {
    fn hearth_query(input: String) -> String;
    fn hearth_log(input: String) -> String;
}

fn query(input: Value) -> FnResult<Value> {
    Ok(serde_json::from_str(&unsafe { hearth_query(input.to_string())? })?)
}

#[plugin_fn]
pub fn hearth_init(_input: String) -> FnResult<String> {
    unsafe { hearth_log(json!({ "level": "info", "message": "ready" }).to_string())? };
    Ok(json!({ "ok": true }).to_string())
}

/// A `progress.report` view: a UI document (Plugin API v1 §8).
#[plugin_fn]
pub fn run_report(_input: String) -> FnResult<String> {
    let students = query(json!({ "entity": "students", "fields": ["displayName", "gradeLabel"] }))?;
    let rows: Vec<Value> = students["rows"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|s| json!([s["displayName"], s["gradeLabel"]]))
        .collect();
    Ok(json!({ "ui": "1", "title": "Students", "blocks": [
        { "type": "stat", "label": "Students", "value": rows.len() },
        { "type": "table", "columns": ["Name", "Grade"], "rows": rows },
        { "type": "button", "label": "Say hello", "action": "say_hello" }
    ] })
    .to_string())
}

#[plugin_fn]
pub fn run_action(input: String) -> FnResult<String> {
    let i: Value = serde_json::from_str(&input)?;
    Ok(json!({ "ok": true, "message": format!("Hello from {}", i["action"].as_str().unwrap_or("?")) }).to_string())
}
"#;

/// Top-level entries a package may hold (§2).
fn packable(rel: &str, module: Option<&str>) -> bool {
    rel == "manifest.json"
        || rel == "icon.svg"
        || rel.starts_with("content/")
        || rel.starts_with("ui/")
        || Some(rel) == module
}

fn collect(dir: &Path, base: &Path, out: &mut BTreeMap<String, Vec<u8>>) -> Result<()> {
    for e in std::fs::read_dir(dir).with_context(|| format!("read {}", dir.display()))? {
        let e = e?;
        let p = e.path();
        let rel = p.strip_prefix(base)?.to_string_lossy().replace('\\', "/");
        if e.file_type()?.is_dir() {
            if rel == "target" || rel == "src" || rel.starts_with('.') {
                continue;
            }
            collect(&p, base, out)?;
        } else {
            out.insert(rel, std::fs::read(&p)?);
        }
    }
    Ok(())
}

/// The files of a project as they go into its package.
fn files(dir: &Path) -> Result<(Value, BTreeMap<String, Vec<u8>>)> {
    let mtext = std::fs::read_to_string(dir.join("manifest.json")).context("manifest.json is missing")?;
    let m: Value = serde_json::from_str(&mtext).context("manifest.json is not JSON")?;
    let module = m["code"]["module"].as_str().map(str::to_string);
    let mut all = BTreeMap::new();
    collect(dir, dir, &mut all)?;
    let mut keep: BTreeMap<String, Vec<u8>> = all.into_iter().filter(|(k, _)| packable(k, module.as_deref())).collect();
    if let Some(module) = &module
        && !keep.contains_key(module)
    {
        // Not copied yet: take the release build.
        let release = dir.join("target/wasm32-unknown-unknown/release");
        let built: Vec<PathBuf> = std::fs::read_dir(&release)
            .map(|r| r.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "wasm")).collect())
            .unwrap_or_default();
        match built.as_slice() {
            [one] => {
                keep.insert(module.clone(), std::fs::read(one)?);
            }
            [] => bail!("{module} is missing: build with `cargo build --release --target wasm32-unknown-unknown`"),
            _ => bail!("{module} is missing and {} has several .wasm files", release.display()),
        }
    }
    Ok((m, keep))
}

fn build(files: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    package::build(&refs)
}

/// `plugin validate <dir>`: the manifest and every content file against the schemas, and a code
/// module that loads against Hearth's host functions. Returns the problems (empty when valid).
pub fn validate(dir: &Path) -> Result<Vec<String>> {
    let (m, files) = match files(dir) {
        Ok(x) => x,
        Err(e) => return Ok(vec![e.to_string()]),
    };
    let bytes = build(&files);
    if let Err(e) = package::read(&bytes, HEARTH) {
        return Ok(e.to_string().split("; ").map(str::to_string).collect());
    }
    if let Some(module) = m["code"]["module"].as_str()
        && let Err(e) = plugins::host::compile(&files[module])
    {
        return Ok(vec![e.to_string()]);
    }
    Ok(vec![])
}

/// `plugin pack <dir>`: build `<id>-<version>.hpack` (unsigned; `plugin sign` signs it).
pub fn pack(dir: &Path, out: Option<&Path>) -> Result<PathBuf> {
    let problems = validate(dir)?;
    if !problems.is_empty() {
        bail!("the plugin is not valid:\n  {}", problems.join("\n  "));
    }
    let (m, files) = files(dir)?;
    let name = format!("{}-{}.hpack", m["id"].as_str().unwrap_or("plugin"), m["version"].as_str().unwrap_or("0"));
    let path = out.map(Path::to_path_buf).unwrap_or_else(|| dir.join(name));
    std::fs::write(&path, build(&files))?;
    Ok(path)
}

/// `plugin test <dir>`: install the plugin into a throwaway copy of the demo household, with every
/// capability it asks for, and run `hearth_init`, each declared view and each action on a fake
/// clock. Returns a report with every result and host call.
pub async fn test(dir: &Path) -> Result<Value> {
    let problems = validate(dir)?;
    if !problems.is_empty() {
        bail!("the plugin is not valid:\n  {}", problems.join("\n  "));
    }
    let (m, files) = files(dir)?;
    let bytes = build(&files);
    let pool = hearth_core::db::open_in_memory().await?;
    let demo = crate::seed::seed_demo(&pool).await?;
    let blobs =
        BlobStore::new(&std::env::temp_dir().join(format!("hearth-plugin-test-{}", hearth_core::ids::new_id())));
    let loaded = plugins::install::load(&bytes)?;
    let opts = InstallOptions { approved: loaded.requested(), allow_unsigned: true, ..Default::default() };
    let v = plugins::install(&pool, &blobs, &demo.actor, &bytes, &opts).await?;
    let now = chrono::DateTime::parse_from_rfc3339(TEST_NOW)?.to_utc();
    let run = RunOptions { now: Some(now), ..Default::default() };
    let mut results = Vec::new();
    let record = |what: String, r: Result<Value, String>| match r {
        Ok(out) => json!({ "run": what, "ok": true, "output": out }),
        Err(e) => json!({ "run": what, "ok": false, "error": e }),
    };
    if v.kind == "code" {
        let exports: Vec<String> = m["code"]["exports"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| e.as_str().map(str::to_string))
            .collect();
        if exports.iter().any(|e| e == "hearth_init") {
            // Install already ran it (Plugin API v1 §6) and would have failed if it did not start.
            results.push(json!({ "run": "hearth_init (at install)", "ok": true }));
        }
        for u in m["ui"].as_array().into_iter().flatten() {
            let (slot, view) = (u["slot"].as_str().unwrap_or(""), u["view"].as_str().unwrap_or(""));
            if slot == "assignment_template" {
                continue;
            }
            let params = if slot == "student_tab" { json!({ "student_id": demo.eli }) } else { json!({}) };
            let r = plugins::slots::render(&pool, &blobs, &demo.actor, &v.id, slot, view, params, &run).await;
            results.push(record(format!("view {slot} {view}"), r.map_err(|e| e.to_string())));
        }
        for a in m["actions"].as_array().into_iter().flatten() {
            let id = a["id"].as_str().unwrap_or("");
            let r = plugins::actions::run(&pool, &blobs, &demo.actor, &v.id, id, json!({}), &run).await;
            results.push(record(format!("action {id}"), r.map(|x| json!(x)).map_err(|e| e.to_string())));
        }
    }
    let calls = plugins::audit_log::list(&pool, &demo.actor, Some(&v.id), 1000).await?;
    let drafts = hearth_core::drafts::list(&pool, &demo.actor, Some("pending")).await?.len();
    let _ = std::fs::remove_dir_all(blobs.root());
    Ok(json!({
        "plugin": v.id, "version": v.version, "kind": v.kind, "clock": TEST_NOW,
        "results": results, "drafts": drafts,
        "calls": calls.iter().rev().collect::<Vec<_>>(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("hearth-plugin-dev-{}", hearth_core::ids::new_id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// The S253 check: `plugin new` → `pack` → install round trip.
    #[tokio::test]
    async fn new_pack_install_round_trip() {
        let root = temp();
        let dir = new(&root, "org.example.nature-study", "content").unwrap();
        assert!(validate(&dir).unwrap().is_empty(), "{:?}", validate(&dir));
        let hpack = pack(&dir, None).unwrap();
        assert!(hpack.ends_with("org.example.nature-study-0.1.0.hpack"));
        let names: Vec<String> = package::unzip(&std::fs::read(&hpack).unwrap()).unwrap().into_keys().collect();
        assert_eq!(names, ["content/courses.json", "manifest.json"], "only package files, never README or sources");

        let pool = hearth_core::db::open_in_memory().await.unwrap();
        let demo = crate::seed::seed_demo(&pool).await.unwrap();
        let blobs = BlobStore::new(&root.join("blobs"));
        let opts = InstallOptions { allow_unsigned: true, ..Default::default() };
        let v = plugins::install(&pool, &blobs, &demo.actor, &std::fs::read(&hpack).unwrap(), &opts).await.unwrap();
        assert_eq!((v.id.as_str(), v.version.as_str()), ("org.example.nature-study", "0.1.0"));
        let courses = hearth_core::courses::list(&pool, &demo.actor.household_id, None).await.unwrap();
        assert!(
            courses.iter().any(|c| c.row.title == "Nature Study (sample course)"),
            "the pack's course is installed"
        );
        assert!(new(&root, "org.example.nature-study", "content").is_err(), "never overwrites");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn validate_reports_problems_in_plain_words() {
        let root = temp();
        assert!(new(&root, "Bad Id", "content").is_err());
        assert!(new(&root, "org.example.x", "theme").is_err());
        let dir = new(&root, "org.example.broken", "content").unwrap();
        // Both starters are MIT like the rest of the developer kit (ADR-165).
        let m: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(m["license"], "MIT");
        std::fs::write(dir.join("content/courses.json"), r#"{ "courses": [{ "key": "x" }] }"#).unwrap();
        let problems = validate(&dir).unwrap();
        assert!(problems.iter().any(|p| p.contains("courses")), "{problems:?}");
        // A code project with no build yet says how to build it.
        let code = new(&root, "org.example.hello", "code").unwrap();
        for f in ["Cargo.toml", "src/lib.rs", "README.md", "manifest.json", "ui/students.json"] {
            assert!(code.join(f).exists(), "{f}");
        }
        // The Rust starter says MIT in both manifests and carries the notice in the copied source.
        let lib = std::fs::read_to_string(code.join("src/lib.rs")).unwrap();
        assert!(lib.starts_with("// SPDX-License-Identifier: MIT\n// Copyright (c) 2026 Hearth contributors"), "{lib}");
        assert!(std::fs::read_to_string(code.join("Cargo.toml")).unwrap().contains("license = \"MIT\""));
        let m: Value = serde_json::from_str(&std::fs::read_to_string(code.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(m["license"], "MIT");
        assert!(validate(&code).unwrap()[0].contains("cargo build --release --target wasm32-unknown-unknown"));
        let _ = std::fs::remove_dir_all(root);
    }

    /// `plugin test` runs every export on the demo household and records host calls.
    #[tokio::test(flavor = "multi_thread")]
    async fn test_runs_views_and_actions_with_a_fake_clock() {
        let root = temp();
        let dir = root.join("probe");
        std::fs::create_dir_all(dir.join("ui")).unwrap();
        let wasm = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/plugins/probe-v1.wasm")).unwrap();
        std::fs::write(dir.join("plugin.wasm"), wasm).unwrap();
        let m = json!({ "api": "1", "id": "org.hearth.test.probe", "name": "Probe", "version": "1.0.0", "kind": "code",
            "authors": [{ "name": "Hearth test suite" }], "license": "CC0-1.0", "description": "Test probe.",
            "code": { "module": "plugin.wasm", "exports": ["hearth_init", "on_event", "run_report", "run_action", "render_view"] },
            "capabilities": ["read:students", "ui:report"], "events": [],
            "ui": [{ "slot": "progress.report", "view": "ui/students.json" }],
            "actions": [{ "id": "probe", "label": "Probe", "confirm": null }] });
        std::fs::write(dir.join("manifest.json"), m.to_string()).unwrap();
        std::fs::write(dir.join("ui/students.json"), r#"{ "ui": "1", "title": "Students", "blocks": [] }"#).unwrap();
        let report = test(&dir).await.unwrap();
        let runs: Vec<(&str, bool)> = report["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| (r["run"].as_str().unwrap(), r["ok"].as_bool().unwrap()))
            .collect();
        assert_eq!(
            runs,
            [
                ("hearth_init (at install)", true),
                ("view progress.report ui/students.json", true),
                ("action probe", true)
            ]
        );
        assert_eq!(report["results"][1]["output"]["blocks"][0]["value"], 2, "the demo household has two students");
        let calls = report["calls"].as_array().unwrap();
        let mut functions: Vec<&str> = calls.iter().map(|c| c["function"].as_str().unwrap()).collect();
        functions.sort();
        assert_eq!(functions, ["hearth_log", "hearth_query"], "hearth_init's log at install, then the report's query");
        let query = calls.iter().find(|c| c["function"] == "hearth_query").unwrap();
        assert_eq!(query["at"], TEST_NOW, "runs after install are stamped with the fake clock");
        let _ = std::fs::remove_dir_all(root);
    }
}
