//! `plugin.slots` / `plugin.render`: code plugin views in the app's slots (Plugin API v1 Â§8).
//! Adults only: there are no student-facing slots.

use hearth_core::CoreResult;
use hearth_core::plugins::{runtime::RunOptions, slots};
use serde::Deserialize;
use serde_json::Value;

use crate::Registry;
use crate::registry::{Ctx, MinRole, ok, parse};

#[derive(Deserialize)]
struct SlotReq {
    slot: String,
}

async fn list(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: SlotReq = parse(v)?;
    ok(slots::contributions(ctx.pool(), ctx.actor()?, &r.slot).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RenderReq {
    plugin_id: String,
    slot: String,
    view: String,
    #[serde(default)]
    params: Value,
}

async fn render(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: RenderReq = parse(v)?;
    let actor = ctx.actor()?.clone();
    let doc = slots::render(
        ctx.pool(),
        &ctx.blobs()?,
        &actor,
        &r.plugin_id,
        &r.slot,
        &r.view,
        r.params,
        &RunOptions::default(),
    )
    .await?;
    ok(doc)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActionReq {
    plugin_id: String,
    action: String,
    #[serde(default)]
    params: Value,
}

/// Run a declared action: a message, drafts for the inbox, or a file to save.
async fn run_action(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: ActionReq = parse(v)?;
    let actor = ctx.actor()?.clone();
    let out = hearth_core::plugins::actions::run(
        ctx.pool(),
        &ctx.blobs()?,
        &actor,
        &r.plugin_id,
        &r.action,
        r.params,
        &RunOptions::default(),
    )
    .await?;
    ok(out)
}

#[derive(Deserialize)]
struct KillReq {
    on: bool,
}

/// Settings → Plugins: the global kill switch.
async fn plugin_settings(ctx: Ctx, _v: Value) -> CoreResult<Value> {
    ctx.actor()?.require_guardian()?;
    ok(serde_json::json!({ "killSwitch": hearth_core::plugins::kill_switch_on(ctx.pool()).await? }))
}

async fn set_kill_switch(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: KillReq = parse(v)?;
    hearth_core::plugins::control::set_kill_switch(ctx.pool(), ctx.actor()?, r.on).await?;
    ok(serde_json::json!({ "killSwitch": r.on }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LogReq {
    plugin_id: Option<String>,
    limit: Option<i64>,
}

/// Every host-function call plugins made, newest first.
async fn call_log(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: LogReq = parse(v)?;
    let rows =
        hearth_core::plugins::audit_log::list(ctx.pool(), ctx.actor()?, r.plugin_id.as_deref(), r.limit.unwrap_or(200))
            .await?;
    ok(rows)
}

pub fn register(r: &mut Registry) {
    r.add("plugin.settings", MinRole::Guardian, plugin_settings);
    r.add("plugin.setKillSwitch", MinRole::Guardian, set_kill_switch);
    r.add("plugin.callLog", MinRole::Guardian, call_log);
    r.add("plugin.slots", MinRole::Adult, list);
    r.add("plugin.runAction", MinRole::Adult, run_action);
    r.add("plugin.render", MinRole::Adult, render);
}
