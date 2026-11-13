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
    /// A fixed "now" (the developer kit's fake clock); real time when `None`.
    pub now: Option<chrono::DateTime<chrono::Utc>>,
    pub calls: Arc<Mutex<Vec<HostCall>>>,
    /// The first capability the plugin was denied during this call.
    pub denied: Arc<Mutex<Option<String>>>,
    /// The first host-function failure during this call (its message is lost inside the wasm trap).
    pub failed: Arc<Mutex<Option<String>>>,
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
            now: None,
            calls: Arc::default(),
            denied: Arc::default(),
            failed: Arc::default(),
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
}

type HostFn = fn(&HostCtx, Value) -> Result<Value, HostError>;

/// The capability a call needs, for the log (`None` for functions every plugin has).
fn capability_of(function: &str, input: &Value) -> Option<String> {
    let entity = input["entity"].as_str().unwrap_or("?");
    match function {
        "hearth_query" => Some(format!("read:{entity}")),
        "hearth_draft" => Some(format!("draft:{entity}")),
        "hearth_kv_get" | "hearth_kv_set" | "hearth_kv_delete" => Some("storage".into()),
        "hearth_http" => Some(format!(
            "net:{}",
            input["url"]
                .as_str()
                .and_then(|u| u.split("://").nth(1))
                .and_then(|r| r.split(['/', ':', '?']).next())
                .unwrap_or("?")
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
    let raw: String = plugin.memory_get_val(&inputs[0])?;
    let input: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    let capability = capability_of(name, &input);
    let result = dispatch(name)(ctx, input);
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
    let mut b = PluginBuilder::new(manifest).with_wasi(false);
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
    let denied = ctx.denied.clone();
    let failed = ctx.failed.clone();
    let mut plugin = builder(wasm, limits, ctx)
        .build()
        .map_err(|e| CoreError::invalid("plugin", format!("The plugin cannot be loaded: {e}")))?;
    if !plugin.function_exists(export) {
        return Err(CoreError::invalid("plugin", format!("The plugin has no {export} export")));
    }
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
            let why = if msg.contains("timeout") || msg.contains("interrupt") {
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
