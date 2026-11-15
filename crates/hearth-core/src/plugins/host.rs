//! The code-plugin runtime (Plugin API v1 §6): an Extism host with a fresh instance per call, no
//! WASI (time comes from `hearth_now`), no file system, sockets or environment. Everything a
//! plugin does goes through the host functions below, each checked against the capabilities the
//! guardian granted, and every call is recorded (§10).
//!
//! Limits come from the manifest, capped by the host maxima: memory ≤ 128 MB, time ≤ 10 s,
//! output ≤ 4 MB. Going over aborts the call and is logged.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use extism::{CurrentPlugin, Manifest as XManifest, PTR, PluginBuilder, UserData, Val, Wasm};
use serde::Serialize;
use serde_json::Value;

use super::manifest::Limits as ManifestLimits;
use crate::auth::Actor;
use crate::db::Pool;
use crate::{CoreError, CoreResult};

pub const MAX_MEMORY_MB: u32 = 128;
pub const MAX_TIMEOUT_MS: u64 = 10_000;
pub const MAX_OUTPUT_KB: u32 = 4096;
const DEFAULT_MEMORY_MB: u32 = 64;
const DEFAULT_TIMEOUT_MS: u64 = 2000;
const DEFAULT_OUTPUT_KB: u32 = 1024;
/// Host calls one run may make; past it every call fails (and is not recorded), so a plugin cannot
/// flood memory, the call log or the database.
pub const MAX_HOST_CALLS: usize = 10_000;
/// Drafts one run may propose.
pub const MAX_DRAFTS_PER_RUN: usize = 100;
/// Fuel (about one unit per wasm instruction) for start-up code: the start section and
/// `_initialize`/`__wasm_call_ctors`, which run before the call timer starts.
pub const INIT_FUEL: u64 = 200_000_000;
/// A ceiling far above what the 10 s timeout allows, so calls stay governed by the timeout; Extism
/// needs a call fuel limit whenever start-up fuel is limited.
pub const CALL_FUEL: u64 = 100_000_000_000;

/// Host functions that change something other than a draft (plugin storage) or reach outside
/// Hearth: refused in a run a connected AI app started (ADR-172).
pub const WRITES: [&str; 3] = ["hearth_kv_set", "hearth_kv_delete", "hearth_http"];

/// Why a run an AI app started was stopped, in fixed words: the denial reaches the app, so it
/// never carries text the plugin chose (a URL's host, for one; the host-call log keeps it).
pub const AI_APP_STORAGE_DENIED: &str = "capability denied: storage from an AI app";
pub const AI_APP_NET_DENIED: &str = "capability denied: network requests from an AI app";

/// The host functions a plugin may import (namespace `extism:host/user`).
pub const FUNCTIONS: [&str; 9] = [
    "hearth_query",
    "hearth_draft",
    "hearth_kv_get",
    "hearth_kv_set",
    "hearth_kv_delete",
    "hearth_http",
    "hearth_ai_complete",
    "hearth_log",
    "hearth_now",
];

/// Effective limits for one call.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    pub memory_mb: u32,
    pub timeout_ms: u64,
    pub max_output_kb: u32,
}

impl Limits {
    /// The manifest's limits, defaulted and capped by the host maxima.
    pub fn resolve(m: &ManifestLimits) -> Limits {
        Limits {
            memory_mb: m.memory_mb.unwrap_or(DEFAULT_MEMORY_MB).clamp(1, MAX_MEMORY_MB),
            timeout_ms: m.timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS).clamp(1, MAX_TIMEOUT_MS),
            max_output_kb: m.max_output_kb.unwrap_or(DEFAULT_OUTPUT_KB).clamp(1, MAX_OUTPUT_KB),
        }
    }
}

/// One host-function call, for the audit log (§10).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HostCall {
    pub function: String,
    pub capability: Option<String>,
    pub allowed: bool,
    pub bytes_in: usize,
    pub bytes_out: usize,
    pub at: String,
}

