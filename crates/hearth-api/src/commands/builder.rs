//! answerKey.* (and, from S125, template.list and assignment.generate*) commands.

use hearth_core::CoreResult;
use hearth_core::answers::keys::{self, KeyEntry};
use serde::Deserialize;
use serde_json::Value;

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListReq {
    textbook_id: String,
}

async fn key_list(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: ListReq = parse(v)?;
    ok(keys::list(ctx.pool(), &actor, &r.textbook_id).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetReq {
    textbook_id: String,
    entries: Vec<KeyEntry>,
}

async fn key_set(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: SetReq = parse(v)?;
    ok(keys::set(ctx.pool(), &actor, &r.textbook_id, &r.entries).await?)
}

async fn template_list(ctx: Ctx, _v: Value) -> CoreResult<Value> {
    let household = ctx.actor()?.household_id.clone();
    ok(hearth_core::templates::list(ctx.pool(), &household).await?)
}

async fn generate_preview(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let req: hearth_core::templates::generate::PreviewRequest = parse(v)?;
    ok(hearth_core::templates::generate::preview(ctx.pool(), &actor, &req).await?)
}

async fn generate_commit(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let req: hearth_core::templates::commit::CommitRequest = parse(v)?;
    let tz = hearth_core::household::get(ctx.pool(), &actor.household_id).await?.tz();
    ok(hearth_core::templates::commit::commit(ctx.pool(), &actor, &req, hearth_core::time::today(tz)).await?)
}

pub fn register(r: &mut Registry) {
    r.add("template.list", MinRole::Adult, template_list);
    r.add("assignment.generatePreview", MinRole::Guardian, generate_preview);
    r.add("assignment.generateCommit", MinRole::Guardian, generate_commit);
    r.add("answerKey.list", MinRole::Guardian, key_list);
    r.add("answerKey.set", MinRole::Guardian, key_set);
}
