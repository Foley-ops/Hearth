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

async fn studies(ctx: Ctx, _: Value) -> CoreResult<Value> {
    ctx.actor()?;
    let (categories, studies) = library::research::studies(ctx.pool()).await?;
    let studies: Vec<Value> = studies
        .into_iter()
        .map(|s| {
            let cats: Vec<String> = serde_json::from_str(&s.categories_json).unwrap_or_default();
            let mut v = serde_json::to_value(&s).unwrap_or(Value::Null);
            v["categories"] = json!(cats);
            v
        })
        .collect();
    ok(json!({ "categories": categories, "studies": studies }))
}

pub fn register(r: &mut Registry) {
    r.add("library.studies", MinRole::Adult, studies);
    r.add("library.resources", MinRole::Adult, resources);
    r.add("library.addToCourse", MinRole::Guardian, add_to_course);
}
