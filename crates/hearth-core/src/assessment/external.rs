//! External assessment results: name, date, scale score, percentile and the score report attached.

use serde::{Deserialize, Serialize};

use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::time::{format_date, now_iso, parse_date};
use crate::{CoreError, CoreResult, audit, students};

#[derive(Debug, Clone, Serialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ExternalResult {
    pub id: String,
    pub student_id: String,
    pub test_name: String,
    pub subject: Option<String>,
    pub taken_on: String,
    pub scale_score: Option<f64>,
    pub percentile: Option<i64>,
    pub notes: String,
    /// Number of attached files (score reports).
    pub attachments: i64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewResult {
    pub student_id: String,
    pub test_name: String,
    pub subject: Option<String>,
    pub taken_on: String,
    pub scale_score: Option<f64>,
    pub percentile: Option<i64>,
    #[serde(default)]
    pub notes: String,
}

const SELECT: &str =
    "SELECT r.id, r.student_id, r.test_name, r.subject, r.taken_on, r.scale_score, r.percentile, r.notes,
    (SELECT COUNT(*) FROM attachment a WHERE a.owner_type='external_result' AND a.owner_id=r.id) AS attachments
    FROM external_result r";

pub async fn create(pool: &Pool, actor: &Actor, n: NewResult) -> CoreResult<ExternalResult> {
    actor.require_adult()?;
    students::get_in(pool, actor, &n.student_id).await?;
    let name = n.test_name.trim();
    if name.is_empty() {
        return Err(CoreError::invalid("testName", "Name the test"));
    }
    let on =
        format_date(parse_date(&n.taken_on).map_err(|_| CoreError::invalid("takenOn", "Use a date like 2026-11-12"))?);
    if let Some(p) = n.percentile
        && !(1..=99).contains(&p)
    {
        return Err(CoreError::invalid("percentile", "Percentile is between 1 and 99"));
    }
    if n.scale_score.is_some_and(|s| !s.is_finite() || s < 0.0) {
        return Err(CoreError::invalid("scaleScore", "Enter the scale score as a positive number"));
    }
    let subject = n.subject.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let id = new_id();
    sqlx::query(
        "INSERT INTO external_result (id, household_id, student_id, test_name, subject, taken_on, scale_score, percentile, notes, created_by, created_at)
         VALUES (?,?,?,?,?,?,?,?,?,?,?)",
    )
    .bind(&id)
    .bind(&actor.household_id)
    .bind(&n.student_id)
    .bind(name)
    .bind(subject)
    .bind(&on)
    .bind(n.scale_score)
    .bind(n.percentile)
    .bind(n.notes.trim())
    .bind(&actor.user_id)
    .bind(now_iso())
    .execute(pool)
    .await?;
    audit::record(pool, Some(actor), "result.create", &id, serde_json::json!({})).await?;
    get(pool, actor, &id).await
}

pub async fn get(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<ExternalResult> {
    actor.require_adult()?;
    sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} WHERE r.id=? AND r.household_id=?")))
        .bind(id)
        .bind(&actor.household_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("result"))
}

/// A student's results, oldest first (the order the progress chart draws them).
pub async fn list(pool: &Pool, actor: &Actor, student_id: &str) -> CoreResult<Vec<ExternalResult>> {
    actor.require_adult()?;
    students::get_in(pool, actor, student_id).await?;
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} WHERE r.student_id=? ORDER BY r.taken_on, r.created_at")))
        .bind(student_id)
        .fetch_all(pool)
        .await?)
}

pub async fn delete(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<()> {
    get(pool, actor, id).await?;
    sqlx::query("DELETE FROM attachment WHERE owner_type='external_result' AND owner_id=?")
        .bind(id)
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM external_result WHERE id=?").bind(id).execute(pool).await?;
    audit::record(pool, Some(actor), "result.delete", id, serde_json::json!({})).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    fn map(student: &str, on: &str, score: f64) -> NewResult {
        NewResult {
            student_id: student.into(),
            test_name: "MAP Growth".into(),
            subject: Some("Math".into()),
            taken_on: on.into(),
            scale_score: Some(score),
            percentile: Some(62),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn results_record_list_in_date_order_and_delete() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        create(&pool, &w.actor, map(&w.june, "2026-05-01", 214.0)).await.unwrap();
        let fall = create(&pool, &w.actor, map(&w.june, "2025-09-15", 205.0)).await.unwrap();
        assert_eq!(fall.attachments, 0);
        let png = include_bytes!("../../../../fixtures/uploads/tiny.png");
        let dir = std::env::temp_dir().join(format!("hearth-result-{}", new_id()));
        let blobs = crate::blobs::BlobStore::new(&dir);
        crate::attachments::create(
            &pool,
            &blobs,
            &w.actor,
            "external_result",
            &fall.id,
            png,
            Some("image/png"),
            Some("report.png"),
        )
        .await
        .unwrap();
        let all = list(&pool, &w.actor, &w.june).await.unwrap();
        assert_eq!(all.iter().map(|r| r.taken_on.as_str()).collect::<Vec<_>>(), ["2025-09-15", "2026-05-01"]);
        assert_eq!(all[0].attachments, 1);
        assert!(list(&pool, &w.actor, &w.eli).await.unwrap().is_empty());
        delete(&pool, &w.actor, &fall.id).await.unwrap();
        assert_eq!(list(&pool, &w.actor, &w.june).await.unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn bad_input_and_students_are_refused() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let mut bad = map(&w.june, "2026-05-01", 214.0);
        bad.percentile = Some(100);
        assert!(create(&pool, &w.actor, bad).await.is_err());
        let blank = NewResult { test_name: " ".into(), ..map(&w.june, "2026-05-01", 1.0) };
        assert!(create(&pool, &w.actor, blank).await.is_err());
        assert!(create(&pool, &w.actor, map(&w.june, "May 1", 214.0)).await.is_err());
        let june = Actor { role: crate::auth::Role::Student, student_id: Some(w.june.clone()), ..w.actor.clone() };
        assert!(list(&pool, &june, &w.june).await.is_err());
        assert!(create(&pool, &june, map(&w.june, "2026-05-01", 1.0)).await.is_err());
    }
}
