//! library.* commands.

use hearth_core::{CoreResult, library};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

/// With the link check off, stored results are stale (an upgraded install keeps what the last run
/// found), so every link reads "not checked yet" and can be opened.
async fn resources(ctx: Ctx, _: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let mut views = library::resource_views(ctx.pool(), &actor.household_id).await?;
    if !ctx.app.config.library.link_check {
        views.iter_mut().for_each(|v| v.resource.forget_link_check());
    }
    ok(views)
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
    let household = ctx.actor()?.household_id.clone();
    let (categories, studies) = library::research::studies(ctx.pool(), &household).await?;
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

/// Is the weekly link check on (`[library] link_check`, off by default)? The Library header says so.
async fn link_check(ctx: Ctx, _: Value) -> CoreResult<Value> {
    ctx.actor()?;
    ok(json!({ "on": ctx.app.config.library.link_check }))
}

pub fn register(r: &mut Registry) {
    r.add("library.studies", MinRole::Adult, studies);
    r.add("library.resources", MinRole::Adult, resources);
    r.add("library.linkCheck", MinRole::Adult, link_check);
    r.add("library.addToCourse", MinRole::Guardian, add_to_course);
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::testkit::Kit;

    const KHAN: &str = "core-resources:khan-academy";

    async fn khan(k: &Kit) -> (String, serde_json::Value) {
        let list = k.guardian("library.resources", json!({})).await.unwrap();
        let khan = list.as_array().unwrap().iter().find(|r| r["id"] == KHAN).unwrap();
        (khan["linkStatus"].as_str().unwrap().to_string(), khan["linkCheckedAt"].clone())
    }

    /// An install upgraded from a version that checked links on its own keeps the old results;
    /// with the check off they are not trusted, so the link reads unchecked (and the Library shows
    /// Open for it). With the check on, the stored result stands.
    #[tokio::test]
    async fn stored_link_results_are_ignored_while_the_check_is_off() {
        let stale = "UPDATE resource SET link_status='unreachable', link_checked_at='2025-11-01T00:00:00Z' WHERE id=?";
        let off = Kit::new().await;
        sqlx::query(stale).bind(KHAN).execute(&off.app.pool).await.unwrap();
        assert_eq!(khan(&off).await, ("unchecked".into(), serde_json::Value::Null));

        let on = Kit::with_config(|c| c.library.link_check = true).await;
        sqlx::query(stale).bind(KHAN).execute(&on.app.pool).await.unwrap();
        assert_eq!(khan(&on).await, ("unreachable".into(), json!("2025-11-01T00:00:00Z")));
    }
}
