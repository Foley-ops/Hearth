//! `plugin.slots` / `plugin.render`: code plugin views in the app's slots (Plugin API v1 §8).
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

pub fn register(r: &mut Registry) {
    r.add("plugin.slots", MinRole::Adult, list);
    r.add("plugin.runAction", MinRole::Adult, run_action);
    r.add("plugin.render", MinRole::Adult, render);
}
