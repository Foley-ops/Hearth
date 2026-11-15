//! Plugin actions (Plugin API v1 §3, §6): a declared action runs the plugin's `run_action` and
//! comes back as a message, drafts for the guardian's inbox, or a file to save. Nothing an action
//! returns is applied: drafts wait for approval, and a download only goes to the person who asked.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Serialize;
use serde_json::{Value, json};

use super::manifest::Manifest;
use super::runtime::{self, RunOptions};
use crate::auth::Actor;
use crate::blobs::BlobStore;
use crate::db::Pool;
use crate::{CoreError, CoreResult, audit};

/// File types an action may hand back.
pub const DOWNLOAD_TYPES: [&str; 6] =
    ["text/csv", "text/plain", "text/markdown", "application/json", "application/pdf", "text/calendar"];

/// A file an action returns, ready for the browser (same shape as other commands' files).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Download {
    pub file_name: String,
    pub mime: String,
    pub data_base64: String,
}

/// What running an action did.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ActionResult {
    pub ok: bool,
    pub message: Option<String>,
    /// Drafts now waiting in the inbox (stored through `hearth_draft` or returned).
    pub drafts: Vec<String>,
    /// Drafts the plugin proposed without the capability (dropped).
    pub refused: usize,
    pub download: Option<Download>,
}

fn bad(msg: impl Into<String>) -> CoreError {
    CoreError::invalid("plugin", msg)
}

/// A plugin-chosen file name, kept to safe characters.
fn file_name(raw: &str) -> CoreResult<String> {
    let name: String =
        raw.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ')).collect();
    let name = name.trim().trim_start_matches('.').to_string();
    if name.is_empty() || name.len() > 120 {
        return Err(bad("The plugin's file needs a name"));
    }
    Ok(name)
}

/// The extension always matches the file type, whatever the plugin named it: `report.pdf.exe` as
/// application/pdf saves as `report_pdf.pdf`.
fn with_extension(name: &str, mime: &str) -> String {
    let ext = match mime {
        "text/csv" => "csv",
        "text/markdown" => "md",
        "application/json" => "json",
        "application/pdf" => "pdf",
        "text/calendar" => "ics",
        _ => "txt",
    };
    // Drop the last part only when it looks like an extension (`.csv`, `.exe`), not `v1.2`.
    let stem = match name.rsplit_once('.') {
        Some((s, ext)) if (1..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphabetic()) => s,
        _ => name,
    };
    let stem = stem.replace('.', "_");
    let stem = if stem.trim().is_empty() { "download".to_string() } else { stem };
    format!("{stem}.{ext}")
}

/// `{ filename, content_type, text | base64 }` → a file for the browser.
fn download(v: &Value) -> CoreResult<Download> {
    let mime = v["content_type"].as_str().unwrap_or("");
    if !DOWNLOAD_TYPES.contains(&mime) {
        return Err(bad(format!("The plugin returned a file of a type Hearth does not save ({mime})")));
    }
    let data = match (v["text"].as_str(), v["base64"].as_str()) {
        (Some(t), None) => STANDARD.encode(t),
        (None, Some(b)) => {
            STANDARD.decode(b).map_err(|_| bad("The plugin's file is not valid base64"))?;
            b.to_string()
        }
        _ => return Err(bad("A plugin file has either text or base64")),
    };
    Ok(Download {
        file_name: with_extension(&file_name(v["filename"].as_str().unwrap_or(""))?, mime),
        mime: mime.into(),
        data_base64: data,
    })
}

/// Run declared action `action` of `plugin_id` with `params`.
pub async fn run(
    pool: &Pool,
    blobs: &BlobStore,
    actor: &Actor,
    plugin_id: &str,
    action: &str,
    params: Value,
    opts: &RunOptions,
) -> CoreResult<ActionResult> {
    actor.require_adult()?;
    let loaded = runtime::load(pool, blobs, actor, plugin_id).await?;
    let m: &Manifest = &loaded.manifest;
    let Some(declared) = m.actions.iter().find(|a| a.id == action) else {
        return Err(CoreError::not_found(format!("action {action}")));
    };
    let params = if params.is_null() { json!({}) } else { params };
    if !params.is_object() {
        return Err(CoreError::invalid("params", "params is an object"));
    }
    // A declared input schema is checked here, for every caller (ADR-172).
    if let Some(schema) = &declared.input_schema {
        let v = crate::ai::validate::compile(schema)?;
        if let Err(errors) = crate::ai::validate::check(&v, &params) {
            return Err(CoreError::invalid("params", errors.join("; ")));
        }
    }
    let input = json!({ "action": action, "params": params });
    let outcome = runtime::run(pool, blobs, actor, plugin_id, "run_action", input, opts).await?;
    let mut drafts = outcome.drafted.clone();
    let result = finish(pool, actor, plugin_id, action, &loaded, outcome, &mut drafts, opts).await;
    // A run an AI app started stores all of its drafts or none (ADR-172): the run worked, but its
    // result did not, so the drafts it stored go too.
    if result.is_err() && opts.ai_app.is_some() {
        crate::drafts::withdraw_pending(pool, &actor.household_id, &drafts).await?;
    }
    result
}

