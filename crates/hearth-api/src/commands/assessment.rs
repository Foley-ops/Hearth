//! result.* (external assessment results) and assessment.* commands.

use hearth_core::CoreResult;
use hearth_core::assessment::external;
use serde_json::Value;

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct StudentReq {
    student_id: String,
}

#[derive(serde::Deserialize)]
struct IdReq {
    id: String,
}

async fn result_create(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(external::create(ctx.pool(), &actor, parse(v)?).await?)
}

async fn result_list(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: StudentReq = parse(v)?;
    ok(external::list(ctx.pool(), &actor, &r.student_id).await?)
}

async fn result_delete(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: IdReq = parse(v)?;
    external::delete(ctx.pool(), &actor, &r.id).await?;
    ok(serde_json::json!({ "ok": true }))
}

pub fn register(r: &mut Registry) {
    r.add("result.create", MinRole::Adult, result_create);
    r.add("result.list", MinRole::Adult, result_list);
    r.add("result.delete", MinRole::Guardian, result_delete);
}
