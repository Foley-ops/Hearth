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

pub fn register(r: &mut Registry) {
    r.add("answerKey.list", MinRole::Guardian, key_list);
    r.add("answerKey.set", MinRole::Guardian, key_set);
}
