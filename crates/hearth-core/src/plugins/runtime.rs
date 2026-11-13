//! Running an installed code plugin's export (Plugin API v1 §6). Looks up the household's install
//! record, refuses plugins that are off or paused, takes the module from the stored package, applies
//! the manifest's limits (capped by the host maxima) and the granted capabilities, and logs the result.

use serde_json::{Value, json};

use super::host::{self, HostCall, HostCtx, Limits};
use super::manifest::Manifest;
use crate::auth::Actor;
use crate::blobs::BlobStore;
use crate::db::Pool;
use crate::{CoreError, CoreResult, audit};

/// Test and developer-kit knobs.
#[derive(Clone, Default)]
pub struct RunOptions {
    /// A fixed clock for `hearth_now` (the developer kit's fake clock).
    pub now: Option<chrono::DateTime<chrono::Utc>>,
    /// Let `hearth_http` reach http://127.0.0.1 (tests only).
    pub allow_local_http: bool,
}

/// The result of a call and the host calls it made.
#[derive(Debug, Clone)]
pub struct Outcome {
    pub output: Value,
    pub calls: Vec<HostCall>,
}

/// What a run needs from the install record.
pub struct Loaded {
    pub manifest: Manifest,
    pub wasm: Vec<u8>,
    pub granted: Vec<String>,
}

/// Load an enabled, unpaused code plugin of this household.
pub async fn load(pool: &Pool, blobs: &BlobStore, actor: &Actor, plugin_id: &str) -> CoreResult<Loaded> {
    let row: Option<(String, String, String, String, bool, bool)> = sqlx::query_as(
        "SELECT api, manifest_json, package_blob, granted_json, enabled, paused FROM plugin_install
         WHERE household_id=? AND plugin_id=? AND kind='code'",
    )
    .bind(&actor.household_id)
    .bind(plugin_id)
    .fetch_optional(pool)
    .await?;
    let (api, manifest, blob, granted, enabled, paused) = row.ok_or_else(|| CoreError::not_found("plugin"))?;
    if api != "1" {
        return Err(CoreError::invalid("plugin", "Only Plugin API v1 code plugins run here"));
    }
    if !enabled || paused {
        return Err(CoreError::invalid("plugin", "This plugin is turned off"));
    }
    if super::kill_switch_on(pool).await? {
        return Err(CoreError::invalid("plugin", "All code plugins are turned off in Settings → Plugins"));
    }
    let manifest: Manifest = serde_json::from_str(&manifest).map_err(CoreError::internal)?;
    let code = manifest.code.clone().ok_or_else(|| CoreError::internal("code plugin without code"))?;
    let files = super::package::unzip(&blobs.get(&blob)?)?;
    let wasm = files.get(&code.module).cloned().ok_or_else(|| CoreError::internal("module missing from package"))?;
    Ok(Loaded { manifest, wasm, granted: serde_json::from_str(&granted).unwrap_or_default() })
}

/// Call `export` of an installed plugin with `input`.
pub async fn run(
    pool: &Pool,
    blobs: &BlobStore,
    actor: &Actor,
    plugin_id: &str,
    export: &str,
    input: Value,
    opts: &RunOptions,
) -> CoreResult<Outcome> {
    actor.require_adult()?;
    let p = load(pool, blobs, actor, plugin_id).await?;
    let code = p.manifest.code.clone().unwrap_or_else(|| unreachable!());
    if !code.exports.iter().any(|e| e == export) {
        return Err(CoreError::invalid("plugin", format!("The plugin does not export {export}")));
    }
    let limits = Limits::resolve(&code.limits);
    run_module(pool, actor, plugin_id, &p.wasm, p.granted, export, input, limits, opts).await
}

