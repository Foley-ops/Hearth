//! book.*, reading.*, textbook.*, structure.* commands.

use hearth_core::auth::Actor;
use hearth_core::books::checks::{self, CheckInput};
use hearth_core::books::reading::{self, SessionInput, StartInput};
use hearth_core::books::structure::{self, NodeInput, QuickEntry};
use hearth_core::books::textbooks::{self, TextbookInput, TextbookPatch};
use hearth_core::books::{self, BookInput, openlibrary, pack, projection};
use hearth_core::time::{parse_date, today};
use hearth_core::{CoreError, CoreResult, household};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

#[derive(Deserialize)]
struct IdReq {
    id: String,
}

async fn household_today(ctx: &Ctx) -> CoreResult<chrono::NaiveDate> {
    Ok(today(household::get(ctx.pool(), &ctx.actor()?.household_id).await?.tz()))
}

#[derive(Deserialize)]
struct IsbnReq {
    isbn: String,
}

async fn book_lookup(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: IsbnReq = parse(v)?;
    let found = openlibrary::lookup(ctx.app.openlibrary.as_ref(), &r.isbn).await?;
    ok(json!({ "found": found.is_some(), "book": found }))
}

async fn book_create(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(books::create(ctx.pool(), &actor, parse::<BookInput>(v)?).await?)
}

#[derive(Deserialize)]
struct BookUpdate {
    id: String,
    #[serde(flatten)]
    book: BookInput,
}

