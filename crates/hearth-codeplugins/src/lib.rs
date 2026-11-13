//! Code plugins (PROJECT §8.13): WebAssembly modules run by Extism with no ambient authority.
//!
//! A plugin is an `.hplugin` zip: `manifest.json` (id, version, title, the capabilities it asks
//! for, the reports it adds) and the `.wasm` module. Installing shows the requested capabilities
//! to the guardian, who approves them; only approved capabilities are stored, and every host
//! function checks them on every call. A plugin has no WASI, no filesystem and no network except
//! the `hearth_http_get` host function, limited to domains it was granted.
//!
//! Capabilities:
//! - `read:students`, `read:reading`, `read:courses`, `read:assignments`: read household data
//! - (no write capabilities: plugins never write; Plugin API v1 has them propose drafts the guardian
//!   approves, see `docs/addendum/PLUGIN_API.md` §6)
//! - `report`: add reports that Hearth shows on the Plugins page
//! - `net:<domain>`: HTTP GET to that domain (and its subdomains) only

use std::io::{Cursor, Read};
use std::sync::Arc;
use std::time::Duration;

use hearth_core::auth::Actor;
use hearth_core::blobs::BlobStore;
use hearth_core::db::Pool;
use hearth_core::{CoreError, CoreResult};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

mod host;

pub const READ_ENTITIES: [&str; 4] = ["students", "reading", "courses", "assignments"];
/// Nothing: plugins propose changes as drafts for the guardian instead (Plugin API v1 §6).
pub const WRITE_ENTITIES: [&str; 0] = [];
const MAX_PACKAGE: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReportDecl {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub id: String,
    pub version: String,
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub wasm: String,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub reports: Vec<ReportDecl>,
    #[serde(default)]
    pub license: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityView {
    pub capability: String,
    /// Plain words for the guardian's approval screen.
    pub description: String,
}

/// What the guardian sees before approving an install.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Inspected {
    pub id: String,
    pub title: String,
    pub version: String,
    pub description: String,
    pub capabilities: Vec<CapabilityView>,
    pub reports: Vec<ReportDecl>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PluginView {
    pub id: String,
    pub title: String,
    pub version: String,
    pub enabled: bool,
    pub granted: Vec<CapabilityView>,
    pub reports: Vec<ReportDecl>,
    pub installed_at: String,
}

/// A report a plugin produced.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Report {
    pub title: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
}

fn bad(m: impl Into<String>) -> CoreError {
    CoreError::invalid("plugin", m)
}

/// Is `cap` a capability Hearth knows how to grant?
pub fn valid_capability(cap: &str) -> bool {
    match cap.split_once(':') {
        Some(("read", e)) => READ_ENTITIES.contains(&e),
        Some(("write", e)) => WRITE_ENTITIES.contains(&e),
        Some(("net", d)) => {
            !d.is_empty()
                && d.len() <= 253
                && d.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
                && !d.starts_with('.')
        }
        None => cap == "report",
        _ => false,
    }
}

pub fn describe(cap: &str) -> String {
    match cap {
        "read:students" => "See your students' names, ages and grade levels".into(),
        "read:reading" => "See reading log sessions (dates, minutes, pages, book titles)".into(),
        "read:courses" => "See your courses".into(),
        "read:assignments" => "See assignments, due dates and status".into(),
        "report" => "Add reports to Hearth".into(),
        c => match c.strip_prefix("net:") {
            Some(d) => format!("Send requests to {d} on the internet (it could receive data the plugin can read)"),
            None => c.to_string(),
        },
    }
}

fn views(caps: &[String]) -> Vec<CapabilityView> {
    caps.iter().map(|c| CapabilityView { capability: c.clone(), description: describe(c) }).collect()
}

struct Package {
    manifest: Manifest,
    wasm: Vec<u8>,
}

