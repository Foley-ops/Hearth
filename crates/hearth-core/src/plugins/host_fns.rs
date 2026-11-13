//! Host function bodies (Plugin API v1 §6). Each takes the plugin's JSON input and returns JSON,
//! or refuses. Capability checks happen here, before any work.

use serde_json::{Value, json};

use super::host::{HostCtx, HostError};

fn later(name: &str) -> Result<Value, HostError> {
    Err(HostError::Failed(format!("{name} is not available in this Hearth yet")))
}

/// `{ entity, filter, fields, limit }` → `{ rows }`, with `read:<entity>`.
pub fn query(ctx: &HostCtx, input: Value) -> Result<Value, HostError> {
    let entity = input["entity"].as_str().unwrap_or("");
    ctx.require(&format!("read:{entity}"))?;
    Ok(ctx.rt.block_on(super::query::run(&ctx.pool, &ctx.actor.household_id, &input))?)
}

/// What a plugin may propose (`draft:<entity>`, §6).
pub const DRAFTABLE: [&str; 5] = ["schedule", "assignments", "lessons", "portfolio", "messages"];

/// `{ entity, op: create|update, data }` → `{ draft_id }`, with `draft:<entity>`. The change lands in
/// the guardian's drafts inbox; nothing is written until a guardian accepts it.
pub fn draft(ctx: &HostCtx, input: Value) -> Result<Value, HostError> {
    let entity = input["entity"].as_str().unwrap_or("");
    ctx.require(&format!("draft:{entity}"))?;
    if !DRAFTABLE.contains(&entity) {
        return Err(HostError::Failed(format!("{entity} cannot be drafted")));
    }
    let op = input["op"].as_str().unwrap_or("");
    let data = &input["data"];
    if !data.is_object() {
        return Err(HostError::Failed("data is an object".into()));
    }
    let target_id = match op {
        "create" => None,
        "update" => {
            Some(data["id"].as_str().ok_or_else(|| HostError::Failed("an update names data.id".into()))?.to_string())
        }
        _ => return Err(HostError::Failed("op is create or update".into())),
    };
    let d = crate::drafts::NewDraft {
        source: crate::drafts::Source::Plugin,
        feature_key: ctx.plugin_id.clone(),
        plugin_id: Some(ctx.plugin_id.clone()),
        target_type: entity.to_string(),
        target_id,
        payload: json!({ "op": op, "data": data }),
    };
    let id = ctx.rt.block_on(crate::drafts::create(&ctx.pool, &ctx.actor.household_id, d))?;
    Ok(json!({ "draft_id": id }))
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