/// Why a host function refused or failed.
#[derive(Debug, Clone)]
pub enum HostError {
    /// The plugin lacks this capability.
    Denied(String),
    /// Bad input or a failure while serving the call.
    Failed(String),
}

impl From<CoreError> for HostError {
    fn from(e: CoreError) -> Self {
        match e {
            CoreError::Forbidden(m) => HostError::Denied(m),
            other => HostError::Failed(other.to_string()),
        }
    }
}

/// What a call can reach. Cloned into every host function.
#[derive(Clone)]
pub struct HostCtx {
    pub pool: Pool,
    pub actor: Actor,
    pub plugin_id: String,
    pub granted: Arc<Vec<String>>,
    pub rt: tokio::runtime::Handle,
    pub http: reqwest::Client,
    /// Tests reach a local stand-in server over plain http.
    pub allow_local_http: bool,
    /// A hosted Hearth: `hearth_http` reaches public addresses only (ADR-160).
    pub public_only: bool,
    /// A fixed "now" (the developer kit's fake clock); real time when `None`.
    pub now: Option<chrono::DateTime<chrono::Utc>>,
    pub calls: Arc<Mutex<Vec<HostCall>>>,
    /// The first capability the plugin was denied during this call.
    pub denied: Arc<Mutex<Option<String>>>,
    /// The first host-function failure during this call (its message is lost inside the wasm trap).
    pub failed: Arc<Mutex<Option<String>>>,
    /// When the call's time runs out; host calls after it fail, and network waits stop at it.
    pub deadline: Arc<std::sync::OnceLock<std::time::Instant>>,
    /// Drafts proposed in this run.
    pub drafts: Arc<std::sync::atomic::AtomicUsize>,
    /// The ids of the drafts `hearth_draft` stored in this run.
    pub drafted: Arc<Mutex<Vec<String>>>,
    /// The model gateway, for `hearth_ai_complete` (none during install hooks and in tests that
    /// do not need it).
    pub ai: Option<Arc<crate::ai::gateway::Gateway>>,
    /// Where this run's last AI answer came from; drafts proposed after it carry it.
    pub last_ai: Arc<Mutex<Option<crate::ai::gateway::Provenance>>>,
    /// The connected AI app that started this run (ADR-172): it may only read and propose drafts.
    pub ai_app: Option<String>,
}

impl HostCtx {
    pub fn new(pool: Pool, actor: Actor, plugin_id: &str, granted: Vec<String>) -> Self {
        HostCtx {
            pool,
            actor,
            plugin_id: plugin_id.to_string(),
            granted: Arc::new(granted),
            rt: tokio::runtime::Handle::current(),
            http: super::host_fns::http_client(),
            allow_local_http: false,
            public_only: false,
            now: None,
            calls: Arc::default(),
            denied: Arc::default(),
            failed: Arc::default(),
            deadline: Arc::default(),
            drafts: Arc::default(),
            drafted: Arc::default(),
            ai: None,
            last_ai: Arc::default(),
            ai_app: None,
        }
    }

    pub fn has(&self, cap: &str) -> bool {
        self.granted.iter().any(|g| g == cap)
    }

    /// Fail with `Denied` unless `cap` was granted.
    pub fn require(&self, cap: &str) -> Result<(), HostError> {
        if self.has(cap) { Ok(()) } else { Err(HostError::Denied(format!("capability denied: {cap}"))) }
    }

    pub fn now(&self) -> chrono::DateTime<chrono::Utc> {
        self.now.unwrap_or_else(chrono::Utc::now)
    }

    /// Time left before the deadline (`None`: no deadline).
    pub fn remaining(&self) -> Option<Duration> {
        self.deadline.get().map(|d| d.saturating_duration_since(std::time::Instant::now()))
    }
}

type HostFn = fn(&HostCtx, Value) -> Result<Value, HostError>;

