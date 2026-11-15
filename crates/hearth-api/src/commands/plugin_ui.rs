//! `plugin.slots` / `plugin.render`: code plugin views in the app's slots (Plugin API v1 Â§8).
//! Adults only: there are no student-facing slots.

use hearth_core::CoreResult;
use hearth_core::plugins::slots;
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
        &ctx.app.plugin_run_options(),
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
        &ctx.app.plugin_run_options(),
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

#[derive(Deserialize)]
struct ConfigReq {
    id: String,
}

/// Settings → Plugins: a plugin's settings form (its `config_schema`) and the values it gets now.
async fn config(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: ConfigReq = parse(v)?;
    ok(hearth_core::plugins::config::get(ctx.pool(), ctx.actor()?, &r.id).await?)
}

#[derive(Deserialize)]
struct SetConfigReq {
    id: String,
    #[serde(default)]
    values: serde_json::Map<String, Value>,
}

/// Save a plugin's settings: checked against its `config_schema`, then `hearth_init` runs with them.
async fn set_config(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: SetConfigReq = parse(v)?;
    let actor = ctx.actor()?.clone();
    let guard = ctx.app.plugin_run_options().public_only;
    let view =
        hearth_core::plugins::config::set(ctx.pool(), &ctx.blobs()?, &actor, &r.id, &r.values, guard.as_ref()).await?;
    ok(view)
}

#[derive(Deserialize)]
struct AiAppsReq {
    id: String,
    on: bool,
}

/// Settings → Plugins: a plugin's "Allow in AI apps" switch (Plugin API §9, ADR-172). On, its
/// actions are draft-only MCP tools for the household's connected apps; off removes them at once.
async fn set_ai_apps(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: AiAppsReq = parse(v)?;
    let actor = ctx.actor()?.clone();
    hearth_core::plugins::mcp::set_allowed(ctx.pool(), &actor, &r.id, r.on).await?;
    ok(hearth_core::plugins::view(ctx.pool(), &actor, &r.id).await?)
}

pub fn register(r: &mut Registry) {
    r.add("plugin.config", MinRole::Guardian, config);
    r.add("plugin.setConfig", MinRole::Guardian, set_config);
    r.add("plugin.settings", MinRole::Guardian, plugin_settings);
    r.add("plugin.setKillSwitch", MinRole::Guardian, set_kill_switch);
    r.add("plugin.setAiApps", MinRole::Guardian, set_ai_apps);
    r.add("plugin.callLog", MinRole::Guardian, call_log);
    r.add("plugin.slots", MinRole::Adult, list);
    r.add("plugin.runAction", MinRole::Adult, run_action);
    r.add("plugin.render", MinRole::Adult, render);
}
