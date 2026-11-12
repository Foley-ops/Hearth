//! Portfolio: dated work samples starred per student (PROJECT §8.14). Starring and nudges arrive in S172;
//! this module starts with the read side the student portal needs.

use serde::Serialize;

use crate::CoreResult;
use crate::auth::Actor;
use crate::db::Pool;

#[derive(Debug, Clone, Serialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub student_id: String,
    pub term_id: Option<String>,
    pub subject_id: Option<String>,
    pub subject_name: Option<String>,
    pub on_date: String,
    pub source_type: String,
    pub source_id: String,
    pub caption: Option<String>,
    /// For attachment samples: the attachment's type, so photos can be shown inline.
    pub mime: Option<String>,
}

/// Starred items for one student, newest first. Students may only list their own.
pub async fn list(pool: &Pool, actor: &Actor, student_id: &str, term_id: Option<&str>) -> CoreResult<Vec<Item>> {
    actor.require_student_scope(student_id)?;
    Ok(sqlx::query_as(
        "SELECT p.id, p.student_id, p.term_id, p.subject_id, s.name AS subject_name, p.on_date, p.source_type,
                p.source_id, p.caption, a.mime
         FROM portfolio_item p
         JOIN student st ON st.id = p.student_id
         LEFT JOIN subject s ON s.id = p.subject_id
         LEFT JOIN attachment a ON p.source_type = 'attachment' AND a.id = p.source_id
         WHERE p.student_id = ?1 AND st.household_id = ?2 AND (?3 IS NULL OR p.term_id = ?3)
         ORDER BY p.on_date DESC, p.created_at DESC",
    )
    .bind(student_id)
    .bind(&actor.household_id)
    .bind(term_id)
    .fetch_all(pool)
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;
    use crate::time::now_iso;

    #[tokio::test]
    async fn lists_own_items_only() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        for (id, sid, date) in
            [("p1", &w.eli, "2026-11-02"), ("p2", &w.eli, "2026-11-09"), ("p3", &w.june, "2026-11-03")]
        {
            sqlx::query(
                "INSERT INTO portfolio_item (id, student_id, on_date, source_type, source_id, caption, created_at)
                 VALUES (?1, ?2, ?3, 'note', 'n', 'Sample', ?4)",
            )
            .bind(id)
            .bind(sid)
            .bind(date)
            .bind(now_iso())
            .execute(&pool)
            .await
            .unwrap();
        }
        let ids: Vec<_> = list(&pool, &w.actor, &w.eli, None).await.unwrap().into_iter().map(|i| i.id).collect();
        assert_eq!(ids, ["p2", "p1"]);
        let eli = Actor {
            user_id: "u".into(),
            role: crate::auth::Role::Student,
            household_id: w.actor.household_id.clone(),
            student_id: Some(w.eli.clone()),
        };
        assert_eq!(list(&pool, &eli, &w.eli, None).await.unwrap().len(), 2);
        assert!(matches!(list(&pool, &eli, &w.june, None).await, Err(crate::CoreError::Forbidden(_))));
    }
}
