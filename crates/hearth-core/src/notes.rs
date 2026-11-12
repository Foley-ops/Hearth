//! Quick notes about a student ("Add a note or photo" on Today).

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::time::{format_date, now_iso, parse_date};
use crate::{CoreError, CoreResult, audit, students};

#[derive(Debug, Clone, Serialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: String,
    pub household_id: String,
    pub student_id: String,
    pub subject_id: Option<String>,
    pub body: String,
    pub on_date: String,
    pub created_by: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewNote {
    pub student_id: String,
    pub subject_id: Option<String>,
    #[serde(default)]
    pub body: String,
    pub on_date: Option<String>,
}

pub async fn create(pool: &Pool, actor: &Actor, n: NewNote, today: NaiveDate) -> CoreResult<Note> {
    actor.require_adult()?;
    students::get_in(pool, actor, &n.student_id).await?;
    if let Some(s) = &n.subject_id {
        let ok: Option<String> = sqlx::query_scalar("SELECT id FROM subject WHERE id=? AND household_id=?")
            .bind(s)
            .bind(&actor.household_id)
            .fetch_optional(pool)
            .await?;
        ok.ok_or_else(|| CoreError::invalid("subjectId", "Unknown subject"))?;
    }
    let on = match &n.on_date {
        Some(d) => format_date(parse_date(d).map_err(|_| CoreError::invalid("onDate", "Use a date like 2026-11-12"))?),
        None => format_date(today),
    };
    let id = new_id();
    sqlx::query(
        "INSERT INTO note (id, household_id, student_id, subject_id, body, on_date, created_by, created_at)
         VALUES (?,?,?,?,?,?,?,?)",
    )
    .bind(&id)
    .bind(&actor.household_id)
    .bind(&n.student_id)
    .bind(&n.subject_id)
    .bind(n.body.trim())
    .bind(&on)
    .bind(&actor.user_id)
    .bind(now_iso())
    .execute(pool)
    .await?;
    audit::record(pool, Some(actor), "note.create", &id, serde_json::json!({})).await?;
    Ok(sqlx::query_as("SELECT * FROM note WHERE id=?").bind(&id).fetch_one(pool).await?)
}

pub async fn list(pool: &Pool, actor: &Actor, student_id: &str) -> CoreResult<Vec<Note>> {
    actor.require_adult()?;
    students::get_in(pool, actor, student_id).await?;
    Ok(sqlx::query_as("SELECT * FROM note WHERE student_id=? ORDER BY on_date DESC, created_at DESC")
        .bind(student_id)
        .fetch_all(pool)
        .await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    #[tokio::test]
    async fn notes_with_a_photo_can_be_starred() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let today = NaiveDate::from_ymd_opt(2026, 11, 12).unwrap();
        let n = create(
            &pool,
            &w.actor,
            NewNote { student_id: w.june.clone(), body: " Built a bird feeder ".into(), ..Default::default() },
            today,
        )
        .await
        .unwrap();
        assert_eq!((n.body.as_str(), n.on_date.as_str()), ("Built a bird feeder", "2026-11-12"));
        let dir = std::env::temp_dir().join(format!("hearth-note-{}", crate::ids::new_id()));
        let blobs = crate::blobs::BlobStore::new(&dir);
        let png = include_bytes!("../../../fixtures/uploads/tiny.png");
        let photo = crate::attachments::create(
            &pool,
            &blobs,
            &w.actor,
            "note",
            &n.id,
            png,
            Some("image/png"),
            Some("feeder.png"),
        )
        .await
        .unwrap();
        let item = crate::portfolio::star(
            &pool,
            &w.actor,
            crate::portfolio::StarInput {
                student_id: w.june.clone(),
                source_type: "attachment".into(),
                source_id: Some(photo.id),
                caption: Some(n.body.clone()),
                ..Default::default()
            },
            today,
        )
        .await
        .unwrap();
        assert_eq!(item.mime.as_deref(), Some("image/png"));
        assert_eq!(list(&pool, &w.actor, &w.june).await.unwrap().len(), 1);
        let june = Actor { role: crate::auth::Role::Student, student_id: Some(w.june.clone()), ..w.actor.clone() };
        assert!(
            create(&pool, &june, NewNote { student_id: w.june.clone(), ..Default::default() }, today).await.is_err()
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
