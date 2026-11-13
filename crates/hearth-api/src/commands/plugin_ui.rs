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

pub fn register(r: &mut Registry) {
    r.add("plugin.slots", MinRole::Adult, list);
    r.add("plugin.render", MinRole::Adult, render);
}
