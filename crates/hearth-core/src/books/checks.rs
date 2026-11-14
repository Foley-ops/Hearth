//! Comprehension checks on a reading entry: guardian-written questions, an audio or typed
//! narration, or a book report (a submission). waiting → submitted → checked.

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::reading::get_entry;
use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::{CoreError, CoreResult, audit};

pub const KINDS: [&str; 4] = ["questions", "narration_audio", "narration_text", "report"];

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub id: String,
    pub reading_entry_id: String,
    pub kind: String,
    pub prompt: Option<String>,
    pub submission_id: Option<String>,
    pub status: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckInput {
    pub entry_id: String,
    pub kind: String,
    pub prompt: Option<String>,
    pub submission_id: Option<String>,
}

async fn get(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<Check> {
    let c: Check = sqlx::query_as("SELECT * FROM comprehension_check WHERE id=?")
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("check"))?;
    get_entry(pool, actor, &c.reading_entry_id).await?;
    Ok(c)
}

/// What `add` checks before writing: an adult, an entry of the actor's household, a known kind,
/// and questions written out. AI drafts run it when they are proposed (ADR-106), so a draft the
/// inbox holds is one `reading.addCheck` will take.
pub async fn check(pool: &Pool, actor: &Actor, c: &CheckInput) -> CoreResult<()> {
    actor.require_adult()?;
    get_entry(pool, actor, &c.entry_id).await?;
    if !KINDS.contains(&c.kind.as_str()) {
        return Err(CoreError::invalid("kind", "Unknown check"));
    }
    if c.kind == "questions" && c.prompt.as_deref().is_none_or(|p| p.trim().is_empty()) {
        return Err(CoreError::invalid("prompt", "Write the questions"));
    }
    Ok(())
}

/// Guardian attaches a check to a reading entry.
pub async fn add(pool: &Pool, actor: &Actor, c: CheckInput) -> CoreResult<Check> {
    check(pool, actor, &c).await?;
    let id = new_id();
    sqlx::query("INSERT INTO comprehension_check (id,reading_entry_id,kind,prompt,submission_id) VALUES (?,?,?,?,?)")
        .bind(&id)
        .bind(&c.entry_id)
        .bind(&c.kind)
        .bind(c.prompt.as_deref().map(str::trim))
        .bind(&c.submission_id)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "reading.addCheck", &id, json!({ "kind": c.kind })).await?;
    get(pool, actor, &id).await
}

pub async fn list(pool: &Pool, actor: &Actor, entry_id: &str) -> CoreResult<Vec<Check>> {
    get_entry(pool, actor, entry_id).await?;
    Ok(sqlx::query_as("SELECT * FROM comprehension_check WHERE reading_entry_id=? ORDER BY rowid")
        .bind(entry_id)
        .fetch_all(pool)
        .await?)
}

/// The student hands in their answer/narration (optionally linking a submission).
pub async fn submit(pool: &Pool, actor: &Actor, id: &str, submission_id: Option<&str>) -> CoreResult<Check> {
    let c = get(pool, actor, id).await?;
    if c.status == "checked" {
        return Err(CoreError::Conflict("This check is already done".into()));
    }
    sqlx::query(
        "UPDATE comprehension_check SET status='submitted', submission_id=COALESCE(?, submission_id) WHERE id=?",
    )
    .bind(submission_id)
    .bind(id)
    .execute(pool)
    .await?;
    audit::record(pool, Some(actor), "reading.submitCheck", id, json!({})).await?;
    get(pool, actor, id).await
}

/// The guardian marks it checked.
pub async fn mark_checked(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<Check> {
    actor.require_adult()?;
    get(pool, actor, id).await?;
    sqlx::query("UPDATE comprehension_check SET status='checked' WHERE id=?").bind(id).execute(pool).await?;
    audit::record(pool, Some(actor), "reading.markChecked", id, json!({})).await?;
    get(pool, actor, id).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::books::reading::{StartInput, start};
    use crate::books::{BookInput, create};
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    #[tokio::test]
    async fn waiting_submitted_checked() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = create(
            &pool,
            &w.actor,
            BookInput { title: "Treasure Island".into(), kind: "reading".into(), ..Default::default() },
        )
        .await
        .unwrap();
        let e = start(
            &pool,
            &w.actor,
            StartInput {
                student_id: w.eli.clone(),
                book_id: b.id,
                started_on: "2026-11-01".into(),
                read_together: false,
            },
        )
        .await
        .unwrap();
        assert!(
            add(&pool, &w.actor, CheckInput { entry_id: e.id.clone(), kind: "questions".into(), ..Default::default() })
                .await
                .is_err()
        );
        let q = add(
            &pool,
            &w.actor,
            CheckInput {
                entry_id: e.id.clone(),
                kind: "questions".into(),
                prompt: Some("Why does Jim hide in the apple barrel?".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let n = add(
            &pool,
            &w.actor,
            CheckInput { entry_id: e.id.clone(), kind: "narration_audio".into(), ..Default::default() },
        )
        .await
        .unwrap();
        assert_eq!(q.status, "waiting");
        let eli = crate::auth::Actor {
            user_id: "u".into(),
            role: crate::auth::Role::Student,
            household_id: w.actor.household_id.clone(),
            student_id: Some(w.eli.clone()),
        };
        assert_eq!(submit(&pool, &eli, &n.id, None).await.unwrap().status, "submitted");
        let june = crate::auth::Actor { student_id: Some(w.june.clone()), ..eli.clone() };
        assert!(matches!(submit(&pool, &june, &q.id, None).await, Err(CoreError::Forbidden(_))));
        assert!(mark_checked(&pool, &eli, &n.id).await.is_err());
        assert_eq!(mark_checked(&pool, &w.actor, &n.id).await.unwrap().status, "checked");
        assert!(submit(&pool, &eli, &n.id, None).await.is_err());
        assert_eq!(list(&pool, &w.actor, &e.id).await.unwrap().len(), 2);
    }
}
