//! term.* commands (guardian).

use hearth_core::CoreResult;
use hearth_core::terms::{self, NewTerm, TermPatch};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

async fn list(ctx: Ctx, _v: Value) -> CoreResult<Value> {
    ok(terms::list(ctx.pool(), &ctx.actor()?.household_id).await?)
}

async fn create(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(terms::create(ctx.pool(), &actor, parse::<NewTerm>(v)?).await?)
}

#[derive(Deserialize)]
struct UpdateReq {
    id: String,
    #[serde(flatten)]
    patch: TermPatch,
}

async fn update(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let req: UpdateReq = parse(v)?;
    ok(terms::update(ctx.pool(), &actor, &req.id, req.patch).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BreakReq {
    term_id: String,
    name: String,
    start_date: String,
    end_date: String,
}

async fn add_break(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: BreakReq = parse(v)?;
    ok(terms::add_break(ctx.pool(), &actor, &r.term_id, &r.name, &r.start_date, &r.end_date).await?)
}

#[derive(Deserialize)]
struct IdReq {
    id: String,
}

async fn remove_break(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: IdReq = parse(v)?;
    terms::remove_break(ctx.pool(), &actor, &r.id).await?;
    ok(json!({ "ok": true }))
}

pub fn register(r: &mut Registry) {
    r.add("term.list", MinRole::Guardian, list);
    r.add("term.create", MinRole::Guardian, create);
    r.add("term.update", MinRole::Guardian, update);
    r.add("term.addBreak", MinRole::Guardian, add_break);
    r.add("term.removeBreak", MinRole::Guardian, remove_break);
}
