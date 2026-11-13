//! Assignment lifecycle events for progress analytics (PROGRESS_ANALYTICS §2): when a student
//! opened an assignment, first started work, submitted it, and when it was graded or returned.
//! These are facts the app already sees; they never leave the household.

use crate::db::Pool;
use crate::{CoreResult, ids, time};

/// A lifecycle step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Opened,
    Started,
    Submitted,
    Graded,
    Returned,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Opened => "opened",
            Kind::Started => "started",
            Kind::Submitted => "submitted",
            Kind::Graded => "graded",
            Kind::Returned => "returned",
        }
    }
}

/// One recorded step.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub assignment_id: String,
    pub student_id: String,
    pub kind: String,
    pub at: String,
}

/// Record `kind` now. `opened` is kept at most once per assignment and student per day, and
/// `started` only once; the others are kept every time.
pub async fn record(pool: &Pool, assignment_id: &str, student_id: &str, kind: Kind) -> CoreResult<()> {
    let at = time::now_iso();
    let seen: i64 = match kind {
        Kind::Opened => {
            sqlx::query_scalar(
                "SELECT COUNT(*) FROM assignment_event WHERE assignment_id=? AND student_id=? AND kind='opened' AND substr(at,1,10)=substr(?,1,10)",
            )
            .bind(assignment_id)
            .bind(student_id)
            .bind(&at)
            .fetch_one(pool)
            .await?
        }
        Kind::Started => {
            sqlx::query_scalar("SELECT COUNT(*) FROM assignment_event WHERE assignment_id=? AND student_id=? AND kind='started'")
                .bind(assignment_id)
                .bind(student_id)
                .fetch_one(pool)
                .await?
        }
        _ => 0,
    };
    if seen > 0 {
        return Ok(());
    }
    sqlx::query("INSERT INTO assignment_event (id, assignment_id, student_id, kind, at) VALUES (?,?,?,?,?)")
        .bind(ids::new_id())
        .bind(assignment_id)
        .bind(student_id)
        .bind(kind.as_str())
        .bind(&at)
        .execute(pool)
        .await?;
    Ok(())
}

/// An assignment's events in time order.
pub async fn of_assignment(pool: &Pool, assignment_id: &str) -> CoreResult<Vec<Event>> {
    Ok(sqlx::query_as(
        "SELECT assignment_id, student_id, kind, at FROM assignment_event WHERE assignment_id=? ORDER BY at, rowid",
    )
    .bind(assignment_id)
    .fetch_all(pool)
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assignments::{self, AssignmentInput};
    use crate::auth::{Actor, Role};
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;
    use crate::{courses, grading, submissions};

    /// The S259 check: opened, started, submitted, returned and graded are recorded as they happen.
    #[tokio::test]
    async fn the_lifecycle_is_recorded() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let course = courses::create(
            &pool,
            &w.actor,
            courses::CourseInput {
                title: "Math 5".into(),
                grading_scheme: "points".into(),
                student_ids: vec![w.eli.clone()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let a = assignments::create(
            &pool,
            &w.actor,
            AssignmentInput {
                course_id: course.row.id.clone(),
                student_id: w.eli.clone(),
                title: "Section 4.2".into(),
                points_possible: Some(10.0),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let id = a.row.id.clone();
        let eli = Actor { role: Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        // A guardian looking at it is not the student opening it.
        let d = submissions::get_or_create_draft(&pool, &w.actor, &id).await.unwrap();
        assert!(of_assignment(&pool, &id).await.unwrap().is_empty());
        submissions::get_or_create_draft(&pool, &eli, &id).await.unwrap();
        submissions::get_or_create_draft(&pool, &eli, &id).await.unwrap(); // the same day: once
        let empty = submissions::DraftInput { id: d.submission.id.clone(), ..Default::default() };
        submissions::save_draft(&pool, &eli, empty).await.unwrap(); // no input yet
        for text in ["First line", "Second line"] {
            let s = submissions::DraftInput {
                id: d.submission.id.clone(),
                text_body: Some(text.into()),
                ..Default::default()
            };
            submissions::save_draft(&pool, &eli, s).await.unwrap();
        }
        submissions::submit(&pool, &eli, &d.submission.id).await.unwrap();
        submissions::return_for_revision(&pool, &w.actor, &d.submission.id, "Show your work").await.unwrap();
        submissions::submit(&pool, &eli, &d.submission.id).await.unwrap();
        let g = grading::store::GradeInput { assignment_id: id.clone(), score: Some(9.0), ..Default::default() };
        grading::store::set(&pool, &w.actor, g).await.unwrap();
        let kinds: Vec<String> = of_assignment(&pool, &id).await.unwrap().into_iter().map(|e| e.kind).collect();
        assert_eq!(kinds, ["opened", "started", "submitted", "returned", "submitted", "graded"]);
        assert!(of_assignment(&pool, &id).await.unwrap().iter().all(|e| e.student_id == w.eli));
    }
}
