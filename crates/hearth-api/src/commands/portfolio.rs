//! portfolio.* commands.

use hearth_core::{CoreResult, portfolio};
use serde::Deserialize;
use serde_json::Value;

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListReq {
    student_id: String,
    term_id: Option<String>,
}

async fn list(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: ListReq = parse(v)?;
    ok(portfolio::list(ctx.pool(), &actor, &r.student_id, r.term_id.as_deref()).await?)
}

pub fn register(r: &mut Registry) {
    r.add("portfolio.list", MinRole::Member, list);
}