fn open(bytes: &[u8]) -> CoreResult<Package> {
    if bytes.len() > MAX_PACKAGE {
        return Err(bad("That plugin is too large"));
    }
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| bad("Not a Hearth plugin (.hplugin is a zip)"))?;
    let mut read = |n: &str| -> CoreResult<Vec<u8>> {
        let mut f = z.by_name(n).map_err(|_| bad(format!("{n} is missing from the plugin")))?;
        let mut b = Vec::new();
        f.read_to_end(&mut b).map_err(|_| bad(format!("{n} could not be read")))?;
        Ok(b)
    };
    let manifest: Manifest =
        serde_json::from_slice(&read("manifest.json")?).map_err(|e| bad(format!("manifest.json is not valid: {e}")))?;
    if manifest.kind != "code-plugin" {
        return Err(bad("Only code plugins install here"));
    }
    let id_ok = manifest.id.split('.').count() >= 2
        && manifest.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-');
    if !id_ok {
        return Err(bad("Plugin ids look like org.example.name"));
    }
    if let Some(c) = manifest.capabilities.iter().find(|c| !valid_capability(c)) {
        return Err(bad(format!("Unknown capability {c}")));
    }
    if !manifest.reports.is_empty() && !manifest.capabilities.iter().any(|c| c == "report") {
        return Err(bad("A plugin that adds reports must ask for the report capability"));
    }
    if manifest.wasm.contains("..") || manifest.wasm.starts_with('/') {
        return Err(bad("Bad module name"));
    }
    let wasm = read(&manifest.wasm)?;
    if !wasm.starts_with(b"\0asm") {
        return Err(bad("The module is not WebAssembly"));
    }
    Ok(Package { manifest, wasm })
}

/// Read a plugin file and list what it asks for (nothing is installed).
pub fn inspect(bytes: &[u8]) -> CoreResult<Inspected> {
    let p = open(bytes)?;
    let m = p.manifest;
    Ok(Inspected {
        capabilities: views(&m.capabilities),
        id: m.id,
        title: m.title,
        version: m.version,
        description: m.description,
        reports: m.reports,
    })
}

#[derive(sqlx::FromRow)]
struct Row {
    id: String,
    version: String,
    title: String,
    manifest_json: String,
    wasm_blob: String,
    granted_json: String,
    enabled: bool,
    installed_at: String,
}

impl Row {
    fn manifest(&self) -> CoreResult<Manifest> {
        serde_json::from_str(&self.manifest_json).map_err(CoreError::internal)
    }
    fn granted(&self) -> Vec<String> {
        serde_json::from_str(&self.granted_json).unwrap_or_default()
    }
    fn view(&self) -> CoreResult<PluginView> {
        let m = self.manifest()?;
        let granted = self.granted();
        Ok(PluginView {
            id: self.id.clone(),
            title: self.title.clone(),
            version: self.version.clone(),
            enabled: self.enabled,
            reports: if granted.iter().any(|c| c == "report") { m.reports } else { vec![] },
            granted: views(&granted),
            installed_at: self.installed_at.clone(),
        })
    }
}