/// The capability a call needs, for the log (`None` for functions every plugin has).
fn capability_of(function: &str, input: &Value) -> Option<String> {
    let entity = input["entity"].as_str().unwrap_or("?");
    match function {
        "hearth_query" => Some(format!("read:{entity}")),
        "hearth_draft" => Some(format!("draft:{entity}")),
        "hearth_kv_get" | "hearth_kv_set" | "hearth_kv_delete" => Some("storage".into()),
        // The same parsing as the check in hearth_http, so the log names the host that was checked.
        "hearth_http" => Some(format!(
            "net:{}",
            input["url"].as_str().and_then(super::host_fns::net_host).unwrap_or_else(|| "?".into())
        )),
        "hearth_ai_complete" => Some("ai:complete".into()),
        _ => None,
    }
}

fn dispatch(name: &str) -> HostFn {
    match name {
        "hearth_query" => super::host_fns::query,
        "hearth_draft" => super::host_fns::draft,
        "hearth_kv_get" => super::host_fns::kv_get,
        "hearth_kv_set" => super::host_fns::kv_set,
        "hearth_kv_delete" => super::host_fns::kv_delete,
        "hearth_http" => super::host_fns::http,
        "hearth_ai_complete" => super::host_fns::ai_complete,
        "hearth_log" => super::host_fns::log,
        _ => super::host_fns::now,
    }
}

fn serve(
    name: &'static str,
    plugin: &mut CurrentPlugin,
    inputs: &[Val],
    outputs: &mut [Val],
    ctx: &HostCtx,
) -> Result<(), extism::Error> {
    // Ceilings for one run: the number of host calls, and its time (a host call after the deadline fails).
    if ctx.calls.lock().unwrap().len() >= MAX_HOST_CALLS {
        ctx.failed
            .lock()
            .unwrap()
            .get_or_insert_with(|| format!("it made more than {MAX_HOST_CALLS} host calls in one run"));
        return Err(extism::Error::msg("host call limit reached"));
    }
    if ctx.remaining().is_some_and(|r| r.is_zero()) {
        ctx.failed.lock().unwrap().get_or_insert_with(|| "its time ran out during a host call".into());
        return Err(extism::Error::msg("time is up"));
    }
    let raw: String = plugin.memory_get_val(&inputs[0])?;
    let input: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    let capability = capability_of(name, &input);
    let result = if name == "hearth_draft" && ctx.drafts.load(std::sync::atomic::Ordering::SeqCst) >= MAX_DRAFTS_PER_RUN
    {
        Err(HostError::Failed(format!("a run may propose at most {MAX_DRAFTS_PER_RUN} drafts")))
    } else if ctx.ai_app.is_some() && WRITES.contains(&name) {
        // A run an AI app started only reads and proposes drafts (ADR-172).
        let why = if name == "hearth_http" { AI_APP_NET_DENIED } else { AI_APP_STORAGE_DENIED };
        Err(HostError::Denied(why.to_string()))
    } else {
        dispatch(name)(ctx, input)
    };
    if name == "hearth_draft" && result.is_ok() {
        ctx.drafts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
    let at = ctx.now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let (allowed, out) = match result {
        Ok(v) => (true, Ok(v.to_string())),
        Err(HostError::Denied(m)) => {
            let mut d = ctx.denied.lock().unwrap();
            if d.is_none() {
                *d = Some(m.trim_start_matches("capability denied: ").to_string());
            }
            (false, Err(extism::Error::msg(m)))
        }
        Err(HostError::Failed(m)) => {
            ctx.failed.lock().unwrap().get_or_insert_with(|| m.clone());
            (true, Err(extism::Error::msg(m)))
        }
    };
    ctx.calls.lock().unwrap().push(HostCall {
        function: name.to_string(),
        capability,
        allowed,
        bytes_in: raw.len(),
        bytes_out: out.as_ref().map(|o| o.len()).unwrap_or(0),
        at,
    });
    let out = out?;
    let handle = plugin.memory_new(&out)?;
    if !outputs.is_empty() {
        outputs[0] = plugin.memory_to_val(handle);
    }
    Ok(())
}

fn builder(wasm: &[u8], limits: Limits, ctx: HostCtx) -> PluginBuilder<'static> {
    // 64 KiB pages; no WASI, so no clocks, files, sockets or environment (time is hearth_now).
    let manifest = XManifest::new([Wasm::data(wasm.to_vec())])
        .with_timeout(Duration::from_millis(limits.timeout_ms))
        .with_memory_max(limits.memory_mb * 16);
    // Fuel bounds start-up code, which runs before the call timer (see INIT_FUEL).
    let mut b = PluginBuilder::new(manifest)
        .with_wasi(false)
        .with_fuel_limit(CALL_FUEL)
        .with_initialization_fuel_limit(INIT_FUEL);
    for name in FUNCTIONS {
        let data = UserData::new(ctx.clone());
        b = b.with_function(name, [PTR], [PTR], data, move |plugin, inputs, outputs, user| {
            let ctx = user.get()?;
            let ctx = ctx.lock().unwrap().clone();
            serve(name, plugin, inputs, outputs, &ctx)
        });
    }
    b
}

