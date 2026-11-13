//! Host function bodies (Plugin API v1 §6). Each takes the plugin's JSON input and returns JSON,
//! or refuses. Capability checks happen here, before any work.

use serde_json::{Value, json};

use super::host::{HostCtx, HostError};

fn later(name: &str) -> Result<Value, HostError> {
    Err(HostError::Failed(format!("{name} is not available in this Hearth yet")))
}

pub fn query(_ctx: &HostCtx, _input: Value) -> Result<Value, HostError> {
    later("hearth_query")
}

pub fn draft(_ctx: &HostCtx, _input: Value) -> Result<Value, HostError> {
    later("hearth_draft")
}

pub fn kv_get(_ctx: &HostCtx, _input: Value) -> Result<Value, HostError> {
    later("hearth_kv_get")
}

pub fn kv_set(_ctx: &HostCtx, _input: Value) -> Result<Value, HostError> {
    later("hearth_kv_set")
}

pub fn kv_delete(_ctx: &HostCtx, _input: Value) -> Result<Value, HostError> {
    later("hearth_kv_delete")
}

pub fn http(_ctx: &HostCtx, _input: Value) -> Result<Value, HostError> {
    later("hearth_http")
}

pub fn ai_complete(_ctx: &HostCtx, _input: Value) -> Result<Value, HostError> {
    later("hearth_ai_complete")
}

/// `{ level, message }` → `{ ok }`. Kept with the call log; no capability needed.
pub fn log(_ctx: &HostCtx, input: Value) -> Result<Value, HostError> {
    let level = input["level"].as_str().unwrap_or("info");
    if !["debug", "info", "warn", "error"].contains(&level) {
        return Err(HostError::Failed("level is debug, info, warn or error".into()));
    }
    Ok(json!({ "ok": true }))
}

/// `{}` → `{ utc, household_tz }`. No capability needed.
pub fn now(ctx: &HostCtx, _input: Value) -> Result<Value, HostError> {
    let tz = ctx
        .rt
        .block_on(crate::household::get(&ctx.pool, &ctx.actor.household_id))
        .map(|h| h.timezone)
        .unwrap_or_else(|_| "UTC".into());
    Ok(json!({ "utc": ctx.now().format("%Y-%m-%dT%H:%M:%SZ").to_string(), "household_tz": tz }))
}
