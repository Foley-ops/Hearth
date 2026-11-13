//! `draft.*`: the drafts inbox (AI_INTEGRATION §8, Plugin API v1 §6). Guardians only. Accepting a
//! draft applies it through the normal command for its target (same checks, same audit), so a draft
//! can never do what the guardian could not do by hand. Discarding applies nothing.

use hearth_core::drafts;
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
        ("assignments", "create") => Some("assignment.create"),
        ("assignments", "update") => Some("assignment.update"),
        ("lessons", "create") => Some("lesson.create"),
        ("lessons", "update") => Some("lesson.update"),
        ("portfolio", "create") => Some("portfolio.star"),
        // From connected AI apps (ADR-106).
        ("schedule", "move") => Some("schedule.moveOccurrence"),
        ("assignments", "generate") => Some("assignment.generateCommit"),
        // Feedback becomes the guardian's comment on the submission, never a grade.
        ("feedback", "create") => Some("comment.add"),
        ("messages", _) => None,
        // A plan or report comments: accepted for the guardian to use; nothing is written.
        ("documents", _) => None,
        _ => return Err(CoreError::invalid("draft", format!("A {target_type} {op} draft cannot be applied"))),
    };
    Ok(c)
}

/// Whether `draft.accept` can apply a draft of `target_type` with `op` (whatever it maps to).
/// Proposers check this before storing, so the inbox never holds a draft accept would refuse.
pub fn applyable(target_type: &str, op: &str) -> CoreResult<()> {
    command_for(target_type, op).map(|_| ())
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
    let applied = async {
        let target = d.target_type.as_deref().unwrap_or("");
        match command_for(target, &op)? {
            Some(cmd) => crate::registry().call(ctx.clone(), cmd, data).await,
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
        Err(e) => {
            // Applying failed (bad data, or the target changed): the draft goes back to the inbox.
            drafts::release(&pool, &actor, &d.id).await?;
            Err(e)
        }
    }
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
