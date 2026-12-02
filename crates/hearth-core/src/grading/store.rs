//! Grade storage (one grade per assignment per student) and the gradebook view of a course.

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::math::{Average, Entry, average};
use crate::assignments::{self, Assignment, ListFilter};
use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::time::now_iso;
use crate::{CoreError, CoreResult, audit, courses};

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Grade {
    pub id: String,
    pub assignment_id: String,
    pub student_id: String,
    pub score: Option<f64>,
    pub max_score: Option<f64>,
    pub mastery_level: Option<i64>,
    pub complete: Option<bool>,
    pub feedback: Option<String>,
    pub graded_by: Option<String>,
    pub graded_at: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GradeInput {
    pub assignment_id: String,
    pub score: Option<f64>,
    pub max_score: Option<f64>,
    pub mastery_level: Option<i64>,
    pub complete: Option<bool>,
    pub feedback: Option<String>,
}

impl GradeInput {
    fn is_blank(&self) -> bool {
        self.score.is_none() && self.mastery_level.is_none() && self.complete.is_none()
    }
}

pub async fn get(pool: &Pool, assignment_id: &str) -> CoreResult<Option<Grade>> {
    Ok(sqlx::query_as("SELECT * FROM grade WHERE assignment_id=?").bind(assignment_id).fetch_optional(pool).await?)
}

/// Set (or clear, when every value is blank) the grade of an assignment.
pub async fn set(pool: &Pool, actor: &Actor, g: GradeInput) -> CoreResult<Option<Grade>> {
    let a = assignments::get(pool, &actor.household_id, &g.assignment_id).await?;
    if g.score.is_some_and(|s| s < 0.0) || g.max_score.is_some_and(|m| m <= 0.0) {
        return Err(CoreError::invalid("score", "Scores cannot be negative"));
    }
    if g.mastery_level.is_some_and(|m| !(1..=4).contains(&m)) {
        return Err(CoreError::invalid("masteryLevel", "Mastery levels are 1 to 4"));
    }
    if g.is_blank() {
        sqlx::query("DELETE FROM grade WHERE assignment_id=?").bind(&a.row.id).execute(pool).await?;
        if a.row.status == "graded" {
            assignments::set_status(pool, &a.row.id, "submitted").await?;
        }
        audit::record(pool, Some(actor), "grade.clear", &a.row.id, json!({})).await?;
        return Ok(None);
    }
    let max = g.max_score.or(a.row.points_possible);
    // A correction keeps the grade's date (charts plot when it was graded) and is not a new grading.
    let first_grading = a.row.status != "graded";
    sqlx::query(
        "INSERT INTO grade (id,assignment_id,student_id,score,max_score,mastery_level,complete,feedback,graded_by,graded_at) VALUES (?,?,?,?,?,?,?,?,?,?)
         ON CONFLICT(assignment_id, student_id) DO UPDATE SET score=excluded.score, max_score=excluded.max_score,
           mastery_level=excluded.mastery_level, complete=excluded.complete, feedback=excluded.feedback,
           graded_by=excluded.graded_by, graded_at=COALESCE(grade.graded_at, excluded.graded_at)",
    )
    .bind(new_id())
    .bind(&a.row.id)
    .bind(&a.row.student_id)
    .bind(g.score)
    .bind(max)
    .bind(g.mastery_level)
    .bind(g.complete)
    .bind(&g.feedback)
    .bind(&actor.user_id)
    .bind(now_iso())
    .execute(pool)
    .await?;
    assignments::set_status(pool, &a.row.id, "graded").await?;
    sqlx::query("UPDATE submission SET status='graded', updated_at=? WHERE assignment_id=? AND status='submitted'")
        .bind(now_iso())
        .bind(&a.row.id)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "grade.set", &a.row.id, json!({ "score": g.score })).await?;
    if first_grading {
        assignments::events::record(pool, &a.row.id, &a.row.student_id, assignments::events::Kind::Graded).await?;
        let ev = json!({ "assignment_id": a.row.id, "student_id": a.row.student_id, "score": g.score, "max": max });
        crate::plugins::events::emit(pool, &actor.household_id, "assignment.graded", ev).await;
    }
    get(pool, &a.row.id).await
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GradebookRow {
    pub assignment: Assignment,
    pub grade: Option<Grade>,
    /// done | in_progress | todo | needs_grading
    pub chip: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gradebook {
    pub course: courses::Course,
    pub rows: Vec<GradebookRow>,
    pub average: Average,
}

fn chip(status: &str, graded: bool) -> &'static str {
    match (status, graded) {
        (_, true) | ("graded", _) => "done",
        ("submitted", _) => "needs_grading",
        ("in_progress" | "returned", _) => "in_progress",
        _ => "todo",
    }
}

pub async fn gradebook(pool: &Pool, household_id: &str, course_id: &str, student_id: &str) -> CoreResult<Gradebook> {
    let course = courses::find(pool, household_id, course_id).await?;
    let list = assignments::list(
        pool,
        household_id,
        &ListFilter { student_id: Some(student_id.into()), course_id: Some(course_id.into()), ..Default::default() },
    )
    .await?;
    let mut rows = Vec::new();
    let mut entries = Vec::new();
    for a in list {
        let grade = get(pool, &a.row.id).await?;
        entries.push(Entry {
            category: a.row.category.clone(),
            score: grade.as_ref().and_then(|g| g.score),
            max: grade.as_ref().and_then(|g| g.max_score).or(a.row.points_possible),
            mastery: grade.as_ref().and_then(|g| g.mastery_level),
            complete: grade.as_ref().and_then(|g| g.complete),
        });
        let c = chip(&a.row.status, grade.is_some()).to_string();
        rows.push(GradebookRow { assignment: a, grade, chip: c });
    }
    let avg = average(&course.row.grading_scheme, &course.weights, &entries);
    Ok(Gradebook { course, rows, average: avg })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::assignments::AssignmentInput;
    use crate::courses::CourseInput;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    #[tokio::test]
    async fn set_grade_and_gradebook_average() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let c = courses::create(
            &pool,
            &w.actor,
            CourseInput {
                title: "Math 5".into(),
                grading_scheme: "weighted".into(),
                weights: BTreeMap::from([("Test".into(), 40.0), ("Practice".into(), 60.0)]),
                student_ids: vec![w.eli.clone()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let mk = |t: &str, cat: &str, pts: f64| AssignmentInput {
            course_id: c.row.id.clone(),
            student_id: w.eli.clone(),
            title: t.into(),
            category: Some(cat.into()),
            points_possible: Some(pts),
            ..Default::default()
        };
        let t1 = assignments::create(&pool, &w.actor, mk("Chapter 4 test", "Test", 50.0)).await.unwrap();
        let p1 = assignments::create(&pool, &w.actor, mk("4.3", "Practice", 10.0)).await.unwrap();
        set(&pool, &w.actor, GradeInput { assignment_id: t1.row.id.clone(), score: Some(45.0), ..Default::default() })
            .await
            .unwrap();
        let gb = gradebook(&pool, &w.actor.household_id, &c.row.id, &w.eli).await.unwrap();
        assert_eq!(gb.average.display, "90% A-");
        assert_eq!(gb.rows.iter().map(|r| r.chip.as_str()).collect::<Vec<_>>(), vec!["done", "todo"]);
        set(&pool, &w.actor, GradeInput { assignment_id: p1.row.id.clone(), score: Some(10.0), ..Default::default() })
            .await
            .unwrap();
        let gb = gradebook(&pool, &w.actor.household_id, &c.row.id, &w.eli).await.unwrap();
        assert_eq!(gb.average.percent, Some(96.0));
        // Clearing a score removes the grade (blank, not zero).
        set(&pool, &w.actor, GradeInput { assignment_id: p1.row.id.clone(), ..Default::default() }).await.unwrap();
        let gb = gradebook(&pool, &w.actor.household_id, &c.row.id, &w.eli).await.unwrap();
        assert_eq!(gb.average.display, "90% A-");
        assert!(
            set(
                &pool,
                &w.actor,
                GradeInput { assignment_id: p1.row.id.clone(), mastery_level: Some(5), ..Default::default() }
            )
            .await
            .is_err()
        );
        // Correcting a grade keeps its date and is not a second grading.
        let first = get(&pool, &t1.row.id).await.unwrap().unwrap().graded_at;
        sqlx::query("UPDATE grade SET graded_at='2026-10-01T12:00:00Z' WHERE assignment_id=?")
            .bind(&t1.row.id)
            .execute(&pool)
            .await
            .unwrap();
        set(&pool, &w.actor, GradeInput { assignment_id: t1.row.id.clone(), score: Some(47.0), ..Default::default() })
            .await
            .unwrap();
        let g = get(&pool, &t1.row.id).await.unwrap().unwrap();
        assert!(first.is_some());
        assert_eq!((g.score, g.graded_at.as_deref()), (Some(47.0), Some("2026-10-01T12:00:00Z")));
        let (graded,): (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM assignment_event WHERE assignment_id=? AND kind='graded'")
                .bind(&t1.row.id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(graded, 1);
    }
}
