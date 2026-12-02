//! `goals.*` (COLLEGE_PREP §5, §7.1): a child's own goals. `goals.mine` and `goals.setMine` are the
//! signed-in student's own row (adults get `Forbidden`); `goals.get` is the guardian's read-only
//! view. Deliberately not `student.*` (the student sweep treats every `student.*` write as
//! guardian-only), and registered with `r.add`, never `add_mcp`: no connected AI app reaches them.

use hearth_core::{CoreResult, goals};
use serde_json::{Value, json};

use crate::registry::{Ctx, MinRole, Registry, parse};

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct StudentReq {
    student_id: String,
}

async fn mine(ctx: Ctx, _v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    Ok(json!({ "goal": goals::mine(ctx.pool(), &actor).await? }))
}

async fn set_mine(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let input: goals::GoalInput = parse(v)?;
    Ok(json!({ "goal": goals::set_mine(ctx.pool(), &actor, input).await? }))
}

async fn get(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: StudentReq = parse(v)?;
    Ok(json!({ "goal": goals::get(ctx.pool(), &actor, &r.student_id).await? }))
}

pub fn register(r: &mut Registry) {
    r.add("goals.mine", MinRole::Member, mine);
    r.add("goals.setMine", MinRole::Member, set_mine);
    r.add("goals.get", MinRole::Guardian, get);
}