async fn book_update(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: BookUpdate = parse(v)?;
    ok(books::update(ctx.pool(), &actor, &r.id, r.book).await?)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct KindReq {
    kind: Option<String>,
}

async fn book_list(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: KindReq = parse(v)?;
    ok(books::list(ctx.pool(), &ctx.actor()?.household_id, r.kind.as_deref()).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StudentReq {
    student_id: String,
}

async fn reading_list(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: StudentReq = parse(v)?;
    ok(reading::list(ctx.pool(), &actor, &r.student_id).await?)
}

async fn reading_stats(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: StudentReq = parse(v)?;
    let now = household_today(&ctx).await?;
    let terms = hearth_core::terms::list(ctx.pool(), &actor.household_id).await?;
    let term = terms.iter().find(|t| {
        parse_date(&t.term.start_date).is_ok_and(|s| s <= now) && parse_date(&t.term.end_date).is_ok_and(|e| e >= now)
    });
    let (from, to) = match term {
        Some(t) => (parse_date(&t.term.start_date)?, parse_date(&t.term.end_date)?.min(now)),
        None => (now - chrono::Duration::days(120), now),
    };
    ok(reading::stats(ctx.pool(), &actor, &r.student_id, from, to).await?)
}

async fn reading_start(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(reading::start(ctx.pool(), &actor, parse::<StartInput>(v)?).await?)
}

async fn reading_log(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(reading::log_session(ctx.pool(), &actor, parse::<SessionInput>(v)?).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FinishReq {
    id: String,
    on: String,
    rating: Option<i64>,
    notes: Option<String>,
}

async fn reading_finish(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: FinishReq = parse(v)?;
    ok(reading::finish(ctx.pool(), &actor, &r.id, &r.on, r.rating, r.notes).await?)
}

async fn reading_abandon(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: FinishReq = parse(v)?;
    ok(reading::abandon(ctx.pool(), &actor, &r.id, &r.on).await?)
}

#[derive(Deserialize)]
struct HarderReq {
    id: String,
    harder: bool,
}

async fn reading_set_harder(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: HarderReq = parse(v)?;
    ok(reading::set_harder(ctx.pool(), &actor, &r.id, r.harder).await?)
}

async fn reading_add_check(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(checks::add(ctx.pool(), &actor, parse::<CheckInput>(v)?).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EntryReq {
    entry_id: String,
}

async fn reading_checks(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: EntryReq = parse(v)?;
    ok(checks::list(ctx.pool(), &actor, &r.entry_id).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubmitCheckReq {
    id: String,
    submission_id: Option<String>,
}

async fn reading_submit_check(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: SubmitCheckReq = parse(v)?;
    ok(checks::submit(ctx.pool(), &actor, &r.id, r.submission_id.as_deref()).await?)
}

async fn reading_mark_checked(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: IdReq = parse(v)?;
    ok(checks::mark_checked(ctx.pool(), &actor, &r.id).await?)
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct OptStudentReq {
    student_id: Option<String>,
}

fn pinned(actor: &Actor, requested: Option<String>) -> CoreResult<Option<String>> {
    if actor.is_student() {
        if let Some(r) = &requested {
            actor.require_student_scope(r)?;
        }
        return Ok(actor.student_id.clone());
    }
    Ok(requested)
}

async fn textbook_list(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: OptStudentReq = parse(v)?;
    let sid = pinned(&actor, r.student_id)?;
    ok(textbooks::list(ctx.pool(), &actor, sid.as_deref()).await?)
}

async fn textbook_add(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(textbooks::add(ctx.pool(), &actor, parse::<TextbookInput>(v)?).await?)
}

#[derive(Deserialize)]
struct TextbookUpdate {
    id: String,
    #[serde(flatten)]
    patch: TextbookPatch,
}

async fn textbook_update(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: TextbookUpdate = parse(v)?;
    ok(textbooks::update(ctx.pool(), &actor, &r.id, r.patch).await?)
}

#[derive(Deserialize)]
struct SetStatusReq {
    id: String,
    status: String,
    on: Option<String>,
}

async fn textbook_set_status(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: SetStatusReq = parse(v)?;
    let on = match r.on {
        Some(d) => d,
        None => hearth_core::time::format_date(household_today(&ctx).await?),
    };
    let (book, promoted) = textbooks::set_status(ctx.pool(), &actor, &r.id, &r.status, &on).await?;
    ok(json!({ "textbook": book, "promoted": promoted }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectionReq {
    textbook_id: String,
    pace: Option<i64>,
}

async fn textbook_projection(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: ProjectionReq = parse(v)?;
    let now = household_today(&ctx).await?;
    ok(projection::projection(ctx.pool(), &actor, &r.textbook_id, r.pace, now).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TextbookReq {
    textbook_id: String,
}

async fn structure_get(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: TextbookReq = parse(v)?;
    ok(structure::tree(ctx.pool(), &actor, &r.textbook_id).await?)
}

async fn structure_quick(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(structure::quick_entry(ctx.pool(), &actor, parse::<QuickEntry>(v)?).await?)
}

async fn structure_upsert(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(structure::upsert(ctx.pool(), &actor, parse::<NodeInput>(v)?).await?)
}

async fn structure_delete(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: IdReq = parse(v)?;
    structure::delete(ctx.pool(), &actor, &r.id).await?;
    ok(json!({ "ok": true }))
}

async fn structure_set_status(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: SetStatusReq = parse(v)?;
    ok(structure::set_status(ctx.pool(), &actor, &r.id, &r.status).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportReq {
    textbook_id: String,
    /// The JSON document, or…
    #[serde(default)]
    pack: Value,
    /// …an `.hpack` file, base64-encoded.
    data_base64: Option<String>,
    /// Import only while the textbook has no structure (a draft read from its contents page,
    /// S343): otherwise a conflict, and nothing is replaced.
    #[serde(default)]
    only_if_empty: bool,
}

async fn structure_import(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: ImportReq = parse(v)?;
    let doc = match &r.data_base64 {
        Some(b) => {
            use base64::Engine;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(b.as_bytes())
                .map_err(|_| CoreError::invalid("file", "The file could not be read"))?;
            pack::from_hpack(&bytes)?
        }
        None => r.pack,
    };
    if r.only_if_empty {
        textbooks::get(ctx.pool(), &actor, &r.textbook_id).await?;
        if !structure::nodes(ctx.pool(), &r.textbook_id).await?.is_empty() {
            return Err(CoreError::Conflict("This textbook already has a structure".into()));
        }
    }
    ok(pack::import(ctx.pool(), &actor, &r.textbook_id, &doc).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExportReq {
    textbook_id: String,
    review_status: Option<String>,
    /// "json" (default) returns the document; "hpack" returns a shareable content-pack file.
    format: Option<String>,
}

async fn structure_export(ctx: Ctx, v: Value) -> CoreResult<Value> {
    use base64::Engine;
    let actor = ctx.actor()?.clone();
    let r: ExportReq = parse(v)?;
    if actor.is_student() {
        return Err(CoreError::forbidden("guardian only"));
    }
    let doc = pack::export(ctx.pool(), &actor, &r.textbook_id, r.review_status.as_deref()).await?;
    if r.format.as_deref() != Some("hpack") {
        return ok(doc);
    }
    let title = doc["book"]["title"].as_str().unwrap_or("textbook").to_string();
    let bytes = pack::to_hpack(&doc, &title)?;
    let slug: String = title.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    ok(serde_json::json!({
        "fileName": format!("{}.structure.hpack", slug.trim_matches('-')),
        "mime": "application/zip",
        "dataBase64": base64::engine::general_purpose::STANDARD.encode(bytes),
    }))
}

pub fn register(r: &mut Registry) {
    r.add("book.lookupIsbn", MinRole::Adult, book_lookup);
    r.add("book.create", MinRole::Member, book_create);
    r.add("book.update", MinRole::Guardian, book_update);
    r.add("book.list", MinRole::Member, book_list);
    r.add("reading.list", MinRole::Member, reading_list);
    r.add("reading.stats", MinRole::Member, reading_stats);
    r.add("reading.start", MinRole::Member, reading_start);
    r.add("reading.logSession", MinRole::Member, reading_log);
    r.add("reading.finish", MinRole::Member, reading_finish);
    r.add("reading.abandon", MinRole::Adult, reading_abandon);
    r.add("reading.setHarder", MinRole::Adult, reading_set_harder);
    r.add("reading.addCheck", MinRole::Adult, reading_add_check);
    r.add("reading.checks", MinRole::Member, reading_checks);
    r.add("reading.submitCheck", MinRole::Member, reading_submit_check);
    r.add("reading.markChecked", MinRole::Adult, reading_mark_checked);
    r.add("textbook.list", MinRole::Member, textbook_list);
    r.add("textbook.add", MinRole::Guardian, textbook_add);
    r.add("textbook.update", MinRole::Guardian, textbook_update);
    r.add("textbook.setStatus", MinRole::Guardian, textbook_set_status);
    r.add("textbook.projection", MinRole::Member, textbook_projection);
    r.add("structure.get", MinRole::Member, structure_get);
    r.add("structure.quickEntry", MinRole::Guardian, structure_quick);
    r.add("structure.upsertNode", MinRole::Guardian, structure_upsert);
    r.add("structure.deleteNode", MinRole::Guardian, structure_delete);
    r.add("structure.setStatus", MinRole::Adult, structure_set_status);
    r.add("structure.importPack", MinRole::Guardian, structure_import);
    r.add("structure.exportPack", MinRole::Guardian, structure_export);
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::testkit::Kit;

    use super::*;

    /// S343: with `onlyIfEmpty`, a textbook that has a structure is a conflict and keeps it;
    /// without it, an import replaces the structure as before.
    #[tokio::test]
    async fn import_only_if_empty() {
        let k = Kit::new().await;
        let tb = k.eli_textbook.clone();
        let before = structure::nodes(&k.app.pool, &tb).await.unwrap();
        assert!(!before.is_empty(), "the kit's textbook has a quick-entry structure");
        let doc = json!({ "format": pack::FORMAT, "nodes": [{ "kind": "chapter", "number": "1", "title": "One" }] });
        let e = k
            .guardian("structure.importPack", json!({ "textbookId": tb, "pack": doc, "onlyIfEmpty": true }))
            .await
            .unwrap_err();
        assert!(matches!(&e, CoreError::Conflict(m) if m.contains("already has a structure")), "{e:?}");
        assert_eq!(structure::nodes(&k.app.pool, &tb).await.unwrap(), before);

        let t = k.guardian("structure.importPack", json!({ "textbookId": tb, "pack": doc })).await.unwrap();
        assert_eq!(t.as_array().map(Vec::len), Some(1));
        assert_eq!(structure::nodes(&k.app.pool, &tb).await.unwrap().len(), 1, "replaced as before");

        // Another household's textbook is NotFound, not a conflict, whatever the flag.
        let e = k
            .guardian("structure.importPack", json!({ "textbookId": "nope", "pack": doc, "onlyIfEmpty": true }))
            .await
            .unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
    }
}
