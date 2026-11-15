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
    /// The model gateway for `hearth_ai_complete`.
    pub ai: Option<std::sync::Arc<crate::ai::gateway::Gateway>>,
    /// On a hosted Hearth: `hearth_http` reaches public addresses only, looking names up through
    /// this on every connection (ADR-160).
    pub public_only: Option<std::sync::Arc<dyn crate::egress::Resolve>>,
    /// A connected AI app started this run (its connection id; Plugin API §9, ADR-172). Drafts
    /// carry it, and the run only reads and proposes: storage writes and network requests are
    /// refused.
    pub ai_app: Option<String>,
}

/// The result of a call and the host calls it made.
#[derive(Debug, Clone)]
pub struct Outcome {
    pub output: Value,
    pub calls: Vec<HostCall>,
    /// Where the run's last AI answer came from, for the drafts it returns.
    pub ai: Option<crate::ai::gateway::Provenance>,
    /// The drafts `hearth_draft` stored during the run.
    pub drafted: Vec<String>,
}

/// Why a plugin does not run now (Hearth's words, safe to show an AI app).
pub const TURNED_OFF: &str = "This plugin is turned off";
pub const KILL_SWITCH_ON: &str = "All code plugins are turned off in Settings → Plugins";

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
        return Err(CoreError::invalid("plugin", TURNED_OFF));
    }
    if super::kill_switch_on(pool).await? {
        return Err(CoreError::invalid("plugin", KILL_SWITCH_ON));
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
    if !actor.is_guardian() && super::query::guardian_only_plugin(&p.granted) {
        return Err(CoreError::forbidden(
            "This plugin can see compliance records or progress flags, so only a guardian can open it",
        ));
    }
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
    ctx.ai = opts.ai.clone();
    ctx.ai_app = opts.ai_app.clone();
    if let Some(r) = &opts.public_only {
        ctx.http = super::host_fns::public_http_client(r.clone());
        ctx.public_only = true;
    }
    let calls = ctx.calls.clone();
    let last_ai = ctx.last_ai.clone();
    let drafted = ctx.drafted.clone();
    let wasm = wasm.to_vec();
    let export_name = export.to_string();
    let result = tokio::task::spawn_blocking(move || host::call(&wasm, ctx, &export_name, &input, limits))
        .await
        .map_err(CoreError::internal)?;
    let calls = calls.lock().unwrap().clone();
    super::audit_log::record(pool, &actor.household_id, plugin_id, &calls).await?;
    match result {
        Ok(output) => {
            Ok(Outcome { output, calls, ai: last_ai.lock().unwrap().clone(), drafted: drafted.lock().unwrap().clone() })
        }
        Err(e) => {
            // Over a limit, denied, or failed: the call is aborted and logged (§6, §10).
            let mut detail = json!({ "export": export, "error": e.to_string() });
            // A run an AI app started stores all of its drafts or none (ADR-172).
            if opts.ai_app.is_some() {
                let ids = drafted.lock().unwrap().clone();
                let n = crate::drafts::withdraw_pending(pool, &actor.household_id, &ids).await?;
                detail["withdrawn"] = json!(n);
            }
            audit::record(pool, Some(actor), "plugin.callFailed", plugin_id, detail).await?;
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
        // Newest first by time: the log above, the probe's own hearth_init log at install, then the
        // hearth_now call stamped with the fake (earlier) clock.
        assert_eq!(
            logged.iter().map(|c| c.function.as_str()).collect::<Vec<_>>(),
            ["hearth_log", "hearth_log", "hearth_now"]
        );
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
        crate::plugins::set_enabled(&pool, &b, &w.actor, PROBE, false, None, false).await.unwrap();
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

    /// ADR-160: on a hosted Hearth a listed host still reaches public addresses only, whether it
    /// is a literal address or a name that resolves to this computer.
    #[tokio::test(flavor = "multi_thread")]
    async fn hosted_net_reaches_public_addresses_only() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_probe(&pool, &b, &w.actor, &["net:127.0.0.1", "net:inside.example"], json!({})).await;
        let (port, hits) = local_server();
        let dns = crate::egress::tests::Rebinding::new(&[&["127.0.0.1"]]);
        let opts = RunOptions { allow_local_http: true, public_only: Some(dns.clone()), ..Default::default() };
        let call = |url: String| {
            let input = json!({ "action": "probe", "params": { "call": "http", "input": { "url": url } } });
            let (pool, b, actor, opts) = (pool.clone(), b.clone(), w.actor.clone(), opts.clone());
            async move { run(&pool, &b, &actor, PROBE, "run_action", input, &opts).await }
        };
        let e = call(format!("http://127.0.0.1:{port}/ok")).await.unwrap_err();
        assert!(e.to_string().contains("public internet addresses only"), "{e}");
        let e = call(format!("https://inside.example:{port}/ok")).await.unwrap_err();
        assert!(e.to_string().contains("not on the public internet"), "{e}");
        assert_eq!(dns.asked(), ["inside.example"]);
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 0, "nothing reached this computer");
    }

    /// ADR-160: `hearth_init` (install, update, approval, enable, resume) runs under the same guard
    /// on a hosted Hearth, so a plugin cannot reach this server's network while it starts.
    #[tokio::test(flavor = "multi_thread")]
    async fn hosted_hearth_init_reaches_public_addresses_only() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        let (port, hits) = local_server();
        let dns = crate::egress::tests::Rebinding::new(&[&["127.0.0.1"]]);
        let caps = ["net:127.0.0.1", "net:inside.example"];
        for url in [format!("http://127.0.0.1:{port}/ok"), format!("https://inside.example:{port}/ok")] {
            // The probe's hearth_init calls hearth_http with its config defaults.
            let mut files = package::unzip(&probe_package("1.0.0", &caps, &[], json!({}))).unwrap();
            let mut m: Value = serde_json::from_slice(&files["manifest.json"]).unwrap();
            m["config_schema"] = json!({ "type": "object", "properties": {
                "init_call": { "type": "string", "default": "http" },
                "init_input": { "type": "object", "default": { "url": url } } } });
            files.insert("manifest.json".into(), m.to_string().into_bytes());
            let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
            let mut approved: Vec<String> = caps.iter().map(|c| c.to_string()).collect();
            approved.push("ui:report".into());
            let opts =
                InstallOptions { approved, allow_unsigned: true, public_only: Some(dns.clone()), ..Default::default() };
            let e = install(&pool, &b, &w.actor, &package::build(&refs), &opts).await.unwrap_err().to_string();
            assert!(e.contains("public internet addresses only") || e.contains("not on the public internet"), "{e}");
        }
        assert_eq!(dns.asked(), ["inside.example"], "the name was looked up through the guard");
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 0, "nothing reached this computer");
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

    /// §6: `hearth_init` runs at install and enable; a plugin that does not start is not installed.
    #[tokio::test(flavor = "multi_thread")]
    async fn hearth_init_runs_at_install_and_enable() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_probe(&pool, &b, &w.actor, &[], json!({})).await;
        let inits = || async {
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM plugin_call_log WHERE function='hearth_log'")
                .fetch_one(&pool)
                .await
                .unwrap()
        };
        assert_eq!(inits().await, 1, "hearth_init ran (it logs once)");
        crate::plugins::set_enabled(&pool, &b, &w.actor, PROBE, false, None, false).await.unwrap();
        assert_eq!(inits().await, 1, "disabling runs nothing");
        crate::plugins::set_enabled(&pool, &b, &w.actor, PROBE, true, None, false).await.unwrap();
        assert_eq!(inits().await, 2, "enabling runs hearth_init again");

        // A plugin whose hearth_init fails is refused, and nothing is installed.
        let mut files = package::unzip(&probe_package("1.0.0", &[], &[], json!({}))).unwrap();
        let mut m: Value = serde_json::from_slice(&files["manifest.json"]).unwrap();
        m["id"] = json!("org.hearth.test.fail-init");
        files.insert("manifest.json".into(), m.to_string().into_bytes());
        let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
        let opts = InstallOptions { approved: vec!["ui:report".into()], allow_unsigned: true, ..Default::default() };
        let e = install(&pool, &b, &w.actor, &package::build(&refs), &opts).await.unwrap_err();
        assert!(e.to_string().contains("could not start"), "{e}");
        let n: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM plugin_install WHERE plugin_id='org.hearth.test.fail-init'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(n, 0);
    }

    /// Gate 20: start-up code (`_initialize`, the start section) runs before the call timer, so fuel
    /// bounds it; an endless loop there is stopped quickly and nothing hangs.
    #[tokio::test(flavor = "multi_thread")]
    async fn start_up_code_cannot_run_forever() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let wat = r#"(module
            (func (export "_initialize") (loop $l (br $l)))
            (func (export "run_action") (result i32) (i32.const 0)))"#;
        let ctx = HostCtx::new(pool.clone(), w.actor.clone(), "org.hearth.test.spin-init", vec![]);
        let limits = Limits::resolve(&crate::plugins::manifest::Limits { timeout_ms: Some(300), ..Default::default() });
        let started = std::time::Instant::now();
        let r = tokio::task::spawn_blocking(move || host::call(wat.as_bytes(), ctx, "run_action", &json!({}), limits))
            .await
            .unwrap();
        assert!(r.is_err(), "the endless start-up loop is stopped");
        assert!(started.elapsed() < std::time::Duration::from_secs(20), "stopped promptly: {:?}", started.elapsed());
    }

    /// Gate 20: a run may make at most MAX_HOST_CALLS host calls; the rest fail and are not logged.
    #[tokio::test(flavor = "multi_thread")]
    async fn host_calls_per_run_are_capped() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_probe(&pool, &b, &w.actor, &[], json!({ "timeout_ms": 10000 })).await;
        let e = action(&pool, &b, &w.actor, json!({ "misbehave": "flood" })).await.unwrap_err();
        assert!(e.to_string().contains("host calls"), "{e}");
        let logged: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM plugin_call_log WHERE function='hearth_log'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(logged as usize, host::MAX_HOST_CALLS + 1, "the cap, plus hearth_init's log at install");
    }

    /// Gate 20: headers that would change where a request goes cannot be set.
    #[tokio::test(flavor = "multi_thread")]
    async fn routing_headers_cannot_be_set() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_probe(&pool, &b, &w.actor, &["net:127.0.0.1"], json!({})).await;
        let (port, hits) = local_server();
        for h in ["Host", "transfer-encoding", "Connection"] {
            let input = json!({ "url": format!("http://127.0.0.1:{port}/"), "headers": { h: "other.example" } });
            let e = call_with(&pool, &b, &w.actor, "http", input, true).await.unwrap_err();
            assert!(e.to_string().contains("cannot be set"), "{h}: {e}");
        }
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 0, "no request was made");
        let ok = json!({ "url": format!("http://127.0.0.1:{port}/"), "headers": { "Accept": "text/plain" } });
        assert_eq!(call_with(&pool, &b, &w.actor, "http", ok, true).await.unwrap()["status"], 200);
    }

    /// Gate 20: a view a co-teacher opens cannot read guardian-only data through the plugin.
    #[tokio::test(flavor = "multi_thread")]
    async fn co_teachers_cannot_read_compliance_through_a_plugin() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_probe(&pool, &b, &w.actor, &["read:compliance", "read:students"], json!({})).await;
        let co = Actor { role: crate::auth::Role::Coteacher, ..w.actor.clone() };
        let q = |entity: &str| json!({ "call": "query", "input": { "entity": entity } });
        // A plugin that can see compliance runs and shows only for guardians, so nothing it learned
        // (in its views, storage or actions) reaches a co-teacher.
        assert!(matches!(action(&pool, &b, &co, q("compliance")).await, Err(CoreError::Forbidden(_))));
        assert!(matches!(action(&pool, &b, &co, q("students")).await, Err(CoreError::Forbidden(_))));
        assert!(crate::plugins::slots::contributions(&pool, &co, "progress.report").await.unwrap().is_empty());
        action(&pool, &b, &w.actor, q("compliance")).await.unwrap();
        assert_eq!(crate::plugins::slots::contributions(&pool, &w.actor, "progress.report").await.unwrap().len(), 1);
    }

    /// The same plugin without compliance grants is open to co-teachers.
    #[tokio::test(flavor = "multi_thread")]
    async fn co_teachers_use_plugins_that_cannot_see_compliance() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_probe(&pool, &b, &w.actor, &["read:students"], json!({})).await;
        let co = Actor { role: crate::auth::Role::Coteacher, ..w.actor.clone() };
        action(&pool, &b, &co, json!({ "call": "query", "input": { "entity": "students" } })).await.unwrap();
        assert_eq!(crate::plugins::slots::contributions(&pool, &co, "progress.report").await.unwrap().len(), 1);
    }

    /// Gate 20: a paused plugin runs nothing, not even hearth_init; resuming starts it.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_paused_plugin_does_not_init_until_resumed() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_probe(&pool, &b, &w.actor, &[], json!({})).await;
        let inits = || async {
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM plugin_call_log WHERE function='hearth_log'")
                .fetch_one(&pool)
                .await
                .unwrap()
        };
        assert_eq!(inits().await, 1);
        crate::plugins::control::pause(&pool, &w.actor, PROBE).await.unwrap();
        crate::plugins::set_enabled(&pool, &b, &w.actor, PROBE, false, None, false).await.unwrap();
        crate::plugins::set_enabled(&pool, &b, &w.actor, PROBE, true, None, false).await.unwrap();
        let opts = InstallOptions { approved: vec!["ui:report".into()], allow_unsigned: true, ..Default::default() };
        install(&pool, &b, &w.actor, &probe_package("1.0.1", &[], &[], json!({})), &opts).await.unwrap();
        assert_eq!(inits().await, 1, "no init while paused (enable or update)");
        crate::plugins::events::resume(&pool, &b, &w.actor, PROBE, None).await.unwrap();
        assert_eq!(inits().await, 2, "resume runs hearth_init");
    }

    /// Gate 20: an update keeps only grants the new version still asks for.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_update_drops_grants_it_no_longer_asks_for() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_probe(&pool, &b, &w.actor, &["read:grades", "read:students"], json!({})).await;
        let opts = InstallOptions { allow_unsigned: true, ..Default::default() };
        let v = install(&pool, &b, &w.actor, &probe_package("1.1.0", &["read:students"], &[], json!({})), &opts)
            .await
            .unwrap();
        assert!(v.pending.is_none());
        assert!(!v.granted.contains(&"read:grades".to_string()), "{:?}", v.granted);
        // Asking for it again later needs a fresh approval.
        let v = install(
            &pool,
            &b,
            &w.actor,
            &probe_package("1.2.0", &["read:students", "read:grades"], &[], json!({})),
            &opts,
        )
        .await
        .unwrap();
        assert_eq!(v.pending.as_ref().map(|p| p.added.clone()), Some(vec!["read:grades".to_string()]));
    }

    /// Gate 20: an install refused because hearth_init failed leaves nothing behind.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_refused_install_leaves_nothing_behind() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        let mut files = package::unzip(&probe_package("1.0.0", &["storage"], &[], json!({}))).unwrap();
        let mut m: Value = serde_json::from_slice(&files["manifest.json"]).unwrap();
        m["id"] = json!("org.hearth.test.fail-init");
        files.insert("manifest.json".into(), m.to_string().into_bytes());
        let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
        let opts = InstallOptions {
            approved: vec!["storage".into(), "ui:report".into()],
            allow_unsigned: true,
            ..Default::default()
        };
        assert!(install(&pool, &b, &w.actor, &package::build(&refs), &opts).await.is_err());
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM plugin_kv").fetch_one(&pool).await.unwrap();
        assert_eq!(left, 0);
    }

    /// Gate 20: the quota counts every key; replacing a key counts its new size only.
    #[tokio::test(flavor = "multi_thread")]
    async fn storage_quota_spans_keys_and_replaces_in_place() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_probe(&pool, &b, &w.actor, &["storage"], json!({})).await;
        // Fill to just under the quota with rows written directly (moving 10 MB through the module is slow).
        let chunk = super::super::host_fns::KV_QUOTA / 4;
        for k in ["a", "b", "c"] {
            sqlx::query("INSERT INTO plugin_kv (household_id, plugin_id, key, value_json, size, updated_at) VALUES (?,?,?,'0',?,'x')")
                .bind(&w.actor.household_id)
                .bind(PROBE)
                .bind(k)
                .bind(chunk)
                .execute(&pool)
                .await
                .unwrap();
        }
        let a = &w.actor;
        let big = "x".repeat(chunk as usize + 10);
        let e = call_with(&pool, &b, a, "kv_set", json!({ "key": "d", "value": big }), false).await.unwrap_err();
        assert!(e.to_string().contains("storage is full"), "{e}");
        // Replacing "a" with a small value fits, and frees its old size.
        call_with(&pool, &b, a, "kv_set", json!({ "key": "a", "value": 1 }), false).await.unwrap();
        call_with(&pool, &b, a, "kv_set", json!({ "key": "d", "value": "small" }), false).await.unwrap();
    }

    // ---- S299: hearth_ai_complete

    mod ai {
        use std::sync::Arc;

        use super::*;
        use crate::ai::Locality;
        use crate::ai::gateway::Gateway;
        use crate::ai::mock::{MockFactory, MockProvider, MockReply};
        use crate::ai::policy::{FeatureSetting, save_setting};
        use crate::ai::providers::{self, NewProvider, ProviderKind};
        use crate::ai::secrets::MemorySecrets;
        use crate::auth::Actor;

        struct Ai {
            pool: Pool,
            b: BlobStore,
            actor: Actor,
            gw: Arc<Gateway>,
            mock: Arc<MockProvider>,
        }

        /// The probe installed with `caps`, one model (local unless `cloud`), and the plugin's AI
        /// switch on when it may have one.
        async fn setup(caps: &[&str], replies: Vec<MockReply>, cloud: bool, allow: Option<crate::ai::DataClass>) -> Ai {
            let pool = open_in_memory().await.unwrap();
            let w = week(&pool).await;
            let b = blobs();
            install_probe(&pool, &b, &w.actor, caps, json!({})).await;
            let url = if cloud { "https://api.example.com/v1" } else { "http://localhost:11434/v1" };
            let p = providers::add(
                &pool,
                &MemorySecrets::default(),
                &w.actor,
                NewProvider {
                    kind: ProviderKind::OpenaiCompat,
                    label: "M".into(),
                    base_url: url.into(),
                    api_key: None,
                },
                false,
            )
            .await
            .unwrap();
            sqlx::query("INSERT INTO ai_model (id, provider_id, name, tier, caps_json, probed_at) VALUES ('m', ?, 'mock', 'small', '{\"jsonSchema\":true}', 'now')")
                .bind(&p.id)
                .execute(&pool)
                .await
                .unwrap();
            if caps.contains(&"ai:complete") {
                let s = FeatureSetting { enabled: true, allow_cloud: allow, ..Default::default() };
                save_setting(&pool, &w.actor, &format!("plugin:{PROBE}"), &s).await.unwrap();
            }
            let locality = if cloud { Locality::Cloud } else { Locality::Local };
            let mock = Arc::new(MockProvider::new("m", locality).on("plugin@0", replies));
            let gw = Arc::new(Gateway::new(pool.clone(), Arc::new(MemorySecrets::default()), false));
            gw.set_factory(Arc::new(MockFactory::one(&p.id, mock.clone())));
            Ai { pool, b, actor: w.actor, gw, mock }
        }

        async fn ask(a: &Ai, input: Value) -> CoreResult<Value> {
            let opts = RunOptions { ai: Some(a.gw.clone()), ..Default::default() };
            let input = json!({ "action": "probe", "params": { "call": "ai", "input": input } });
            run(&a.pool, &a.b, &a.actor, PROBE, "run_action", input, &opts).await.map(|o| o.output["result"].clone())
        }

        fn msg(text: &str, class: &str) -> Value {
            json!({ "messages": [{ "role": "user", "content": text }], "data_class": class })
        }

        async fn log(pool: &Pool) -> Vec<(String, String, String)> {
            sqlx::query_as("SELECT actor, COALESCE(feature_key, ''), outcome FROM ai_call_log ORDER BY rowid")
                .fetch_all(pool)
                .await
                .unwrap()
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn ai_complete_needs_capability() {
            let a = setup(&["read:students"], vec![MockReply::Text("x".into())], false, None).await;
            let e = ask(&a, msg("hi", "D0")).await.unwrap_err();
            assert!(e.to_string().contains("capability denied: ai:complete"), "{e}");
            assert!(log(&a.pool).await.is_empty());
            assert_eq!(a.mock.requests().len(), 0);
            let denied: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM plugin_call_log WHERE function='hearth_ai_complete' AND allowed=0",
            )
            .fetch_one(&a.pool)
            .await
            .unwrap();
            assert_eq!(denied, 1, "the refused host call is in the plugin's call log");
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn feature_off_refused_and_logged() {
            let a = setup(&["ai:complete"], vec![MockReply::Text("x".into())], false, None).await;
            save_setting(&a.pool, &a.actor, &format!("plugin:{PROBE}"), &FeatureSetting::default()).await.unwrap();
            assert!(ask(&a, msg("hi", "D0")).await.is_err());
            assert_eq!(
                log(&a.pool).await,
                [(format!("plugin:{PROBE}"), format!("plugin:{PROBE}"), "denied_feature_off".into())]
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn routes_to_local_mock_pseudonymized() {
            let a = setup(&["ai:complete"], vec![MockReply::Text("Student A wrote well".into())], false, None).await;
            let r = ask(&a, msg("Eli wrote a poem", "D1")).await.unwrap();
            assert_eq!(r, json!({ "output": "Student A wrote well" }), "no read:students, so no names back");
            let sent = a.mock.seen_text();
            assert!(sent.contains("Student A") && !sent.contains("Eli"), "{sent}");
            assert_eq!(log(&a.pool).await, [(format!("plugin:{PROBE}"), format!("plugin:{PROBE}"), "ok".into())]);
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn names_restored_only_with_read_students() {
            let a = setup(
                &["ai:complete", "read:students"],
                vec![MockReply::Text("Student A wrote well".into())],
                false,
                None,
            )
            .await;
            assert_eq!(ask(&a, msg("Eli wrote a poem", "D1")).await.unwrap(), json!({ "output": "Eli wrote well" }));
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn declared_d0_with_read_grades_is_d2() {
            let a = setup(
                &["ai:complete", "read:grades"],
                vec![MockReply::Text("x".into())],
                true,
                Some(crate::ai::DataClass::D1),
            )
            .await;
            let e = ask(&a, msg("hello", "D0")).await.unwrap_err();
            assert!(e.to_string().contains("cloud"), "{e}");
            assert_eq!(a.mock.requests().len(), 0);
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn d3_declared_refused() {
            let a = setup(&["ai:complete"], vec![MockReply::Text("x".into())], false, None).await;
            assert!(ask(&a, msg("notes", "D3")).await.is_err());
            assert_eq!(a.mock.requests().len(), 0);
            assert_eq!(
                log(&a.pool).await,
                [(format!("plugin:{PROBE}"), format!("plugin:{PROBE}"), "denied_d3_plugin".into())],
                "the attempt is in the AI log"
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn schema_validated_and_repaired() {
            let replies =
                vec![MockReply::InvalidJson("{\"sum\": \"five\"}".into()), MockReply::Json(json!({ "sum": 5 }))];
            let a = setup(&["ai:complete"], replies, false, None).await;
            let schema =
                json!({ "type": "object", "properties": { "sum": { "type": "integer" } }, "required": ["sum"] });
            let mut input = msg("2 + 3?", "D0");
            input["schema"] = schema;
            assert_eq!(ask(&a, input).await.unwrap(), json!({ "output": { "sum": 5 } }));
            assert_eq!(a.mock.requests().len(), 2);
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn hang_stops_at_plugin_deadline() {
            let a = setup(&["ai:complete"], vec![MockReply::Hang], false, None).await;
            let started = std::time::Instant::now();
            assert!(ask(&a, msg("hi", "D0")).await.is_err());
            assert!(started.elapsed() < std::time::Duration::from_secs(8), "{:?}", started.elapsed());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn later_draft_carries_provenance() {
            let a =
                setup(&["ai:complete", "draft:lessons"], vec![MockReply::Text("A lesson idea".into())], false, None)
                    .await;
            let opts = RunOptions { ai: Some(a.gw.clone()), ..Default::default() };
            let draft = json!({ "entity": "lessons", "op": "create", "data": { "title": "From AI" } });
            let params =
                json!({ "call": "ai", "input": msg("Suggest a lesson", "D0"), "output": { "drafts": [draft] } });
            let r = crate::plugins::actions::run(&a.pool, &a.b, &a.actor, PROBE, "probe", params, &opts).await.unwrap();
            assert_eq!(r.drafts.len(), 1);
            let (provider, model, hash): (Option<String>, Option<String>, Option<String>) =
                sqlx::query_as("SELECT provider_id, model, input_hash FROM ai_draft WHERE id=?")
                    .bind(&r.drafts[0])
                    .fetch_one(&a.pool)
                    .await
                    .unwrap();
            assert!(provider.is_some() && model.as_deref() == Some("mock") && hash.is_some_and(|h| h.len() == 64));
        }
    }
}