async fn row(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<Row> {
    sqlx::query_as("SELECT * FROM code_plugin WHERE id=? AND household_id=?")
        .bind(id)
        .bind(&actor.household_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("plugin"))
}

/// Install with the capabilities the guardian approved. Approving fewer than requested is
/// allowed: the plugin is simply denied the rest when it asks.
pub async fn install(
    pool: &Pool,
    blobs: &BlobStore,
    actor: &Actor,
    bytes: &[u8],
    approved: &[String],
) -> CoreResult<PluginView> {
    actor.require_guardian()?;
    let p = open(bytes)?;
    if let Some(c) = approved.iter().find(|c| !p.manifest.capabilities.contains(c)) {
        return Err(bad(format!("{c} was not requested by this plugin")));
    }
    // Compile once now so a broken module fails at install, not on first use.
    host::compile(&p.wasm)?;
    let blob = blobs.put(&p.wasm)?;
    sqlx::query("DELETE FROM code_plugin WHERE id=? AND household_id=?")
        .bind(&p.manifest.id)
        .bind(&actor.household_id)
        .execute(pool)
        .await?;
    sqlx::query(
        "INSERT INTO code_plugin (id, household_id, version, title, manifest_json, wasm_blob, granted_json, enabled, installed_at)
         VALUES (?,?,?,?,?,?,?,1,?)",
    )
    .bind(&p.manifest.id)
    .bind(&actor.household_id)
    .bind(&p.manifest.version)
    .bind(&p.manifest.title)
    .bind(serde_json::to_string(&p.manifest).map_err(CoreError::internal)?)
    .bind(&blob)
    .bind(serde_json::to_string(approved).map_err(CoreError::internal)?)
    .bind(hearth_core::time::now_iso())
    .execute(pool)
    .await?;
    hearth_core::audit::record(pool, Some(actor), "codeplugin.install", &p.manifest.id, json!({ "granted": approved }))
        .await?;
    row(pool, actor, &p.manifest.id).await?.view()
}

pub async fn list(pool: &Pool, actor: &Actor) -> CoreResult<Vec<PluginView>> {
    actor.require_adult()?;
    let rows: Vec<Row> = sqlx::query_as("SELECT * FROM code_plugin WHERE household_id=? ORDER BY title")
        .bind(&actor.household_id)
        .fetch_all(pool)
        .await?;
    rows.iter().map(Row::view).collect()
}

pub async fn set_enabled(pool: &Pool, actor: &Actor, id: &str, enabled: bool) -> CoreResult<PluginView> {
    actor.require_guardian()?;
    row(pool, actor, id).await?;
    sqlx::query("UPDATE code_plugin SET enabled=? WHERE id=? AND household_id=?")
        .bind(enabled)
        .bind(id)
        .bind(&actor.household_id)
        .execute(pool)
        .await?;
    row(pool, actor, id).await?.view()
}

pub async fn uninstall(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<()> {
    actor.require_guardian()?;
    sqlx::query("DELETE FROM code_plugin WHERE id=? AND household_id=?")
        .bind(id)
        .bind(&actor.household_id)
        .execute(pool)
        .await?;
    hearth_core::audit::record(pool, Some(actor), "codeplugin.uninstall", id, json!({})).await?;
    Ok(())
}

/// Options for running plugin code (tests shorten the timeout).
#[derive(Clone)]
pub struct RunOptions {
    pub timeout: Duration,
    pub http: reqwest::Client,
    /// The date passed to the plugin as `today` (the household's date; tests pin it).
    pub today: Option<String>,
}

impl Default for RunOptions {
    fn default() -> Self {
        RunOptions { timeout: Duration::from_secs(10), http: reqwest::Client::new(), today: None }
    }
}

/// Run one of a plugin's reports. Needs the `report` capability; whatever the plugin reads or
/// fetches while running is checked against its other grants.
pub async fn run_report(
    pool: &Pool,
    blobs: &BlobStore,
    actor: &Actor,
    plugin_id: &str,
    report_id: &str,
    opts: &RunOptions,
) -> CoreResult<Report> {
    actor.require_adult()?;
    let r = row(pool, actor, plugin_id).await?;
    if !r.enabled {
        return Err(bad("This plugin is turned off"));
    }
    let granted = r.granted();
    if !granted.iter().any(|c| c == "report") {
        return Err(CoreError::forbidden("capability denied: report"));
    }
    let m = r.manifest()?;
    if !m.reports.iter().any(|x| x.id == report_id) {
        return Err(CoreError::not_found("report"));
    }
    let wasm = blobs.get(&r.wasm_blob)?;
    let ctx = host::HostCtx {
        pool: pool.clone(),
        household_id: actor.household_id.clone(),
        actor: actor.clone(),
        granted: Arc::new(granted),
        rt: tokio::runtime::Handle::current(),
        http: opts.http.clone(),
        log: Default::default(),
    };
    let today = opts.today.clone().unwrap_or_else(|| chrono::Utc::now().format("%Y-%m-%d").to_string());
    let input = json!({ "report": report_id, "today": today }).to_string();
    let timeout = opts.timeout;
    let out = tokio::task::spawn_blocking(move || host::call(&wasm, ctx, "report", &input, timeout))
        .await
        .map_err(CoreError::internal)??;
    let report: Report =
        serde_json::from_str(&out).map_err(|e| bad(format!("The plugin returned a report Hearth cannot read: {e}")))?;
    if report.rows.len() > 5000 || report.columns.len() > 50 {
        return Err(bad("The plugin's report is too large"));
    }
    Ok(report)
}

/// Build an `.hplugin` from a manifest and module (tests and the example plugin).
pub fn build(manifest: &Value, wasm: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    z.start_file("manifest.json", o).expect("zip entry");
    z.write_all(serde_json::to_string_pretty(manifest).expect("json").as_bytes()).expect("zip write");
    z.start_file(manifest["wasm"].as_str().unwrap_or("plugin.wasm"), o).expect("zip entry");
    z.write_all(wasm).expect("zip write");
    z.finish().expect("zip").into_inner()
}

#[cfg(test)]
mod tests;
