//! today.* commands.

use hearth_core::CoreResult;
use serde_json::Value;

use crate::registry::{Ctx, MinRole, Registry, ok};

async fn summary(ctx: Ctx, _: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(hearth_core::today::summary(ctx.pool(), &actor, chrono::Utc::now()).await?)
}

async fn note_create(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let hh = hearth_core::household::get(ctx.pool(), &actor.household_id).await?;
    let n = crate::registry::parse::<hearth_core::notes::NewNote>(v)?;
    ok(hearth_core::notes::create(ctx.pool(), &actor, n, hearth_core::time::today(hh.tz())).await?)
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct StudentReq {
    student_id: String,
}

async fn note_list(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: StudentReq = crate::registry::parse(v)?;
    ok(hearth_core::notes::list(ctx.pool(), &actor, &r.student_id).await?)
}

pub fn register(r: &mut Registry) {
    r.add("today.summary", MinRole::Adult, summary);
    r.add("note.create", MinRole::Adult, note_create);
    r.add("note.list", MinRole::Adult, note_list);
}
