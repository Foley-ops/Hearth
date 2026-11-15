//! The "Unscheduled" tray: a student's lessons and assignments that no block links to yet.

use chrono::NaiveDate;
use serde::Serialize;

use crate::CoreResult;
use crate::db::Pool;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TrayItem {
    /// `lesson` or `assignment`.
    pub kind: String,
    pub id: String,
    pub title: String,
    pub student_id: String,
    pub course_id: String,
    pub course_title: String,
    pub minutes: i64,
    /// Due date that already passed ("carried over from …"), if any.
    pub carried_from: Option<String>,
}

pub async fn unscheduled(pool: &Pool, household_id: &str, today: NaiveDate) -> CoreResult<Vec<TrayItem>> {
    let lessons: Vec<(String, String, String, Option<i64>, String, String)> = sqlx::query_as(
        "SELECT l.id, l.title, l.student_id, l.est_minutes, c.id, c.title FROM lesson l
         JOIN unit u ON u.id = l.unit_id JOIN course c ON c.id = u.course_id
         WHERE c.household_id=? AND l.student_id IS NOT NULL AND l.status IN ('planned','in_progress')
           AND NOT EXISTS (SELECT 1 FROM schedule_block b WHERE b.lesson_id = l.id AND b.deleted_at IS NULL)
         ORDER BY u.position, l.position",
    )
    .bind(household_id)
    .fetch_all(pool)
    .await?;
    let assignments: Vec<(String, String, String, Option<String>, String, String)> = sqlx::query_as(
        "SELECT a.id, a.title, a.student_id, a.due_date, c.id, c.title FROM assignment a
         JOIN course c ON c.id = a.course_id
         WHERE c.household_id=? AND a.status IN ('todo','in_progress')
           AND NOT EXISTS (SELECT 1 FROM schedule_block b WHERE b.assignment_id = a.id AND b.deleted_at IS NULL)
         ORDER BY a.due_date, a.title",
    )
    .bind(household_id)
    .fetch_all(pool)
    .await?;
    let mut out: Vec<TrayItem> = lessons
        .into_iter()
        .map(|(id, title, student_id, mins, course_id, course_title)| TrayItem {
            kind: "lesson".into(),
            id,
            title,
            student_id,
            course_id,
            course_title,
            minutes: mins.unwrap_or(30),
            carried_from: None,
        })
        .collect();
    let today = crate::time::format_date(today);
    out.extend(assignments.into_iter().map(|(id, title, student_id, due, course_id, course_title)| TrayItem {
        kind: "assignment".into(),
        id,
        title,
        student_id,
        course_id,
        course_title,
        minutes: 45,
        carried_from: due.filter(|d| d.as_str() < today.as_str()),
    }));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::blocks::{NewBlock, create};
    use crate::scheduler::testkit::week;
    use crate::time::parse_date;

    #[tokio::test]
    async fn lists_items_without_blocks() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let hid = w.actor.household_id.clone();
        let x = |sql: &'static str| sqlx::query(sql);
        x("INSERT INTO course (id,household_id,title,grading_scheme,created_at,updated_at) VALUES ('m5',?,'Math 5','points','x','x')")
            .bind(&hid)
            .execute(&pool)
            .await
            .unwrap();
        x("INSERT INTO unit (id,course_id,position,title) VALUES ('u','m5',1,'U')").execute(&pool).await.unwrap();
        x("INSERT INTO lesson (id,unit_id,student_id,position,title,est_minutes,created_at,updated_at) VALUES ('l1','u',?,1,'Fractions review',40,'x','x')")
            .bind(&w.eli)
            .execute(&pool)
            .await
            .unwrap();
        x("INSERT INTO assignment (id,course_id,student_id,title,answer_mode,grading_mode,due_date,created_at,updated_at) VALUES ('a1','m5',?,'Section 4.2','answer','parent','2026-11-10','x','x')")
            .bind(&w.eli)
            .execute(&pool)
            .await
            .unwrap();
        x("INSERT INTO assignment (id,course_id,student_id,title,answer_mode,grading_mode,due_date,created_at,updated_at) VALUES ('a2','m5',?,'Section 4.3','answer','parent','2026-11-13','x','x')")
            .bind(&w.eli)
            .execute(&pool)
            .await
            .unwrap();
        create(
            &pool,
            &w.actor,
            NewBlock {
                title: "Section 4.3".into(),
                category_id: w.cat_eli.clone(),
                start_at: "2026-11-13T15:00:00Z".into(),
                duration_min: 45,
                student_ids: vec![w.eli.clone()],
                assignment_id: Some("a2".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let tray = unscheduled(&pool, &hid, parse_date("2026-11-12").unwrap()).await.unwrap();
        let summary: Vec<_> = tray.iter().map(|t| (t.id.as_str(), t.minutes, t.carried_from.as_deref())).collect();
        assert_eq!(summary, vec![("l1", 40, None), ("a1", 45, Some("2026-11-10"))]);
    }

    /// ADR-170: a lesson whose only block was marked done and then deleted is unscheduled again,
    /// although the block is kept as a tombstone for its history.
    #[tokio::test]
    async fn a_deleted_done_block_frees_its_lesson() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let hid = w.actor.household_id.clone();
        let x = |sql: &'static str| sqlx::query(sql);
        x("INSERT INTO course (id,household_id,title,grading_scheme,created_at,updated_at) VALUES ('m5',?,'Math 5','points','x','x')")
            .bind(&hid)
            .execute(&pool)
            .await
            .unwrap();
        x("INSERT INTO unit (id,course_id,position,title) VALUES ('u','m5',1,'U')").execute(&pool).await.unwrap();
        x("INSERT INTO lesson (id,unit_id,student_id,position,title,est_minutes,created_at,updated_at) VALUES ('l1','u',?,1,'Fractions review',40,'x','x')")
            .bind(&w.eli)
            .execute(&pool)
            .await
            .unwrap();
        let b = create(
            &pool,
            &w.actor,
            NewBlock {
                title: "Fractions review".into(),
                category_id: w.cat_eli.clone(),
                start_at: "2026-11-10T15:00:00Z".into(),
                duration_min: 40,
                student_ids: vec![w.eli.clone()],
                lesson_id: Some("l1".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let today = parse_date("2026-11-12").unwrap();
        let ids =
            || async { unscheduled(&pool, &hid, today).await.unwrap().into_iter().map(|t| t.id).collect::<Vec<_>>() };
        assert!(ids().await.is_empty(), "scheduled");
        crate::scheduler::ops::set_status(&pool, &w.actor, &b.row.id, "2026-11-10T15:00:00Z", "done").await.unwrap();
        crate::scheduler::blocks::delete(&pool, &w.actor, &b.row.id).await.unwrap();
        let kept: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM schedule_block WHERE id=? AND deleted_at IS NOT NULL")
            .bind(&b.row.id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(kept, 1, "kept as a tombstone");
        assert_eq!(ids().await, vec!["l1".to_string()]);
    }
}