/// Check what `run_action` returned and store the drafts in it.
#[allow(clippy::too_many_arguments)]
async fn finish(
    pool: &Pool,
    actor: &Actor,
    plugin_id: &str,
    action: &str,
    loaded: &runtime::Loaded,
    outcome: runtime::Outcome,
    drafts: &mut Vec<String>,
    opts: &RunOptions,
) -> CoreResult<ActionResult> {
    let ai = outcome.ai.clone();
    let out = outcome.output;
    let ok = out["ok"].as_bool().ok_or_else(|| bad("run_action did not say whether it worked (ok)"))?;
    let message = match &out["message"] {
        Value::Null => None,
        Value::String(s) => Some(s.chars().take(500).collect()),
        _ => return Err(bad("the action's message is text")),
    };
    let download = match &out["download"] {
        Value::Null => None,
        v => Some(download(v)?),
    };
    // Drafts the run stored through hearth_draft (already in `drafts`), then the ones its output
    // returns.
    let mut refused = 0usize;
    // At most MAX_DRAFTS_PER_RUN from the output too; the rest are dropped and counted.
    let proposed = out["drafts"].as_array().cloned().unwrap_or_default();
    refused += proposed.len().saturating_sub(super::host::MAX_DRAFTS_PER_RUN);
    for d in proposed.into_iter().take(super::host::MAX_DRAFTS_PER_RUN) {
        let app = opts.ai_app.as_deref();
        match super::host_fns::propose(pool, &actor.household_id, plugin_id, &loaded.granted, &d, ai.as_ref(), app)
            .await
        {
            Ok(id) => drafts.push(id),
            Err(_) => refused += 1,
        }
    }
    let mut detail = json!({ "action": action, "ok": ok, "drafts": drafts.len(), "refused": refused, "download": download.is_some() });
    if let Some(app) = &opts.ai_app {
        detail["app"] = json!(app);
    }
    audit::record(pool, Some(actor), "plugin.action", plugin_id, detail).await?;
    Ok(ActionResult { ok, message, drafts: drafts.clone(), refused, download })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::plugins::runtime::tests::{PROBE, blobs, install_probe};
    use crate::scheduler::testkit::week;

    #[test]
    fn downloads_are_checked() {
        let d =
            download(&json!({ "filename": "../minutes.csv", "content_type": "text/csv", "text": "a,b\n" })).unwrap();
        assert_eq!((d.file_name.as_str(), d.mime.as_str()), ("minutes.csv", "text/csv"));
        assert_eq!(STANDARD.decode(&d.data_base64).unwrap(), b"a,b\n");
        assert!(download(&json!({ "filename": "x.html", "content_type": "text/html", "text": "<script>" })).is_err());
        assert!(
            download(&json!({ "filename": "x.csv", "content_type": "text/csv", "text": "a", "base64": "YQ==" }))
                .is_err()
        );
        assert!(download(&json!({ "filename": "...", "content_type": "text/csv", "text": "a" })).is_err());
        let d =
            download(&json!({ "filename": "report.pdf.exe", "content_type": "application/pdf", "base64": "JVBERg==" }))
                .unwrap();
        assert_eq!(d.file_name, "report_pdf.pdf", "the extension follows the type");
        let d = download(&json!({ "filename": "notes", "content_type": "text/plain", "text": "hi" })).unwrap();
        assert_eq!(d.file_name, "notes.txt");
        let d = download(&json!({ "filename": "week 46 v1.2", "content_type": "text/csv", "text": "a" })).unwrap();
        assert_eq!(d.file_name, "week 46 v1_2.csv");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn declared_actions_run_and_return_a_message() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_probe(&pool, &b, &w.actor, &[], json!({})).await;
        let r = run(&pool, &b, &w.actor, PROBE, "probe", json!({}), &RunOptions::default()).await.unwrap();
        assert!(r.ok);
        assert_eq!(r.message.as_deref(), Some("did probe"));
        assert!(r.drafts.is_empty() && r.download.is_none());
        assert!(matches!(
            run(&pool, &b, &w.actor, PROBE, "not_declared", json!({}), &RunOptions::default()).await,
            Err(CoreError::NotFound(_))
        ));
        let student = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(run(&pool, &b, &student, PROBE, "probe", json!({}), &RunOptions::default()).await.is_err());
        let audited: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM audit_log WHERE action='plugin.action'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(audited, 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn drafts_proposed_through_an_action_wait_in_the_inbox() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_probe(&pool, &b, &w.actor, &["draft:schedule"], json!({})).await;
        let params = json!({ "call": "draft", "input": { "entity": "schedule", "op": "create", "data": { "title": "Review" } } });
        let r = run(&pool, &b, &w.actor, PROBE, "probe", params, &RunOptions::default()).await.unwrap();
        assert!(r.ok);
        let pending: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM ai_draft WHERE status='pending'").fetch_one(&pool).await.unwrap();
        assert_eq!(pending, 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn returned_drafts_need_their_capability_and_files_come_back() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_probe(&pool, &b, &w.actor, &["draft:schedule"], json!({})).await;
        let output = json!({
            "message": "Planned 1 review",
            "drafts": [
                { "entity": "schedule", "op": "create", "data": { "title": "Review" } },
                { "entity": "assignments", "op": "create", "data": { "title": "Quiz" } }
            ],
            "download": { "filename": "minutes.csv", "content_type": "text/csv", "text": "week,minutes\nW46,185\n" }
        });
        let r = run(&pool, &b, &w.actor, PROBE, "probe", json!({ "output": output }), &RunOptions::default())
            .await
            .unwrap();
        assert_eq!(r.message.as_deref(), Some("Planned 1 review"));
        assert_eq!((r.drafts.len(), r.refused), (1, 1));
        let d = r.download.unwrap();
        assert_eq!((d.file_name.as_str(), d.mime.as_str()), ("minutes.csv", "text/csv"));
        // A file of a type Hearth does not save fails the action.
        let bad = json!({ "output": { "download": { "filename": "x.exe", "content_type": "application/octet-stream", "base64": "AA==" } } });
        assert!(run(&pool, &b, &w.actor, PROBE, "probe", bad, &RunOptions::default()).await.is_err());
    }
}
