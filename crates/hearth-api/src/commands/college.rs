//! `college.*` (COLLEGE_PREP §4, §7.1): a child's college targets, their requirement rows and the
//! "counts toward" links. Guardians only; no command here is reachable from a connected AI app.
//! `college.courseLinks` lists the links to courses for the chips on course lists.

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

/// "Counts toward" chips (COLLEGE_PREP §4.5): `[{courseId, studentId, requirementId, target, row}]`.
async fn course_links(ctx: Ctx, _v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(college::course_links(ctx.pool(), &actor).await?)
}

pub fn register(r: &mut Registry) {
    r.add("college.list", MinRole::Guardian, list);
    r.add("college.save", MinRole::Guardian, save);
    r.add("college.delete", MinRole::Guardian, delete);
    r.add("college.gaps", MinRole::Guardian, gaps);
    r.add("college.link", MinRole::Guardian, link);
    r.add("college.unlink", MinRole::Guardian, unlink);
    r.add("college.courseLinks", MinRole::Guardian, course_links);
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::registry::MinRole;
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
        // The Kit links Math 5 to the "Algebra I" course row: one chip for Eli.
        let chips = k.guardian("college.courseLinks", json!({})).await.unwrap();
        let chips = chips.as_array().unwrap();
        assert_eq!(chips.len(), 1, "{chips:?}");
        assert_eq!(chips[0]["studentId"], k.eli.as_str());
        assert_eq!(chips[0]["target"], "Sample State University");
        assert_eq!(chips[0]["row"], "Algebra I");
        k.guardian("college.delete", json!({ "id": k.eli_target })).await.unwrap();
        assert_eq!(k.guardian("college.courseLinks", json!({})).await.unwrap(), json!([]));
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

    /// COLLEGE_PREP §7.1: every `college.*` command is registered guardians only, so the registry
    /// refuses co-teachers and students before the core's own guard is reached.
    #[test]
    fn every_college_command_is_registered_guardian_only() {
        let r = crate::registry();
        let mut names: Vec<&str> = r.names().into_iter().filter(|n| n.starts_with("college.")).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "college.courseLinks",
                "college.delete",
                "college.gaps",
                "college.link",
                "college.list",
                "college.save",
                "college.unlink"
            ]
        );
        for name in names {
            assert_eq!(r.get(name).unwrap().min_role, MinRole::Guardian, "{name}");
        }
    }
}
