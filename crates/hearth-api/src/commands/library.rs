//! library.* commands.

use hearth_core::{CoreResult, library};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

async fn resources(ctx: Ctx, _: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(library::resource_views(ctx.pool(), &actor.household_id).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddReq {
    resource_id: String,
    course_id: String,
}

async fn add_to_course(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: AddReq = parse(v)?;
    library::add_to_course(ctx.pool(), &actor, &r.resource_id, &r.course_id).await?;
    ok(json!({ "ok": true }))
}

pub fn register(r: &mut Registry) {
    r.add("library.resources", MinRole::Adult, resources);
    r.add("library.addToCourse", MinRole::Guardian, add_to_course);
}
