//! category.* commands.

use hearth_core::CoreResult;
use hearth_core::categories::{self, CategoryPatch, NewCategory};
use serde::Deserialize;
use serde_json::Value;

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

async fn list(ctx: Ctx, _v: Value) -> CoreResult<Value> {
    ok(categories::list(ctx.pool(), &ctx.actor()?.household_id).await?)
}

async fn create(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(categories::create(ctx.pool(), &actor, parse::<NewCategory>(v)?).await?)
}

#[derive(Deserialize)]
struct UpdateReq {
    id: String,
    #[serde(flatten)]
    patch: CategoryPatch,
}

async fn update(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: UpdateReq = parse(v)?;
    ok(categories::update(ctx.pool(), &actor, &r.id, r.patch).await?)
}

pub fn register(r: &mut Registry) {
    r.add("category.list", MinRole::Member, list);
    r.add("category.create", MinRole::Guardian, create);
    r.add("category.update", MinRole::Guardian, update);
}
