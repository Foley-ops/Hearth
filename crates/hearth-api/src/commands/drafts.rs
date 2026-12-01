//! `draft.*`: the drafts inbox (AI_INTEGRATION §8, Plugin API v1 §6). Guardians only. Accepting a
//! draft applies it through the normal command for its target (same checks, same audit), so a draft
//! can never do what the guardian could not do by hand. Discarding applies nothing.

use hearth_core::drafts;
use hearth_core::scheduler::blocks;
use hearth_core::{CoreError, CoreResult};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Registry;
use crate::registry::{Ctx, MinRole, ok, parse};

/// The normal command that applies a draft of `target_type` with `op`. `None`: nothing to apply
/// (a message or document draft is accepted for the guardian to use themselves).
pub fn command_for(target_type: &str, op: &str) -> CoreResult<Option<&'static str>> {
    let c = match (target_type, op) {
        ("schedule", "create") => Some("schedule.createBlock"),
        ("schedule", "update") => Some("schedule.updateBlock"),
        // A planned block the guardian said was done (voice logging, S348).
        ("schedule", "status") => Some("schedule.setStatus"),
        // Something done that wasn't planned: a one-off block logged as done (ADR-148).
        ("schedule", "log") => Some("schedule.logDone"),
        ("assignments", "create") => Some("assignment.create"),
        ("assignments", "update") => Some("assignment.update"),
        ("lessons", "create") => Some("lesson.create"),
        ("lessons", "update") => Some("lesson.update"),
        ("portfolio", "create") => Some("portfolio.star"),
        // A caption for a starred sample that has none: starring it again fills an empty caption
        // and never replaces one (S339, ADR-138).
        ("portfolio", "caption") => Some("portfolio.star"),
        // Comprehension questions or a narration prompt on a reading entry (S329, ADR-127).
        ("reading_checks", "create") => Some("reading.addCheck"),
        // A reusable rubric, saved and attached to the assignment (S330, ADR-128).
        ("rubrics", "create") => Some("rubric.save"),
        // From connected AI apps (ADR-106).
        ("schedule", "move") => Some("schedule.moveOccurrence"),
        ("assignments", "generate") => Some("assignment.generateCommit"),
        // Feedback becomes the guardian's comment on the submission, never a grade.
        ("feedback", "create") => Some("comment.add"),
        // Answers read from photos, recorded on the turned-in work and checked in code; never a
        // grade (S335, ADR-134).
        ("answers", "record") => Some("submission.recordAnswers"),
        // A textbook's structure read from photos of its contents page, imported only while the
        // textbook still has none (`onlyIfEmpty`, S343, ADR-142).
        ("structure", "import") => Some("structure.importPack"),
        // A suggested day rhythm, saved as a new rhythm; applying it to days stays the guardian's
        // own `rhythm.apply` (rhythm helper, ADR-144).
        ("rhythms", "create") => Some("rhythm.create"),
        ("messages", _) => None,
        // A plan or report comments: accepted for the guardian to use; nothing is written.
        ("documents", _) => None,
        _ => return Err(CoreError::invalid("draft", format!("A {target_type} {op} draft cannot be applied"))),
    };
    Ok(c)
}

/// The ops a `batch` draft of `target_type` may hold (S321, ADR-119; moves S322). Each change is
/// applied by its own normal command (`command_for(target_type, op)`) and undone by [`undo_for`]'s,
/// so every op listed here must have an undo.
pub fn batch_ops(target_type: &str) -> &'static [&'static str] {
    match target_type {
        "schedule" => &["create", "move"],
        _ => &[],
    }
}

/// Whether `draft.accept` can apply a draft of `target_type` with `op` (whatever it maps to).
/// Proposers check this before storing, so the inbox never holds a draft accept would refuse.
pub fn applyable(target_type: &str, op: &str) -> CoreResult<()> {
    if op == "batch" {
        return if batch_ops(target_type).is_empty() {
            Err(CoreError::invalid("draft", format!("A {target_type} batch draft cannot be applied")))
        } else {
            Ok(())
        };
    }
    command_for(target_type, op).map(|_| ())
}