/// Check that a module loads and links against Hearth's host functions (at install). The stand-in
/// functions refuse everything: nothing runs.
pub fn compile(wasm: &[u8]) -> CoreResult<()> {
    let manifest = XManifest::new([Wasm::data(wasm.to_vec())]).with_timeout(Duration::from_secs(5));
    let mut b = PluginBuilder::new(manifest).with_wasi(false);
    for name in FUNCTIONS {
        b = b.with_function(name, [PTR], [PTR], UserData::new(()), |_, _, _, _| Err(extism::Error::msg("not running")));
    }
    b.build().map(|_| ()).map_err(|e| CoreError::invalid("plugin", format!("The module cannot be loaded: {e}")))
}

/// Run one export with JSON input in a fresh instance (blocking: call from `spawn_blocking`).
pub fn call(wasm: &[u8], ctx: HostCtx, export: &str, input: &Value, limits: Limits) -> CoreResult<Value> {
    let deadline = ctx.deadline.clone();
    let denied = ctx.denied.clone();
    let failed = ctx.failed.clone();
    let mut plugin = builder(wasm, limits, ctx)
        .build()
        .map_err(|e| CoreError::invalid("plugin", format!("The plugin cannot be loaded: {e}")))?;
    if !plugin.function_exists(export) {
        return Err(CoreError::invalid("plugin", format!("The plugin has no {export} export")));
    }
    // The host-call clock starts here, after compiling and before start-up code (Extism's own timer
    // starts a little later, after start-up), so time spent in host calls during start-up counts too.
    let _ = deadline.set(std::time::Instant::now() + Duration::from_millis(limits.timeout_ms));
    let out = plugin.call::<String, String>(export, input.to_string());
    let out = match out {
        Ok(o) => o,
        Err(e) => {
            if let Some(cap) = denied.lock().unwrap().clone() {
                return Err(CoreError::forbidden(format!("capability denied: {cap}")));
            }
            if let Some(m) = failed.lock().unwrap().clone() {
                return Err(CoreError::invalid("plugin", format!("The plugin failed: {m}")));
            }
            let msg = e.to_string();
            let why = if msg.contains("fuel") {
                "The plugin did more work than Hearth allows for one call (or in its start-up code) and was stopped"
                    .to_string()
            } else if msg.contains("timeout") || msg.contains("interrupt") {
                format!("The plugin ran longer than its {} ms limit and was stopped", limits.timeout_ms)
            } else if msg.contains("memory") || msg.contains("grow") || msg.contains("out of bounds") || msg == "oom" {
                format!("The plugin used more than its {} MB of memory and was stopped", limits.memory_mb)
            } else {
                format!("The plugin failed: {msg}")
            };
            return Err(CoreError::invalid("plugin", why));
        }
    };
    if out.len() > limits.max_output_kb as usize * 1024 {
        return Err(CoreError::invalid(
            "plugin",
            format!("The plugin returned more than its {} KB output limit", limits.max_output_kb),
        ));
    }
    serde_json::from_str(&out)
        .map_err(|e| CoreError::invalid("plugin", format!("The plugin returned something that is not JSON: {e}")))
}
