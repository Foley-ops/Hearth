//! `college.*` (COLLEGE_PREP §4, §7.1): a child's college targets, their requirement rows and the
//! "counts toward" links. Guardians only; no command here is reachable from a connected AI app.
//! `college.courseLinks` comes in S381.

use hearth_core::CoreResult;
use hearth_core::college;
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

/// The listing plus `searchUrl`, config `college.search_url` (COLLEGE_PREP §4.1): the web helper builds its
/// search links from it; empty hides them. Hearth itself fetches nothing (ADR-189).
async fn list(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: StudentReq = parse(v)?;
    let mut out = ok(college::list(ctx.pool(), &actor, &r.student_id).await?)?;
    out["searchUrl"] = Value::String(ctx.app.config.college.search_url.clone());
    Ok(out)
}

async fn save(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let input: college::SaveInput = parse(v)?;
    // "Date checked" is never after today in the household's time zone.
    let hh = hearth_core::household::get(ctx.pool(), &actor.household_id).await?;
    let today = hearth_core::time::today(hh.tz());
    ok(college::save(ctx.pool(), &actor, input, today).await?)
}

async fn delete(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: IdReq = parse(v)?;
    college::delete(ctx.pool(), &actor, &r.id).await?;
    ok(serde_json::json!({ "ok": true }))
}

async fn gaps(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: StudentReq = parse(v)?;
    // "Checked over a year ago" is counted from today in the household's time zone.
    let hh = hearth_core::household::get(ctx.pool(), &actor.household_id).await?;
    let today = hearth_core::time::today(hh.tz());
    ok(college::gap_view(ctx.pool(), &actor, &r.student_id, today).await?)
}

async fn link(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(college::link(ctx.pool(), &actor, parse(v)?).await?)
}

async fn unlink(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let removed = college::unlink(ctx.pool(), &actor, parse(v)?).await?;
    ok(serde_json::json!({ "ok": true, "removed": removed }))
}

pub fn register(r: &mut Registry) {
    r.add("college.list", MinRole::Guardian, list);
    r.add("college.save", MinRole::Guardian, save);
    r.add("college.delete", MinRole::Guardian, delete);
    r.add("college.gaps", MinRole::Guardian, gaps);
    r.add("college.link", MinRole::Guardian, link);
    r.add("college.unlink", MinRole::Guardian, unlink);
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::testkit::Kit;

    /// Through the commands: the Kit's target lists with its three rows and two links; a save
    /// with a date checked after today (in the household's time zone) is refused; unlink then
    /// link round-trips; delete takes the target.
    #[tokio::test]
    async fn commands_round_trip() {
        let k = Kit::new().await;
        let listed = k.guardian("college.list", json!({ "studentId": k.eli })).await.unwrap();
        let targets = listed["targets"].as_array().unwrap();
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0]["id"], k.eli_target.as_str());
        let kinds: Vec<&str> =
            targets[0]["requirements"].as_array().unwrap().iter().map(|r| r["kind"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["area", "course", "test"]);
        assert_eq!(listed["links"].as_array().unwrap().len(), 2);
        assert_eq!(listed["searchUrl"], "https://duckduckgo.com/?q=", "the default search address");
        let future = (chrono::Utc::now().date_naive() + chrono::Duration::days(3)).format("%Y-%m-%d").to_string();
        let r = k
            .guardian(
                "college.save",
                json!({ "target": { "studentId": k.eli, "name": "Example College", "sourceUrl": "https://example.edu",
                    "checkedOn": future }, "requirements": [] }),
            )
            .await;
        assert!(matches!(r, Err(hearth_core::CoreError::Invalid { .. })), "{r:?}");
        let line = json!({ "requirementId": k.eli_req, "transcriptEntryId": k.eli_line });
        let out = k.guardian("college.unlink", line.clone()).await.unwrap();
        assert_eq!(out["removed"], 1);
        let linked = k.guardian("college.link", line).await.unwrap();
        assert_eq!(linked["transcriptEntryId"], k.eli_line.as_str());
        k.guardian("college.delete", json!({ "id": k.eli_target })).await.unwrap();
        let after = k.guardian("college.list", json!({ "studentId": k.eli })).await.unwrap();
        assert_eq!(after["targets"], json!([]));
        assert_eq!(after["links"], json!([]));
    }

    /// `college.list` carries config `college.search_url` as `searchUrl`, empty when the operator
    /// emptied it (the web then shows no search links).
    #[tokio::test]
    async fn list_carries_the_configured_search_url() {
        let k = Kit::with_config(|c| c.college.search_url = String::new()).await;
        let listed = k.guardian("college.list", json!({ "studentId": k.eli })).await.unwrap();
        assert_eq!(listed["searchUrl"], "");
        let k = Kit::with_config(|c| c.college.search_url = "https://search.example/?q=".into()).await;
        let listed = k.guardian("college.list", json!({ "studentId": k.eli })).await.unwrap();
        assert_eq!(listed["searchUrl"], "https://search.example/?q=");
    }
}
