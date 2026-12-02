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

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct PdfReq {
    student_id: String,
    /// "High-school courses only"; absent = on when any line counts for high school.
    hs_only: Option<bool>,
}

/// A PDF as the web client saves it: `<name>-<suffix>.pdf`.
async fn pdf_file(ctx: &Ctx, student_id: &str, suffix: &str, bytes: Vec<u8>) -> CoreResult<Value> {
    file(ctx, student_id, &format!("{suffix}.pdf"), "application/pdf", bytes).await
}

/// A file as the web client saves it: `<name>-<suffix>`.
async fn file(ctx: &Ctx, student_id: &str, suffix: &str, mime: &str, bytes: Vec<u8>) -> CoreResult<Value> {
    let s = hearth_core::students::get(ctx.pool(), student_id).await?;
    ok(serde_json::json!({
        "fileName": format!("{}-{suffix}", s.display_name.to_lowercase().replace(' ', "-")),
        "mime": mime,
        "dataBase64": base64::engine::general_purpose::STANDARD.encode(bytes),
    }))
}

async fn pdf(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: PdfReq = parse(v)?;
    let day = today(&ctx, &actor.household_id).await?;
    let bytes = transcript::pdf_with(ctx.pool(), &actor, &r.student_id, day, r.hs_only).await?;
    pdf_file(&ctx, &r.student_id, "transcript", bytes).await
}

async fn descriptions_pdf(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: StudentReq = parse(v)?;
    let day = today(&ctx, &actor.household_id).await?;
    let bytes = transcript::descriptions_pdf(ctx.pool(), &actor, &r.student_id, day).await?;
    pdf_file(&ctx, &r.student_id, "course-descriptions", bytes).await
}

/// `transcript.export`: the high-school record zip, `<name>-high-school-record.zip` (COLLEGE_PREP
/// §3.7); `hsOnly` applies to its transcript PDF.
async fn export(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: PdfReq = parse(v)?;
    let day = today(&ctx, &actor.household_id).await?;
    let bytes = transcript::export_zip(ctx.pool(), &ctx.blobs()?, &actor, &r.student_id, day, r.hs_only).await?;
    file(&ctx, &r.student_id, "high-school-record.zip", "application/zip", bytes).await
}

pub fn register(r: &mut Registry) {
    r.add("transcript.list", MinRole::Adult, list);
    r.add("transcript.upsert", MinRole::Guardian, upsert);
    r.add("transcript.delete", MinRole::Guardian, delete);
    r.add("transcript.setMeta", MinRole::Guardian, set_meta);
    r.add("transcript.fill", MinRole::Guardian, fill);
    r.add("transcript.pdf", MinRole::Adult, pdf);
    r.add("transcript.descriptionsPdf", MinRole::Adult, descriptions_pdf);
    r.add("transcript.export", MinRole::Adult, export);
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

    fn pdf_bytes(v: &serde_json::Value) -> Vec<u8> {
        use base64::Engine;
        assert_eq!(v["mime"], "application/pdf");
        base64::engine::general_purpose::STANDARD.decode(v["dataBase64"].as_str().unwrap()).unwrap()
    }

    /// `transcript.pdf` takes `hsOnly`; `transcript.descriptionsPdf` names its file
    /// `<name>-course-descriptions.pdf` and describes the Kit's high-school line.
    #[tokio::test]
    async fn pdf_commands_take_hs_only_and_name_their_files() {
        let k = Kit::new().await;
        k.guardian(
            "transcript.upsert",
            json!({ "studentId": k.eli, "schoolYear": "2025–26", "title": "Unticked Spelling", "credits": 0.5 }),
        )
        .await
        .unwrap();
        let has = |v: &serde_json::Value, s: &str| String::from_utf8_lossy(&pdf_bytes(v)).contains(s);
        let default = k.guardian("transcript.pdf", json!({ "studentId": k.eli })).await.unwrap();
        assert!(!has(&default, "(Unticked Spelling)"), "on by default: the Kit has a high-school line");
        let off = k.guardian("transcript.pdf", json!({ "studentId": k.eli, "hsOnly": false })).await.unwrap();
        assert!(has(&off, "(Unticked Spelling)"));
        let d = k.guardian("transcript.descriptionsPdf", json!({ "studentId": k.eli })).await.unwrap();
        assert!(d["fileName"].as_str().unwrap().ends_with("-course-descriptions.pdf"), "{}", d["fileName"]);
        assert!(has(&d, "(Course descriptions)"));
        assert!(!has(&d, "(Unticked Spelling)"));
    }

    /// `transcript.export` returns `<name>-high-school-record.zip` holding the Kit line's file,
    /// read through the household's blob store.
    #[tokio::test]
    async fn export_names_its_zip_and_carries_the_lines_file() {
        use base64::Engine;
        use std::io::Read;
        let k = Kit::new().await;
        let v = k.as_actor(&k.coteacher, "transcript.export", json!({ "studentId": k.eli })).await.unwrap();
        assert_eq!(v["mime"], "application/zip");
        assert!(v["fileName"].as_str().unwrap().ends_with("-high-school-record.zip"), "{}", v["fileName"]);
        let bytes = base64::engine::general_purpose::STANDARD.decode(v["dataBase64"].as_str().unwrap()).unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut out = vec![];
        zip.by_name("files/2025–26 Algebra I/algebra-syllabus.pdf").unwrap().read_to_end(&mut out).unwrap();
        assert_eq!(out, include_bytes!("../../../../fixtures/uploads/tiny.pdf"));
    }
}