/// Run a module directly (the runtime and the developer kit's `plugin test`).
#[allow(clippy::too_many_arguments)]
pub async fn run_module(
    pool: &Pool,
    actor: &Actor,
    plugin_id: &str,
    wasm: &[u8],
    granted: Vec<String>,
    export: &str,
    input: Value,
    limits: Limits,
    opts: &RunOptions,
) -> CoreResult<Outcome> {
    let mut ctx = HostCtx::new(pool.clone(), actor.clone(), plugin_id, granted);
    ctx.now = opts.now;
    ctx.allow_local_http = opts.allow_local_http;
    let calls = ctx.calls.clone();
    let wasm = wasm.to_vec();
    let export_name = export.to_string();
    let result = tokio::task::spawn_blocking(move || host::call(&wasm, ctx, &export_name, &input, limits))
        .await
        .map_err(CoreError::internal)?;
    let calls = calls.lock().unwrap().clone();
    super::audit_log::record(pool, &actor.household_id, plugin_id, &calls).await?;
    match result {
        Ok(output) => Ok(Outcome { output, calls }),
        Err(e) => {
            // Over a limit, denied, or failed: the call is aborted and logged (§6, §10).
            audit::record(
                pool,
                Some(actor),
                "plugin.callFailed",
                plugin_id,
                json!({ "export": export, "error": e.to_string() }),
            )
            .await?;
            Err(e)
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::plugins::{InstallOptions, install, package};
    use crate::scheduler::testkit::week;

    pub const PROBE: &str = "org.hearth.test.probe";

    /// A v1 code package around the probe module.
    pub fn probe_package(version: &str, caps: &[&str], events: &[&str], limits: Value) -> Vec<u8> {
        let wasm = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/plugins/probe-v1.wasm")).unwrap();
        let mut caps: Vec<String> = caps.iter().map(|c| c.to_string()).collect();
        if !caps.iter().any(|c| c == "ui:report") {
            caps.push("ui:report".into());
        }
        let m = json!({ "api": "1", "id": PROBE, "name": "Probe", "version": version, "kind": "code",
            "authors": [{ "name": "Hearth test suite" }], "license": "CC0-1.0", "description": "Test probe.",
            "code": { "module": "plugin.wasm", "exports": ["hearth_init", "on_event", "run_report", "run_action", "render_view"], "limits": limits },
            "capabilities": caps, "events": events,
            "ui": [{ "slot": "progress.report", "view": "ui/report.json" }],
            "actions": [{ "id": "probe", "label": "Probe", "confirm": null }] });
        let view = json!({ "ui": "1", "title": "Probe report", "blocks": [] }).to_string();
        package::build(&[
            ("manifest.json", m.to_string().as_bytes()),
            ("plugin.wasm", &wasm),
            ("ui/report.json", view.as_bytes()),
        ])
    }

    pub fn blobs() -> BlobStore {
        BlobStore::new(&std::env::temp_dir().join(format!("hearth-rt-{}", crate::ids::new_id())))
    }

    /// Install the probe with every requested capability granted.
    pub async fn install_probe(pool: &Pool, b: &BlobStore, actor: &Actor, caps: &[&str], limits: Value) {
        let mut all: Vec<String> = caps.iter().map(|c| c.to_string()).collect();
        all.push("ui:report".into());
        let opts = InstallOptions { approved: all, allow_unsigned: true, ..Default::default() };
        install(pool, b, actor, &probe_package("1.0.0", caps, &[], limits), &opts).await.unwrap();
    }

    pub async fn action(pool: &Pool, b: &BlobStore, actor: &Actor, params: Value) -> CoreResult<Outcome> {
        let input = json!({ "action": "probe", "params": params });
        run(pool, b, actor, PROBE, "run_action", input, &RunOptions::default()).await
    }

    #[test]
    fn limits_default_and_are_capped() {
        let none = Limits::resolve(&Default::default());
        assert_eq!((none.memory_mb, none.timeout_ms, none.max_output_kb), (64, 2000, 1024));
        let greedy = crate::plugins::manifest::Limits {
            memory_mb: Some(4096),
            timeout_ms: Some(600_000),
            max_output_kb: Some(99_999),
        };
        let l = Limits::resolve(&greedy);
        assert_eq!((l.memory_mb, l.timeout_ms, l.max_output_kb), (128, 10_000, 4096));
    }

    /// The S243 check: a module that loops forever is stopped at its timeout.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_endless_loop_is_stopped_at_the_timeout() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_probe(&pool, &b, &w.actor, &[], json!({ "timeout_ms": 300 })).await;
        let started = std::time::Instant::now();
        let e = action(&pool, &b, &w.actor, json!({ "misbehave": "spin" })).await.unwrap_err();
        assert!(e.to_string().contains("300 ms"), "{e}");
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "stopped promptly: {:?}", started.elapsed());
        let logged: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM audit_log WHERE action='plugin.callFailed'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(logged, 1, "the aborted call is logged");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn output_and_memory_limits_abort_the_call() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_probe(&pool, &b, &w.actor, &[], json!({ "memory_mb": 32, "max_output_kb": 1024 })).await;
        let e = action(&pool, &b, &w.actor, json!({ "misbehave": "big" })).await.unwrap_err();
        assert!(e.to_string().contains("output limit") || e.to_string().contains("MB of memory"), "{e}");
        let e = action(&pool, &b, &w.actor, json!({ "misbehave": "memory" })).await.unwrap_err();
        assert!(e.to_string().contains("32 MB"), "{e}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn now_and_log_need_no_capability_and_calls_are_logged() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_probe(&pool, &b, &w.actor, &[], json!({})).await;
        let fixed = chrono::DateTime::parse_from_rfc3339("2026-11-12T15:00:00Z").unwrap().to_utc();
        let input = json!({ "action": "probe", "params": { "call": "now", "input": {} } });
        let out = run(
            &pool,
            &b,
            &w.actor,
            PROBE,
            "run_action",
            input,
            &RunOptions { now: Some(fixed), ..Default::default() },
        )
        .await
        .unwrap();
        assert_eq!(out.output["result"]["utc"], "2026-11-12T15:00:00Z");
        assert_eq!(out.output["result"]["household_tz"], "America/Chicago");
        action(&pool, &b, &w.actor, json!({ "call": "log", "input": { "level": "info", "message": "hi" } }))
            .await
            .unwrap();
        let logged = crate::plugins::audit_log::list(&pool, &w.actor, Some(PROBE), 10).await.unwrap();
        assert_eq!(logged.iter().map(|c| c.function.as_str()).collect::<Vec<_>>(), ["hearth_log", "hearth_now"]);
        assert!(logged.iter().all(|c| c.allowed && c.capability.is_none()));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn off_paused_or_killed_plugins_do_not_run() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_probe(&pool, &b, &w.actor, &[], json!({})).await;
        crate::settings::set(&pool, crate::plugins::KILL_SWITCH, &true).await.unwrap();
        assert!(action(&pool, &b, &w.actor, json!({})).await.unwrap_err().to_string().contains("turned off"));
        crate::settings::set(&pool, crate::plugins::KILL_SWITCH, &false).await.unwrap();
        action(&pool, &b, &w.actor, json!({})).await.unwrap();
        crate::plugins::set_enabled(&pool, &b, &w.actor, PROBE, false).await.unwrap();
        assert!(action(&pool, &b, &w.actor, json!({})).await.is_err());
        let student = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(action(&pool, &b, &student, json!({})).await.is_err(), "students never run plugins");
    }

    /// The S244 check: a missing capability is denied, the call aborts, and the denial is logged.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_missing_capability_is_denied_and_logged() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_probe(&pool, &b, &w.actor, &["read:schedule"], json!({})).await;
        let e =
            action(&pool, &b, &w.actor, json!({ "call": "query", "input": { "entity": "grades" } })).await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
        assert!(e.to_string().contains("read:grades"), "{e}");
        let e = action(
            &pool,
            &b,
            &w.actor,
            json!({ "call": "draft", "input": { "entity": "schedule", "op": "create", "data": {} } }),
        )
        .await
        .unwrap_err();
        assert!(e.to_string().contains("draft:schedule"), "{e}");
        let logged = crate::plugins::audit_log::list(&pool, &w.actor, Some(PROBE), 10).await.unwrap();
        let denied: Vec<_> =
            logged.iter().filter(|c| !c.allowed).map(|c| c.capability.clone().unwrap_or_default()).collect();
        assert_eq!(denied.len(), 2);
        assert!(denied.contains(&"read:grades".to_string()) && denied.contains(&"draft:schedule".to_string()));
        let drafts: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_draft").fetch_one(&pool).await.unwrap();
        assert_eq!(drafts, 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn granted_reads_return_rows_and_drafts_wait_for_the_guardian() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_probe(&pool, &b, &w.actor, &["read:students", "draft:schedule"], json!({})).await;
        let out = action(
            &pool,
            &b,
            &w.actor,
            json!({ "call": "query", "input": { "entity": "students", "fields": ["displayName"] } }),
        )
        .await
        .unwrap();
        assert!(!out.output["result"]["rows"].as_array().unwrap().is_empty());
        let blocks_before: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM schedule_block").fetch_one(&pool).await.unwrap();
        let data = json!({ "title": "Nature walk", "startAt": "2026-11-13T09:00:00", "durationMin": 30 });
        let out = action(
            &pool,
            &b,
            &w.actor,
            json!({ "call": "draft", "input": { "entity": "schedule", "op": "create", "data": data } }),
        )
        .await
        .unwrap();
        let id = out.output["result"]["draft_id"].as_str().unwrap().to_string();
        let (status, source, plugin): (String, String, String) =
            sqlx::query_as("SELECT status, source, plugin_id FROM ai_draft WHERE id=?")
                .bind(&id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!((status.as_str(), source.as_str(), plugin.as_str()), ("pending", "plugin", PROBE));
        let blocks_after: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM schedule_block").fetch_one(&pool).await.unwrap();
        assert_eq!(blocks_before, blocks_after, "plugins never write directly");
    }

    /// A one-route local server: every request gets `200 ok`; returns its port and a hit counter.
    fn local_server() -> (u16, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let h = hits.clone();
        std::thread::spawn(move || {
            for mut s in listener.incoming().flatten() {
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf);
                h.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let _ =
                    s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nX-Probe: yes\r\nConnection: close\r\n\r\nok");
            }
        });
        (port, hits)
    }

    async fn call_with(
        pool: &Pool,
        b: &BlobStore,
        actor: &Actor,
        call: &str,
        input: Value,
        local: bool,
    ) -> CoreResult<Value> {
        let input = json!({ "action": "probe", "params": { "call": call, "input": input } });
        let opts = RunOptions { allow_local_http: local, ..Default::default() };
        run(pool, b, actor, PROBE, "run_action", input, &opts).await.map(|o| o.output["result"].clone())
    }

    /// The S246 check: `net:` reaches only the listed hosts.
    #[tokio::test(flavor = "multi_thread")]
    async fn net_reaches_only_listed_hosts() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_probe(&pool, &b, &w.actor, &["net:127.0.0.1"], json!({})).await;
        let (port, hits) = local_server();
        let ok = call_with(&pool, &b, &w.actor, "http", json!({ "url": format!("http://127.0.0.1:{port}/ok") }), true)
            .await
            .unwrap();
        assert_eq!((ok["status"].as_u64(), ok["body"].as_str()), (Some(200), Some("ok")));
        assert_eq!(ok["headers"]["x-probe"], "yes");
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);
        // Same server, a host name that is not listed: denied before any request is made.
        let e = call_with(&pool, &b, &w.actor, "http", json!({ "url": format!("http://localhost:{port}/ok") }), true)
            .await
            .unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)) && e.to_string().contains("net:localhost"), "{e}");
        // Outside tests only https is allowed, even to a listed host.
        let e = call_with(&pool, &b, &w.actor, "http", json!({ "url": format!("http://127.0.0.1:{port}/ok") }), false)
            .await
            .unwrap_err();
        assert!(e.to_string().contains("only https"), "{e}");
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);
        let logged = crate::plugins::audit_log::list(&pool, &w.actor, Some(PROBE), 10).await.unwrap();
        assert!(logged.iter().any(|c| !c.allowed && c.capability.as_deref() == Some("net:localhost")));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn storage_is_private_capped_and_needs_the_capability() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_probe(&pool, &b, &w.actor, &["storage"], json!({ "memory_mb": 128 })).await;
        let a = &w.actor;
        call_with(&pool, &b, a, "kv_set", json!({ "key": "streak", "value": { "days": 3 } }), false).await.unwrap();
        let got = call_with(&pool, &b, a, "kv_get", json!({ "key": "streak" }), false).await.unwrap();
        assert_eq!(got["value"]["days"], 3);
        let big = "x".repeat(super::super::host_fns::KV_QUOTA as usize);
        assert!(call_with(&pool, &b, a, "kv_set", json!({ "key": "big", "value": big }), false).await.is_err());
        let del = call_with(&pool, &b, a, "kv_delete", json!({ "key": "streak" }), false).await.unwrap();
        assert_eq!(del["deleted"], true);
        assert_eq!(
            call_with(&pool, &b, a, "kv_get", json!({ "key": "streak" }), false).await.unwrap()["value"],
            Value::Null
        );
        // Uninstall removes the plugin's storage and says so first.
        call_with(&pool, &b, a, "kv_set", json!({ "key": "k", "value": 1 }), false).await.unwrap();
        let preview = crate::plugins::uninstall_preview(&pool, a, PROBE).await.unwrap();
        assert_eq!(preview.removes.get("storage"), Some(&1));
        crate::plugins::uninstall(&pool, a, PROBE, true).await.unwrap();
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM plugin_kv").fetch_one(&pool).await.unwrap();
        assert_eq!(left, 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn storage_without_the_capability_is_denied() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_probe(&pool, &b, &w.actor, &[], json!({})).await;
        let e = call_with(&pool, &b, &w.actor, "kv_get", json!({ "key": "x" }), false).await.unwrap_err();
        assert!(e.to_string().contains("storage"), "{e}");
    }

    /// The install screen reads a package without installing it; an update lists what it adds.
    #[tokio::test(flavor = "multi_thread")]
    async fn preview_shows_what_a_package_asks_for() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        let pkg = probe_package("1.0.0", &["read:grades"], &["week.started"], json!({}));
        let p = crate::plugins::preview(&pool, &w.actor, &pkg, &[]).await.unwrap();
        assert_eq!((p.id.as_str(), p.version.as_str(), p.kind.as_str()), (PROBE, "1.0.0", "code"));
        assert_eq!(p.signature["status"], "unsigned");
        assert_eq!(p.requested, ["read:grades", "ui:report", "events:week.started"]);
        assert_eq!(p.events, ["week.started"]);
        assert_eq!(p.actions[0]["id"], "probe");
        assert!(p.installed_version.is_none() && p.added.is_empty());
        let none: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM plugin_install").fetch_one(&pool).await.unwrap();
        assert_eq!(none, 0, "previewing installs nothing");
        install_probe(&pool, &b, &w.actor, &["read:grades"], json!({})).await;
        let next = probe_package("1.1.0", &["read:grades", "read:portfolio"], &[], json!({}));
        let p = crate::plugins::preview(&pool, &w.actor, &next, &[]).await.unwrap();
        assert_eq!(p.installed_version.as_deref(), Some("1.0.0"));
        assert_eq!(p.added, ["read:portfolio"]);
        let student = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(crate::plugins::preview(&pool, &student, &next, &[]).await.is_err());
        // Approving the new capability on the install screen activates the update at once.
        let approved = ["read:grades", "read:portfolio", "ui:report"].map(String::from).to_vec();
        let opts = InstallOptions { approved, allow_unsigned: true, ..Default::default() };
        let v = install(&pool, &b, &w.actor, &next, &opts).await.unwrap();
        assert_eq!(v.version, "1.1.0");
        assert!(v.pending.is_none());
        assert!(v.granted.contains(&"read:portfolio".to_string()));
    }
}
