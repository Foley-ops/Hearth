//! transcript.* commands.

use base64::Engine;
use hearth_core::CoreResult;
use hearth_core::grading::transcript;
use serde_json::Value;

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct StudentReq {
    student_id: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct FillReq {
    student_id: String,
    school_year: Option<String>,
}

#[derive(serde::Deserialize)]
struct IdReq {
    id: String,
}

async fn today(ctx: &Ctx, household_id: &str) -> CoreResult<chrono::NaiveDate> {
    let hh = hearth_core::household::get(ctx.pool(), household_id).await?;
    Ok(hearth_core::time::today(hh.tz()))
}

async fn list(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: StudentReq = parse(v)?;
    let day = today(&ctx, &actor.household_id).await?;
    ok(transcript::listing(ctx.pool(), &actor, &r.student_id, day).await?)
}

async fn set_meta(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(transcript::set_meta(ctx.pool(), &actor, parse(v)?).await?)
}

async fn upsert(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(transcript::upsert(ctx.pool(), &actor, parse(v)?).await?)
}

async fn delete(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: IdReq = parse(v)?;
    transcript::delete(ctx.pool(), &actor, &r.id).await?;
    ok(serde_json::json!({ "ok": true }))
}

async fn fill(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: FillReq = parse(v)?;
    let year = match r.school_year {
        Some(y) => y,
        None => transcript::school_year_of(today(&ctx, &actor.household_id).await?),
    };
    ok(transcript::fill_from_gradebook(ctx.pool(), &actor, &r.student_id, &year).await?)
}

async fn pdf(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: StudentReq = parse(v)?;
    let day = today(&ctx, &actor.household_id).await?;
    let bytes = transcript::pdf(ctx.pool(), &actor, &r.student_id, day).await?;
    let s = hearth_core::students::get(ctx.pool(), &r.student_id).await?;
    ok(serde_json::json!({
        "fileName": format!("{}-transcript.pdf", s.display_name.to_lowercase().replace(' ', "-")),
        "mime": "application/pdf",
        "dataBase64": base64::engine::general_purpose::STANDARD.encode(bytes),
    }))
}

pub fn register(r: &mut Registry) {
    r.add("transcript.list", MinRole::Adult, list);
    r.add("transcript.upsert", MinRole::Guardian, upsert);
    r.add("transcript.delete", MinRole::Guardian, delete);
    r.add("transcript.setMeta", MinRole::Guardian, set_meta);
    r.add("transcript.fill", MinRole::Guardian, fill);
    r.add("transcript.pdf", MinRole::Adult, pdf);
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::testkit::Kit;

    /// `transcript.setMeta` stores the text as typed and `transcript.list` returns it with the
    /// credits by area; before any meta is set, `meta` is null.
    #[tokio::test]
    async fn set_meta_round_trips_through_list() {
        let k = Kit::new().await;
        let before = k.guardian("transcript.list", json!({ "studentId": k.eli })).await.unwrap();
        assert_eq!(before["meta"], serde_json::Value::Null);
        assert!(before["creditsByArea"]["areas"].is_array());
        let typed = json!({
            "studentId": k.eli, "gpa": "3.71", "gpaScale": "unweighted, 4.0 scale",
            "gradingScale": "A 90–100 · B 80–89",
        });
        k.guardian("transcript.setMeta", typed.clone()).await.unwrap();
        let after = k.guardian("transcript.list", json!({ "studentId": k.eli })).await.unwrap();
        for key in ["gpa", "gpaScale", "gradingScale"] {
            assert_eq!(after["meta"][key], typed[key], "{key}");
        }
    }
}