/// The most changes one batch draft may hold.
pub const MAX_BATCH: usize = 60;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Batch {
    changes: Vec<BatchChange>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchChange {
    op: String,
    data: Value,
}

/// What undoing one change will need from before it is applied, read just before applying it.
/// A move remembers where the block was. A plan moves one-off blocks only: moving one occurrence of
/// a repeating block back would leave an exception behind, and a moved occurrence far from its
/// series can drop out of the calendar (planning C4).
async fn before_change(ctx: &Ctx, target_type: &str, op: &str, data: &Value) -> CoreResult<Value> {
    match (target_type, op) {
        ("schedule", "move") => {
            let id = data["blockId"].as_str().unwrap_or_default();
            let b = blocks::get(ctx.pool(), &ctx.actor()?.household_id, id).await?;
            if b.row.rrule.is_some() {
                return Err(CoreError::invalid("blockId", "A plan moves one-off blocks only"));
            }
            Ok(json!({ "startAt": b.row.start_at, "durationMin": b.row.duration_min }))
        }
        _ => Ok(Value::Null),
    }
}

/// The normal command that undoes one applied change of a batch, and its request. `before` is what
/// [`before_change`] read; `result` is what the change's command returned.
fn undo_for(target_type: &str, op: &str, before: &Value, result: &Value) -> Option<(&'static str, Value)> {
    match (target_type, op) {
        // `Block` serializes its row flattened, so the new block's id is at the top level.
        // `undo`: the block never happened, so it goes outright, not as a tombstone (ADR-170).
        ("schedule", "create") => Some(("schedule.deleteBlock", json!({ "id": result["id"], "undo": true }))),
        // A one-off block goes back to its old start and length.
        ("schedule", "move") if before["startAt"].is_string() => Some((
            "schedule.moveOccurrence",
            json!({ "blockId": result["id"], "occurrenceStart": result["startAt"], "newStart": before["startAt"],
                    "newDuration": before["durationMin"], "scope": "this" }),
        )),
        _ => None,
    }
}

/// Why a batch did not apply. `partial` holds the results of changes that stayed applied because
/// undoing them failed (`None`: nothing was changed).
struct BatchFailure {
    err: CoreError,
    partial: Option<Vec<Value>>,
}

impl From<CoreError> for BatchFailure {
    fn from(err: CoreError) -> Self {
        BatchFailure { err, partial: None }
    }
}

/// Test hook: households whose batch undo fails, to exercise the "partly applied" path.
#[cfg(test)]
static BREAK_UNDO: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

async fn undo_one(ctx: &Ctx, cmd: &'static str, data: Value) -> CoreResult<Value> {
    #[cfg(test)]
    if BREAK_UNDO.lock().unwrap().contains(&ctx.actor()?.household_id) {
        return Err(CoreError::Internal("undo refused by the test hook".into()));
    }
    crate::registry().call(ctx.clone(), cmd, data).await
}

/// Apply a batch draft's changes in order, each through its normal command (same checks, same
/// audit). If one fails, the ones already applied are undone, newest first, through normal
/// commands too, so the guardian gets the whole plan or none of it. Nothing is written before
/// every change's op is known to be allowed. The result holds each change's result (`results`)
/// and the steps that undo them all, newest first (`undo`: `{command, data}`), for the web's Undo.
async fn apply_batch(ctx: &Ctx, target_type: &str, data: Value) -> Result<Value, BatchFailure> {
    let b: Batch = serde_json::from_value(data)
        .map_err(|e| CoreError::invalid("changes", format!("Not a list of changes: {e}")))?;
    if b.changes.is_empty() || b.changes.len() > MAX_BATCH {
        return Err(CoreError::invalid("changes", format!("A plan holds 1 to {MAX_BATCH} changes")).into());
    }
    let ops = batch_ops(target_type);
    for (i, c) in b.changes.iter().enumerate() {
        if !ops.contains(&c.op.as_str()) {
            return Err(CoreError::invalid(format!("changes[{i}].op"), "This change can't be part of a plan").into());
        }
        if c.data.get("scope").is_some_and(|s| s != "this") {
            return Err(
                CoreError::invalid(format!("changes[{i}].scope"), "A plan moves single occurrences only").into()
            );
        }
    }
    let mut results: Vec<Value> = vec![];
    let mut undo: Vec<(&'static str, Value)> = vec![];
    for (i, c) in b.changes.into_iter().enumerate() {
        let step = async {
            let cmd = command_for(target_type, &c.op)?
                .ok_or_else(|| CoreError::Internal(format!("{target_type} {} applies nothing", c.op)))?;
            let prev = before_change(ctx, target_type, &c.op, &c.data).await?;
            let r = crate::registry().call(ctx.clone(), cmd, c.data).await?;
            let u = undo_for(target_type, &c.op, &prev, &r)
                .ok_or_else(|| CoreError::Internal(format!("{target_type} {} has no undo", c.op)))?;
            Ok::<_, CoreError>((r, u))
        }
        .await;
        match step {
            Ok((r, u)) => {
                results.push(r);
                undo.push(u);
            }
            Err(e) => {
                let e = crate::commands::proposals::at("changes", i, e);
                while let Some((cmd, data)) = undo.pop() {
                    if let Err(u) = undo_one(ctx, cmd, data).await {
                        tracing::error!(error = %u, "a batch draft was partly applied and could not be undone");
                        results.truncate(undo.len() + 1);
                        return Err(BatchFailure {
                            err: CoreError::Internal(format!(
                                "Part of the plan was applied and couldn't be undone ({e}; undo: {u}). Check the calendar."
                            )),
                            partial: Some(results),
                        });
                    }
                }
                return Err(e.into());
            }
        }
    }
    // The undo steps, newest first, so the web's Undo can take the whole plan back (ADR-158).
    let undo: Vec<Value> =
        undo.into_iter().rev().map(|(command, data)| json!({ "command": command, "data": data })).collect();
    Ok(json!({ "results": results, "undo": undo }))
}

#[derive(Deserialize)]
struct ListReq {
    status: Option<String>,
}

async fn list(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: ListReq = parse(v)?;
    ok(drafts::list(ctx.pool(), ctx.actor()?, r.status.as_deref()).await?)
}

#[derive(Deserialize)]
struct IdReq {
    id: String,
}

async fn get(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: IdReq = parse(v)?;
    ok(drafts::get(ctx.pool(), ctx.actor()?, &r.id).await?)
}

#[derive(Deserialize)]
struct AcceptReq {
    id: String,
    /// The guardian's edited data, replacing the draft's (status `edited`).
    data: Option<Value>,
}

async fn accept(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: AcceptReq = parse(v)?;
    let actor = ctx.actor()?.clone();
    let pool = ctx.pool().clone();
    let d = drafts::claim(&pool, &actor, &r.id, r.data.is_some()).await?;
    // An edit too large to keep is refused before anything is applied (`keep_edit` below would
    // otherwise fail after the record changed).
    if let Some(edited) = &r.data {
        let mut kept = d.payload.clone();
        if let Some(m) = kept.as_object_mut() {
            m.insert("data".into(), edited.clone());
        }
        if kept.to_string().len() > drafts::MAX_PAYLOAD {
            drafts::release(&pool, &actor, &d.id).await?;
            return Err(CoreError::invalid("data", "The draft is too large"));
        }
    }
    let op = d.payload["op"].as_str().unwrap_or("create").to_string();
    let data = r.data.clone().unwrap_or_else(|| d.payload["data"].clone());
    let applied: Result<Value, BatchFailure> = async {
        let target = d.target_type.as_deref().unwrap_or("");
        if op == "batch" {
            return apply_batch(&ctx, target, data).await;
        }
        match command_for(target, &op)? {
            Some(cmd) => Ok(crate::registry().call(ctx.clone(), cmd, data).await?),
            None => Ok(Value::Null),
        }
    }
    .await;
    match applied {
        Ok(result) => {
            // The guardian's edit is what stays (an edited document keeps their text). Only after
            // a successful apply: a failed one leaves the AI's version in the inbox.
            if let Some(edited) = &r.data {
                drafts::keep_edit(&pool, &actor, &d.id, edited).await?;
            }
            hearth_core::audit::record(
                &pool,
                Some(&actor),
                "draft.accept",
                &d.id,
                json!({ "edited": r.data.is_some() }),
            )
            .await?;
            ok(json!({ "draft": drafts::get(&pool, &actor, &d.id).await?, "result": result }))
        }
        Err(BatchFailure { err, partial: None }) => {
            // Applying failed (bad data, or the target changed): the draft goes back to the inbox.
            drafts::release(&pool, &actor, &d.id).await?;
            Err(err)
        }
        Err(BatchFailure { err, partial: Some(applied) }) => {
            // Part of a batch stayed applied: the draft keeps its claim (it can't be applied twice)
            // and the audit log says what is in the calendar.
            hearth_core::audit::record(
                &pool,
                Some(&actor),
                "draft.accept.partial",
                &d.id,
                json!({ "applied": applied }),
            )
            .await?;
            Err(err)
        }
    }
}

/// An accepted document draft as a PDF to print (S333, ADR-131): a worksheet, an answer sheet,
/// vocabulary cards or a text. A pending draft or any other kind is refused. `unprintable` lists the
/// characters the PDF fonts can't show (printed as "?").
async fn pdf(ctx: Ctx, v: Value) -> CoreResult<Value> {
    use base64::Engine;
    let r: IdReq = parse(v)?;
    let d = drafts::get(ctx.pool(), ctx.actor()?, &r.id).await?;
    let p = drafts::print::pdf(&d)?;
    ok(json!({
        "fileName": p.file_name,
        "mime": "application/pdf",
        "dataBase64": base64::engine::general_purpose::STANDARD.encode(p.bytes),
        "unprintable": p.unprintable.iter().map(char::to_string).collect::<Vec<_>>(),
    }))
}

async fn discard(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: IdReq = parse(v)?;
    ok(drafts::discard(ctx.pool(), ctx.actor()?, &r.id).await?)
}

pub fn register(r: &mut Registry) {
    r.add("draft.list", MinRole::Guardian, list);
    r.add("draft.get", MinRole::Guardian, get);
    r.add("draft.accept", MinRole::Guardian, accept);
    r.add("draft.discard", MinRole::Guardian, discard);
    r.add("draft.pdf", MinRole::Guardian, pdf);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::Kit;
    use hearth_core::drafts::{NewDraft, Source};

    async fn plugin_draft(k: &Kit, target: &str, payload: Value) -> String {
        let d = NewDraft {
            source: Source::Plugin,
            feature_key: "org.example.p".into(),
            plugin_id: Some("org.example.p".into()),
            target_type: target.into(),
            target_id: None,
            payload,
            provenance: None,
            mcp_app_id: None,
        };
        drafts::create(&k.app.pool, &k.guardian.household_id, d).await.unwrap()
    }

    async fn blocks(k: &Kit) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM schedule_block").fetch_one(&k.app.pool).await.unwrap()
    }

    /// The S245 check: accepting a schedule draft creates the block through `schedule.createBlock`.
    #[tokio::test]
    async fn accepting_a_schedule_draft_creates_the_block() {
        let k = Kit::new().await;
        let cat: String = sqlx::query_scalar("SELECT id FROM block_category WHERE household_id=? LIMIT 1")
            .bind(&k.guardian.household_id)
            .fetch_one(&k.app.pool)
            .await
            .unwrap();
        let data = json!({ "title": "Nature walk", "categoryId": cat, "startAt": "2026-11-13T15:00:00Z", "durationMin": 30,
                           "studentIds": [k.eli] });
        let id = plugin_draft(&k, "schedule", json!({ "op": "create", "data": data })).await;
        let before = blocks(&k).await;
        let inbox = k.guardian("draft.list", json!({ "status": "pending" })).await.unwrap();
        assert_eq!(inbox.as_array().unwrap().len(), 1);
        assert_eq!(inbox[0]["source"], "plugin");
        assert_eq!(inbox[0]["payload"]["data"]["title"], "Nature walk");
        assert_eq!(blocks(&k).await, before, "a pending draft changes nothing");

        let out = k.guardian("draft.accept", json!({ "id": id })).await.unwrap();
        assert_eq!(out["draft"]["status"], "accepted");
        assert_eq!(blocks(&k).await, before + 1);
        let title: String = sqlx::query_scalar("SELECT title FROM schedule_block WHERE id=?")
            .bind(out["result"]["id"].as_str().unwrap())
            .fetch_one(&k.app.pool)
            .await
            .unwrap();
        assert_eq!(title, "Nature walk");
        // Never applied twice.
        assert!(matches!(k.guardian("draft.accept", json!({ "id": id })).await, Err(CoreError::Conflict(_))));
        assert_eq!(blocks(&k).await, before + 1);
    }

    #[test]
    fn command_for_maps_mcp_drafts() {
        assert_eq!(command_for("schedule", "move").unwrap(), Some("schedule.moveOccurrence"));
        assert_eq!(command_for("assignments", "generate").unwrap(), Some("assignment.generateCommit"));
        assert_eq!(command_for("feedback", "create").unwrap(), Some("comment.add"));
        // Documents apply nothing, whatever the op.
        assert_eq!(command_for("documents", "create").unwrap(), None);
        assert_eq!(command_for("documents", "update").unwrap(), None);
        // Feedback never updates anything (and never sets a grade).
        assert!(command_for("feedback", "update").is_err());
        assert!(command_for("feedback", "grade").is_err());
        assert!(command_for("schedule", "delete").is_err());
        // S329: a reading check is only ever added, through reading.addCheck.
        assert_eq!(command_for("reading_checks", "create").unwrap(), Some("reading.addCheck"));
        assert!(command_for("reading_checks", "update").is_err());
        assert!(applyable("reading_checks", "batch").is_err());
        // S330: a rubric is only ever saved (and attached), through rubric.save; never a grade.
        assert_eq!(command_for("rubrics", "create").unwrap(), Some("rubric.save"));
        assert!(command_for("rubrics", "delete").is_err());
        assert!(command_for("rubrics", "grade").is_err());
    }

    #[test]
    fn command_for_maps_structure_import() {
        // S343: a structure draft is only ever imported, through structure.importPack.
        assert_eq!(command_for("structure", "import").unwrap(), Some("structure.importPack"));
        assert!(command_for("structure", "update").is_err());
        assert!(command_for("structure", "delete").is_err());
        assert!(applyable("structure", "batch").is_err());
    }

    #[test]
    fn command_for_maps_voice_log_drafts() {
        assert_eq!(command_for("schedule", "status").unwrap(), Some("schedule.setStatus"));
        assert_eq!(command_for("schedule", "log").unwrap(), Some("schedule.logDone"));
        assert!(applyable("schedule", "status").is_ok() && applyable("schedule", "log").is_ok());
        assert!(!batch_ops("schedule").contains(&"status") && !batch_ops("schedule").contains(&"log"));
    }

    #[test]
    fn command_for_maps_rhythms() {
        // S345 (rhythm helper): a rhythm draft is only ever saved as a new rhythm, through
        // rhythm.create; it never updates or applies one.
        assert_eq!(command_for("rhythms", "create").unwrap(), Some("rhythm.create"));
        for op in ["update", "apply", "delete"] {
            assert!(command_for("rhythms", op).is_err(), "{op}");
        }
        assert!(applyable("rhythms", "batch").is_err());
    }

    /// A rhythm draft is saved through `rhythm.create`; one naming another household's category is
    /// NotFound and stays in the inbox.
    #[tokio::test]
    async fn a_rhythm_draft_applies_through_rhythm_create() {
        let k = Kit::new().await;
        let cat = |hid: String| {
            let pool = k.app.pool.clone();
            async move { hearth_core::categories::by_key(&pool, &hid, "together").await.unwrap().id }
        };
        let ours = cat(k.guardian.household_id.clone()).await;
        let b = crate::isolation::other_household(&k).await;
        let theirs = cat(b.household_id.clone()).await;
        let data = |c: &str| {
            json!({ "name": "Co-op day Wednesday", "blocks": [
                { "title": "Morning basket", "categoryId": c, "startTime": "08:00", "durationMin": 30,
                  "lanes": ["together"] } ] })
        };
        let rhythms = |k: &Kit| {
            let pool = k.app.pool.clone();
            async move {
                let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM rhythm").fetch_one(&pool).await.unwrap();
                n
            }
        };
        let id = plugin_draft(&k, "rhythms", json!({ "op": "create", "data": data(&ours) })).await;
        let out = k.guardian("draft.accept", json!({ "id": id })).await.unwrap();
        assert_eq!(out["draft"]["status"], "accepted");
        assert_eq!(out["result"]["name"], "Co-op day Wednesday");
        assert_eq!(rhythms(&k).await, 1);

        let bad = plugin_draft(&k, "rhythms", json!({ "op": "create", "data": data(&theirs) })).await;
        let e = k.guardian("draft.accept", json!({ "id": bad })).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        assert_eq!(k.guardian("draft.get", json!({ "id": bad })).await.unwrap()["status"], "pending");
        assert_eq!(rhythms(&k).await, 1);
    }

    #[test]
    fn command_for_maps_portfolio_captions() {
        // S339: a caption draft re-stars the sample (filling an empty caption only); never unstars.
        assert_eq!(command_for("portfolio", "caption").unwrap(), Some("portfolio.star"));
        assert_eq!(command_for("portfolio", "create").unwrap(), Some("portfolio.star"));
        assert!(command_for("portfolio", "delete").is_err());
        assert!(command_for("portfolio", "update").is_err());
        assert!(applyable("portfolio", "batch").is_err());
    }

    /// S316 (FC2): accepting an edited document keeps the guardian's text, not the AI's.
    #[tokio::test]
    async fn edited_document_keeps_the_guardians_text() {
        let k = Kit::new().await;
        let data = json!({ "kind": "syllabus", "title": "Math 5", "body": "The AI's version" });
        let id = plugin_draft(&k, "documents", json!({ "op": "create", "data": data, "meta": { "part": 1 } })).await;
        let edited = json!({ "kind": "syllabus", "title": "Math 5", "body": "The guardian's version" });
        let out = k.guardian("draft.accept", json!({ "id": id, "data": edited })).await.unwrap();
        assert_eq!(out["draft"]["status"], "edited");
        assert_eq!(out["draft"]["payload"]["data"], edited);
        assert_eq!(out["draft"]["payload"]["meta"], json!({ "part": 1 }), "only data changes");
        assert_eq!(out["draft"]["payload"]["op"], "create");
        let kept = k.guardian("draft.get", json!({ "id": id })).await.unwrap();
        assert_eq!(kept["payload"]["data"]["body"], "The guardian's version");
    }

    /// S316 (FC2): an edited accept that fails leaves the AI's version pending.
    #[tokio::test]
    async fn failed_edited_accept_keeps_the_ai_version() {
        let k = Kit::new().await;
        let id = plugin_draft(&k, "schedule", json!({ "op": "create", "data": { "title": "Nature walk" } })).await;
        let r = k.guardian("draft.accept", json!({ "id": id, "data": { "title": "Edited, still no time" } })).await;
        assert!(r.is_err());
        let d = k.guardian("draft.get", json!({ "id": id })).await.unwrap();
        assert_eq!(d["status"], "pending");
        assert_eq!(d["payload"]["data"], json!({ "title": "Nature walk" }));
    }

    /// An edit too large to keep is refused before anything is applied; the draft stays pending.
    #[tokio::test]
    async fn oversized_edit_is_refused_before_applying() {
        let k = Kit::new().await;
        let id = plugin_draft(&k, "documents", json!({ "op": "create", "data": { "title": "T", "body": "AI" } })).await;
        let huge = json!({ "title": "T", "body": "x".repeat(drafts::MAX_PAYLOAD) });
        let r = k.guardian("draft.accept", json!({ "id": id, "data": huge })).await;
        assert!(matches!(r, Err(CoreError::Invalid { .. })), "{r:?}");
        let d = k.guardian("draft.get", json!({ "id": id })).await.unwrap();
        assert_eq!(d["status"], "pending");
        assert_eq!(d["payload"]["data"]["body"], "AI");
    }

    /// G24 q12a: an edited portfolio draft cannot point at another household's subject; the draft
    /// stays pending and nothing is starred.
    #[tokio::test]
    async fn edited_portfolio_draft_refuses_another_households_subject() {
        let k = Kit::new().await;
        let pool = &k.app.pool;
        let h = hearth_core::household::create(pool, "Other", "US-TX", "America/Chicago").await.unwrap();
        let other = hearth_core::auth::Actor { household_id: h.id, user_id: "other".into(), ..k.guardian.clone() };
        let input =
            hearth_core::courses::SubjectInput { name: "Their Latin".into(), compliance_subjects: vec![], area: None };
        let theirs = hearth_core::courses::create_subject(pool, &other, input).await.unwrap();
        let data = json!({ "studentId": k.eli, "sourceType": "note", "caption": "Museum visit" });
        let id = plugin_draft(&k, "portfolio", json!({ "op": "create", "data": data })).await;
        let before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM portfolio_item").fetch_one(pool).await.unwrap();
        let edited =
            json!({ "studentId": k.eli, "sourceType": "note", "caption": "Museum visit", "subjectId": theirs.id });
        let r = k.guardian("draft.accept", json!({ "id": id, "data": edited })).await;
        assert!(matches!(&r, Err(CoreError::Invalid { field, .. }) if field == "subjectId"), "{r:?}");
        let after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM portfolio_item").fetch_one(pool).await.unwrap();
        assert_eq!(after, before, "no row inserted");
        assert_eq!(k.guardian("draft.get", json!({ "id": id })).await.unwrap()["status"], "pending");
    }

    async fn eli_category(k: &Kit) -> String {
        hearth_core::categories::by_key(
            &k.app.pool,
            &k.guardian.household_id,
            &hearth_core::categories::student_key(&k.eli),
        )
        .await
        .unwrap()
        .id
    }

    fn create(title: &str, cat: &str, start: &str, eli: &str) -> Value {
        json!({ "op": "create", "data": { "title": title, "categoryId": cat, "startAt": start, "durationMin": 45,
                                          "rrule": "FREQ=WEEKLY;BYDAY=MO,WE;COUNT=4", "studentIds": [eli] } })
    }

    /// S321: a batch is applyable only for a target with batch ops, and each of those ops has an
    /// undo.
    #[test]
    fn batch_ops_and_applyable() {
        assert!(applyable("schedule", "batch").is_ok());
        assert!(applyable("lessons", "batch").is_err());
        assert!(applyable("documents", "batch").is_err());
        assert!(applyable("schedule", "create").is_ok());
        assert!(applyable("schedule", "delete").is_err());
        for op in batch_ops("schedule") {
            assert!(command_for("schedule", op).unwrap().is_some(), "{op} applies through a command");
            let before = json!({ "startAt": "2026-11-16T15:00:00Z", "durationMin": 45 });
            let result = json!({ "id": "b1", "startAt": "2026-11-17T16:00:00Z" });
            assert!(undo_for("schedule", op, &before, &result).is_some(), "{op} can be undone");
        }
    }

    /// S321: accepting a batch applies every change in order through the normal command.
    #[tokio::test]
    async fn a_batch_draft_applies_every_change_in_order() {
        let k = Kit::new().await;
        let cat = eli_category(&k).await;
        let changes = json!([
            create("Math, part 1", &cat, "2026-11-16T15:00:00Z", &k.eli),
            create("Math, part 2", &cat, "2026-12-07T15:00:00Z", &k.eli),
        ]);
        let id = plugin_draft(&k, "schedule", json!({ "op": "batch", "data": { "changes": changes } })).await;
        let before = blocks(&k).await;
        let out = k.guardian("draft.accept", json!({ "id": id })).await.unwrap();
        assert_eq!(out["draft"]["status"], "accepted");
        let results = out["result"]["results"].as_array().unwrap();
        assert_eq!(results.len(), 2);
        assert_eq!(
            (results[0]["title"].as_str(), results[1]["title"].as_str()),
            (Some("Math, part 1"), Some("Math, part 2"))
        );
        assert_eq!(results[0]["rrule"], "FREQ=WEEKLY;BYDAY=MO,WE;COUNT=4");
        assert_eq!(blocks(&k).await, before + 2);
        // The result says how to take the plan back, newest first (ADR-158); doing so leaves the
        // calendar as it was, even for a block marked done in between (no tombstone, ADR-170).
        let undo = out["result"]["undo"].as_array().unwrap();
        assert_eq!(undo.len(), 2);
        assert_eq!(
            undo[0],
            json!({ "command": "schedule.deleteBlock", "data": { "id": results[1]["id"], "undo": true } })
        );
        assert_eq!(undo[1]["data"]["id"], results[0]["id"]);
        let mark = json!({ "blockId": results[0]["id"], "occurrenceStart": "2026-11-16T15:00:00Z", "status": "done" });
        k.guardian("schedule.setStatus", mark).await.unwrap();
        for u in undo {
            k.guardian(u["command"].as_str().unwrap(), u["data"].clone()).await.unwrap();
        }
        assert_eq!(blocks(&k).await, before);
    }

    /// ADR-170: the accepted toast's Undo of a voice-log `log` draft (`schedule.deleteBlock` with
    /// `undo`) removes the logged block outright, although it was created done, so D1 and D2 go back
    /// to what they were. A plain delete of the same kind of block keeps it as a tombstone.
    #[tokio::test]
    async fn undoing_an_accepted_log_draft_leaves_nothing_on_d1_or_d2() {
        let k = Kit::new().await;
        let cat = eli_category(&k).await;
        let start = hearth_core::time::format_iso(chrono::Utc::now() - chrono::Duration::hours(2));
        let data = json!({ "title": "Nature walk", "categoryId": cat, "startAt": start, "durationMin": 90,
                           "studentIds": [k.eli] });
        let metrics = || async {
            let m = |key: &str| json!({ "studentId": k.eli, "metricKey": key, "range": "weeks4" });
            (
                k.guardian("progress.metric", m("D1")).await.unwrap(),
                k.guardian("progress.metric", m("D2")).await.unwrap(),
            )
        };
        let left = |id: Value| {
            let pool = k.app.pool.clone();
            async move {
                sqlx::query_scalar::<_, i64>(
                    "SELECT (SELECT COUNT(*) FROM schedule_block WHERE id=?1) + (SELECT COUNT(*) FROM block_status_event WHERE block_id=?1)",
                )
                .bind(id.as_str().unwrap().to_string())
                .fetch_one(&pool)
                .await
                .unwrap()
            }
        };
        let before = metrics().await;

        let id = plugin_draft(&k, "schedule", json!({ "op": "log", "data": data.clone() })).await;
        let out = k.guardian("draft.accept", json!({ "id": id })).await.unwrap();
        let logged = out["result"]["id"].clone();
        assert_eq!(out["result"]["status"], "done");
        assert_ne!(metrics().await.0, before.0, "the logged hours are on D1");
        k.guardian("schedule.deleteBlock", json!({ "id": logged, "undo": true })).await.unwrap();
        assert_eq!(left(logged).await, 0, "no block row or status event is left");
        assert_eq!(metrics().await, before);

        // Deleting it later, not undoing it, keeps the history.
        let kept = k.guardian("schedule.logDone", data).await.unwrap()["id"].clone();
        k.guardian("schedule.deleteBlock", json!({ "id": kept })).await.unwrap();
        assert_eq!(left(kept).await, 2, "the tombstone and its done event stay");
        assert_ne!(metrics().await.0, before.0);
    }

    /// S321: one failing change undoes the ones already applied; the draft stays pending and names
    /// the change that failed.
    #[tokio::test]
    async fn a_failing_change_undoes_the_batch() {
        let k = Kit::new().await;
        let cat = eli_category(&k).await;
        let changes = json!([
            create("Math, part 1", &cat, "2026-11-16T15:00:00Z", &k.eli),
            create("Math, part 2", "no-such-category", "2026-12-07T15:00:00Z", &k.eli),
        ]);
        let id = plugin_draft(&k, "schedule", json!({ "op": "batch", "data": { "changes": changes } })).await;
        let before = blocks(&k).await;
        let e = k.guardian("draft.accept", json!({ "id": id })).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "changes[1].categoryId"), "{e:?}");
        assert_eq!(blocks(&k).await, before, "the first block was deleted again");
        assert_eq!(k.guardian("draft.get", json!({ "id": id })).await.unwrap()["status"], "pending");
    }

    /// S321: ops a batch may not hold, and moves of more than one occurrence, are refused before
    /// anything is written.
    #[tokio::test]
    async fn batch_refuses_unknown_ops_and_scopes() {
        let k = Kit::new().await;
        let cat = eli_category(&k).await;
        let before = blocks(&k).await;
        for (changes, field) in [
            (
                json!([create("Math", &cat, "2026-11-16T15:00:00Z", &k.eli), { "op": "update", "data": { "id": "x" } }]),
                "changes[1].op",
            ),
            (
                json!([{ "op": "create", "data": { "title": "Math", "categoryId": cat, "startAt": "2026-11-16T15:00:00Z",
                                                   "durationMin": 45, "studentIds": [k.eli], "scope": "all" } }]),
                "changes[0].scope",
            ),
            (json!([]), "changes"),
        ] {
            let id = plugin_draft(&k, "schedule", json!({ "op": "batch", "data": { "changes": changes } })).await;
            let e = k.guardian("draft.accept", json!({ "id": id })).await.unwrap_err();
            assert!(matches!(&e, CoreError::Invalid { field: f, .. } if f == field), "{e:?}");
            assert_eq!(blocks(&k).await, before, "nothing is written");
            assert_eq!(k.guardian("draft.get", json!({ "id": id })).await.unwrap()["status"], "pending");
        }
    }

    /// S321 (planning C2): when an undo fails, part of the plan stays applied, so the draft keeps
    /// its claim (never applied twice) and the audit log records what was applied.
    #[tokio::test]
    async fn a_failed_undo_keeps_the_draft_claimed() {
        let k = Kit::new().await;
        let cat = eli_category(&k).await;
        let changes = json!([
            create("Math, part 1", &cat, "2026-11-16T15:00:00Z", &k.eli),
            create("Math, part 2", "no-such-category", "2026-12-07T15:00:00Z", &k.eli),
        ]);
        let id = plugin_draft(&k, "schedule", json!({ "op": "batch", "data": { "changes": changes } })).await;
        let before = blocks(&k).await;
        BREAK_UNDO.lock().unwrap().push(k.guardian.household_id.clone());
        let e = k.guardian("draft.accept", json!({ "id": id })).await.unwrap_err();
        BREAK_UNDO.lock().unwrap().retain(|h| *h != k.guardian.household_id);
        assert!(matches!(&e, CoreError::Internal(m) if m.contains("couldn't be undone")), "{e:?}");
        assert_eq!(blocks(&k).await, before + 1, "the first block stayed");
        assert_ne!(k.guardian("draft.get", json!({ "id": id })).await.unwrap()["status"], "pending");
        assert!(matches!(k.guardian("draft.accept", json!({ "id": id })).await, Err(CoreError::Conflict(_))));
        assert_eq!(blocks(&k).await, before + 1, "never applied twice");
        let audit: String =
            sqlx::query_scalar("SELECT detail_json FROM audit_log WHERE action='draft.accept.partial' AND target=?")
                .bind(&id)
                .fetch_one(&k.app.pool)
                .await
                .unwrap();
        assert!(audit.contains("Math, part 1"), "{audit}");
    }

    async fn block_time(k: &Kit, id: &str) -> (String, i64) {
        sqlx::query_as("SELECT start_at, duration_min FROM schedule_block WHERE id=?")
            .bind(id)
            .fetch_one(&k.app.pool)
            .await
            .unwrap()
    }

    /// S322: a batch may move one-off blocks; when a later change fails, the moved block goes back
    /// to its old start and length through `schedule.moveOccurrence`.
    #[tokio::test]
    async fn a_batch_move_is_undone_too() {
        let k = Kit::new().await;
        let was = block_time(&k, &k.eli_block).await;
        let mv = json!({ "op": "move", "data": { "blockId": k.eli_block, "occurrenceStart": was.0,
                                                 "newStart": "2026-11-18T16:00:00Z", "newDuration": 30, "scope": "this" } });
        // Applied on its own, the move lands.
        let ok = plugin_draft(&k, "schedule", json!({ "op": "batch", "data": { "changes": [mv.clone()] } })).await;
        let out = k.guardian("draft.accept", json!({ "id": ok })).await.unwrap();
        assert_eq!(out["result"]["results"][0]["startAt"], "2026-11-18T16:00:00Z");
        assert_eq!(block_time(&k, &k.eli_block).await, ("2026-11-18T16:00:00Z".to_string(), 30));
        assert_eq!(out["result"]["undo"][0]["command"], "schedule.moveOccurrence");
        assert_eq!(out["result"]["undo"][0]["data"]["newStart"], was.0.as_str());
        // Put it back, then a move followed by a failing create: the move is undone.
        k.guardian(
            "schedule.moveOccurrence",
            json!({ "blockId": k.eli_block, "occurrenceStart": "2026-11-18T16:00:00Z", "newStart": was.0,
                    "newDuration": was.1 }),
        )
        .await
        .unwrap();
        let changes = json!([mv, create("Math, part 2", "no-such-category", "2026-12-07T15:00:00Z", &k.eli)]);
        let id = plugin_draft(&k, "schedule", json!({ "op": "batch", "data": { "changes": changes } })).await;
        let before = blocks(&k).await;
        let e = k.guardian("draft.accept", json!({ "id": id })).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "changes[1].categoryId"), "{e:?}");
        assert_eq!(block_time(&k, &k.eli_block).await, was, "the move was undone");
        assert_eq!(blocks(&k).await, before);
        assert_eq!(k.guardian("draft.get", json!({ "id": id })).await.unwrap()["status"], "pending");
    }

    /// S322 (planning C4): a batch never moves an occurrence of a repeating block.
    #[tokio::test]
    async fn a_batch_refuses_to_move_a_repeating_block() {
        let k = Kit::new().await;
        let cat = eli_category(&k).await;
        let made = k
            .guardian("schedule.createBlock", create("Math", &cat, "2026-11-16T15:00:00Z", &k.eli)["data"].clone())
            .await
            .unwrap();
        let first = made["startAt"].as_str().unwrap().to_string();
        let changes = json!([
            create("Math, part 1", &cat, "2026-11-30T15:00:00Z", &k.eli),
            { "op": "move", "data": { "blockId": made["id"], "occurrenceStart": first,
                                      "newStart": "2026-11-17T15:00:00Z", "scope": "this" } },
        ]);
        let id = plugin_draft(&k, "schedule", json!({ "op": "batch", "data": { "changes": changes } })).await;
        let before = blocks(&k).await;
        let e = k.guardian("draft.accept", json!({ "id": id })).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "changes[1].blockId"), "{e:?}");
        assert_eq!(blocks(&k).await, before, "the create before it was undone");
        let exceptions: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM block_exception WHERE block_id=?")
            .bind(made["id"].as_str().unwrap())
            .fetch_one(&k.app.pool)
            .await
            .unwrap();
        assert_eq!(exceptions, 0);
    }

    /// S334: no draft, whatever its target and op, is ever applied as a grade. A suggested score
    /// (writing feedback, connected apps) lives only in a draft's meta.
    #[test]
    fn no_draft_target_ever_sets_a_grade() {
        let targets = [
            "schedule",
            "assignments",
            "lessons",
            "portfolio",
            "reading_checks",
            "rubrics",
            "rhythms",
            "feedback",
            "messages",
            "documents",
            "answers",
            "grades",
            "grade",
            "submissions",
        ];
        let ops = ["create", "update", "move", "generate", "record", "import", "grade", "set", "batch"];
        for t in targets {
            for op in ops {
                if let Ok(Some(c)) = command_for(t, op) {
                    assert!(!c.starts_with("grade."), "{t}/{op} applies {c}");
                }
            }
        }
        assert_eq!(command_for("feedback", "create").unwrap(), Some("comment.add"));
    }

    #[test]
    fn command_for_maps_answers_record() {
        assert_eq!(command_for("answers", "record").unwrap(), Some("submission.recordAnswers"));
        assert!(command_for("answers", "create").is_err());
        assert!(command_for("answers", "update").is_err());
        assert!(applyable("answers", "record").is_ok());
        assert!(applyable("answers", "batch").is_err());
    }

    #[test]
    fn applyable_matches_command_for() {
        assert!(applyable("documents", "create").is_ok());
        assert!(applyable("lessons", "create").is_ok());
        assert!(applyable("feedback", "grade").is_err());
        assert!(applyable("grades", "create").is_err());
    }

    #[tokio::test]
    async fn edits_discards_and_failures() {
        let k = Kit::new().await;
        // A draft whose data the normal command refuses stays in the inbox.
        let bad = plugin_draft(&k, "schedule", json!({ "op": "create", "data": { "title": "No time" } })).await;
        assert!(k.guardian("draft.accept", json!({ "id": bad })).await.is_err());
        assert_eq!(k.guardian("draft.get", json!({ "id": bad })).await.unwrap()["status"], "pending");
        // Discard applies nothing.
        let before = blocks(&k).await;
        let out = k.guardian("draft.discard", json!({ "id": bad })).await.unwrap();
        assert_eq!(out["status"], "discarded");
        assert_eq!(blocks(&k).await, before);
        assert!(k.guardian("draft.accept", json!({ "id": bad })).await.is_err());
        // A message draft is accepted for the guardian to send; nothing is sent or written.
        let msg = plugin_draft(&k, "messages", json!({ "op": "create", "data": { "body": "See you Friday" } })).await;
        let out =
            k.guardian("draft.accept", json!({ "id": msg, "data": { "body": "See you Saturday" } })).await.unwrap();
        assert_eq!(out["draft"]["status"], "edited");
        assert_eq!(out["result"], Value::Null);
        // Students and co-teachers never see the inbox.
        assert!(k.as_actor(&k.coteacher, "draft.list", json!({})).await.is_err());
        assert!(k.as_student(&k.eli, "draft.list", json!({})).await.is_err());
    }
}
