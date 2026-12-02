//! Assignments (manual or generated from a textbook) and their per-problem items.

pub mod events;
pub mod work_time;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::time::{now_iso, parse_date};
use crate::{CoreError, CoreResult, audit, courses};

pub const ANSWER_MODES: [&str; 8] = ["none", "answer", "answer_photo", "photo", "typed", "audio", "checkoff", "upload"];
pub const GRADING_MODES: [&str; 3] = ["auto", "parent", "self"];
pub const STATUSES: [&str; 5] = ["todo", "in_progress", "submitted", "graded", "returned"];

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AssignmentRow {
    pub id: String,
    pub course_id: String,
    pub student_id: String,
    pub lesson_id: Option<String>,
    pub template_key: Option<String>,
    pub structure_node_id: Option<String>,
    pub title: String,
    pub steps_json: String,
    pub range_json: Option<String>,
    pub answer_mode: String,
    pub grading_mode: String,
    pub category: Option<String>,
    pub points_possible: Option<f64>,
    pub due_date: Option<String>,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
    /// The reusable rubric attached to it (S330, `grading::rubrics`), if any. Only `rubric.save`
    /// and `rubric.attach` set it; `update` never clears it.
    #[sqlx(default)]
    pub rubric_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub assignment_id: String,
    pub position: i64,
    pub label: String,
    pub answer_mode: String,
    pub points: Option<f64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Assignment {
    #[serde(flatten)]
    pub row: AssignmentRow,
    pub steps: Value,
    pub items: Vec<Item>,
    pub course_title: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ItemInput {
    pub label: String,
    pub answer_mode: Option<String>,
    pub points: Option<f64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssignmentInput {
    pub course_id: String,
    pub student_id: String,
    pub lesson_id: Option<String>,
    pub template_key: Option<String>,
    pub structure_node_id: Option<String>,
    pub title: String,
    #[serde(default)]
    pub steps: Vec<Value>,
    pub range: Option<Value>,
    pub answer_mode: Option<String>,
    pub grading_mode: Option<String>,
    pub category: Option<String>,
    pub points_possible: Option<f64>,
    pub due_date: Option<String>,
    #[serde(default)]
    pub items: Vec<ItemInput>,
}

fn validate(a: &AssignmentInput) -> CoreResult<(String, String)> {
    if a.title.trim().is_empty() {
        return Err(CoreError::invalid("title", "Title is required"));
    }
    let answer = a.answer_mode.clone().unwrap_or_else(|| "none".into());
    let grading = a.grading_mode.clone().unwrap_or_else(|| "parent".into());
    if !ANSWER_MODES.contains(&answer.as_str()) {
        return Err(CoreError::invalid("answerMode", "Unknown answer mode"));
    }
    if !GRADING_MODES.contains(&grading.as_str()) {
        return Err(CoreError::invalid("gradingMode", "Unknown grading mode"));
    }
    if let Some(d) = &a.due_date {
        parse_date(d)?;
    }
    if a.points_possible.is_some_and(|p| p < 0.0) {
        return Err(CoreError::invalid("pointsPossible", "Points cannot be negative"));
    }
    Ok((answer, grading))
}

async fn write_items(pool: &Pool, assignment_id: &str, default_mode: &str, items: &[ItemInput]) -> CoreResult<()> {
    sqlx::query("DELETE FROM assignment_item WHERE assignment_id=?").bind(assignment_id).execute(pool).await?;
    for (i, it) in items.iter().enumerate() {
        let mode = it.answer_mode.clone().unwrap_or_else(|| default_mode.to_string());
        if !ANSWER_MODES.contains(&mode.as_str()) {
            return Err(CoreError::invalid("items", "Unknown answer mode"));
        }
        sqlx::query(
            "INSERT INTO assignment_item (id,assignment_id,position,label,answer_mode,points) VALUES (?,?,?,?,?,?)",
        )
        .bind(new_id())
        .bind(assignment_id)
        .bind(i as i64 + 1)
        .bind(it.label.trim())
        .bind(mode)
        .bind(it.points)
        .execute(pool)
        .await?;
    }
    Ok(())
}

/// What `insert` checks before writing: the fields (title, answer and grading modes, due date,
/// points), and that the course and student are the household's own. Returns the answer and
/// grading modes it would store. Drafts are checked with this when proposed, so a draft the inbox
/// shows passes the same checks when accepted (ADR-106).
pub async fn check(pool: &Pool, actor: &Actor, a: &AssignmentInput) -> CoreResult<(String, String)> {
    let modes = validate(a)?;
    courses::find(pool, &actor.household_id, &a.course_id).await?;
    crate::students::get_in(pool, actor, &a.student_id).await?;
    Ok(modes)
}

/// Insert without audit (generators audit the batch).
pub async fn insert(pool: &Pool, actor: &Actor, a: &AssignmentInput) -> CoreResult<Assignment> {
    let (answer, grading) = check(pool, actor, a).await?;
    let id = new_id();
    let now = now_iso();
    sqlx::query(
        "INSERT INTO assignment (id,course_id,student_id,lesson_id,template_key,structure_node_id,title,steps_json,range_json,answer_mode,grading_mode,category,points_possible,due_date,created_at,updated_at)
         VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
    )
    .bind(&id)
    .bind(&a.course_id)
    .bind(&a.student_id)
    .bind(&a.lesson_id)
    .bind(&a.template_key)
    .bind(&a.structure_node_id)
    .bind(a.title.trim())
    .bind(json!(a.steps).to_string())
    .bind(a.range.as_ref().map(|r| r.to_string()))
    .bind(&answer)
    .bind(&grading)
    .bind(&a.category)
    .bind(a.points_possible)
    .bind(&a.due_date)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await?;
    write_items(pool, &id, &answer, &a.items).await?;
    let ev = json!({ "assignment_id": id, "student_id": a.student_id, "course_id": a.course_id, "due": a.due_date });
    crate::plugins::events::emit(pool, &actor.household_id, "assignment.created", ev).await;
    get(pool, &actor.household_id, &id).await
}

pub async fn create(pool: &Pool, actor: &Actor, a: AssignmentInput) -> CoreResult<Assignment> {
    let out = insert(pool, actor, &a).await?;
    audit::record(pool, Some(actor), "assignment.create", &out.row.id, json!({ "title": out.row.title })).await?;
    Ok(out)
}

pub async fn update(pool: &Pool, actor: &Actor, id: &str, a: AssignmentInput) -> CoreResult<Assignment> {
    get(pool, &actor.household_id, id).await?;
    let (answer, grading) = validate(&a)?;
    courses::find(pool, &actor.household_id, &a.course_id).await?;
    crate::students::get_in(pool, actor, &a.student_id).await?;
    sqlx::query(
        "UPDATE assignment SET course_id=?, student_id=?, lesson_id=?, title=?, steps_json=?, range_json=?, answer_mode=?, grading_mode=?, category=?, points_possible=?, due_date=?, updated_at=? WHERE id=?",
    )
    .bind(&a.course_id)
    .bind(&a.student_id)
    .bind(&a.lesson_id)
    .bind(a.title.trim())
    .bind(json!(a.steps).to_string())
    .bind(a.range.as_ref().map(|r| r.to_string()))
    .bind(&answer)
    .bind(&grading)
    .bind(&a.category)
    .bind(a.points_possible)
    .bind(&a.due_date)
    .bind(now_iso())
    .bind(id)
    .execute(pool)
    .await?;
    write_items(pool, id, &answer, &a.items).await?;
    audit::record(pool, Some(actor), "assignment.update", id, json!({})).await?;
    get(pool, &actor.household_id, id).await
}

pub async fn set_status(pool: &Pool, id: &str, status: &str) -> CoreResult<()> {
    if !STATUSES.contains(&status) {
        return Err(CoreError::invalid("status", "Unknown status"));
    }
    sqlx::query("UPDATE assignment SET status=?, updated_at=? WHERE id=?")
        .bind(status)
        .bind(now_iso())
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn delete(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<()> {
    get(pool, &actor.household_id, id).await?;
    let has_work: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM submission WHERE assignment_id=? AND status!='draft'")
        .bind(id)
        .fetch_one(pool)
        .await?;
    if has_work > 0 {
        return Err(CoreError::Conflict("This assignment has turned-in work; it cannot be deleted".into()));
    }
    sqlx::query("UPDATE schedule_block SET assignment_id=NULL WHERE assignment_id=?").bind(id).execute(pool).await?;
    for sql in [
        "DELETE FROM submission_answer WHERE submission_id IN (SELECT id FROM submission WHERE assignment_id=?)",
        "DELETE FROM submission WHERE assignment_id=?",
        "DELETE FROM grade WHERE assignment_id=?",
        "DELETE FROM assignment WHERE id=?",
    ] {
        sqlx::query(sql).bind(id).execute(pool).await?;
    }
    audit::record(pool, Some(actor), "assignment.delete", id, json!({})).await
}

pub async fn get(pool: &Pool, household_id: &str, id: &str) -> CoreResult<Assignment> {
    let (row, course_title): (AssignmentRow, String) = {
        let row: AssignmentRow = sqlx::query_as(
            "SELECT a.* FROM assignment a JOIN course c ON c.id=a.course_id WHERE a.id=? AND c.household_id=?",
        )
        .bind(id)
        .bind(household_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("assignment"))?;
        let t: String =
            sqlx::query_scalar("SELECT title FROM course WHERE id=?").bind(&row.course_id).fetch_one(pool).await?;
        (row, t)
    };
    let items = sqlx::query_as("SELECT * FROM assignment_item WHERE assignment_id=? ORDER BY position")
        .bind(id)
        .fetch_all(pool)
        .await?;
    let steps = serde_json::from_str(&row.steps_json).unwrap_or(Value::Array(vec![]));
    Ok(Assignment { row, steps, items, course_title })
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListFilter {
    pub student_id: Option<String>,
    pub course_id: Option<String>,
    /// Inclusive due-date window (YYYY-MM-DD).
    pub due_from: Option<String>,
    pub due_to: Option<String>,
}

pub async fn list(pool: &Pool, household_id: &str, f: &ListFilter) -> CoreResult<Vec<Assignment>> {
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT a.id FROM assignment a JOIN course c ON c.id=a.course_id
         WHERE c.household_id=?1
           AND (?2 IS NULL OR a.student_id=?2)
           AND (?3 IS NULL OR a.course_id=?3)
           AND (?4 IS NULL OR a.due_date >= ?4)
           AND (?5 IS NULL OR a.due_date <= ?5)
         ORDER BY a.due_date IS NULL, a.due_date, a.created_at",
    )
    .bind(household_id)
    .bind(&f.student_id)
    .bind(&f.course_id)
    .bind(&f.due_from)
    .bind(&f.due_to)
    .fetch_all(pool)
    .await?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        out.push(get(pool, household_id, &id).await?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::courses::{CourseInput, create as create_course};
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    /// `check` is exactly what `insert` checks, and writes nothing.
    #[tokio::test]
    async fn check_is_inserts_check_and_writes_nothing() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let c = create_course(
            &pool,
            &w.actor,
            CourseInput { title: "Math 5".into(), grading_scheme: "points".into(), ..Default::default() },
        )
        .await
        .unwrap();
        let ok = AssignmentInput {
            course_id: c.row.id.clone(),
            student_id: w.eli.clone(),
            title: "Review 1.1".into(),
            answer_mode: Some("checkoff".into()),
            due_date: Some("2026-11-16".into()),
            ..Default::default()
        };
        assert_eq!(check(&pool, &w.actor, &ok).await.unwrap(), ("checkoff".into(), "parent".into()));
        let bad = |f: &dyn Fn(&mut AssignmentInput)| {
            let mut a = ok.clone();
            f(&mut a);
            a
        };
        for (a, field) in [
            (bad(&|a| a.title = "  ".into()), "title"),
            (bad(&|a| a.grading_mode = Some("ai".into())), "gradingMode"),
            (bad(&|a| a.answer_mode = Some("essay".into())), "answerMode"),
        ] {
            let e = check(&pool, &w.actor, &a).await.unwrap_err();
            assert!(matches!(&e, CoreError::Invalid { field: f, .. } if f == field), "{e:?}");
            assert!(insert(&pool, &w.actor, &a).await.is_err(), "insert refuses it too");
        }
        let e = check(&pool, &w.actor, &bad(&|a| a.course_id = "nope".into())).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        let e = check(&pool, &w.actor, &bad(&|a| a.student_id = "nope".into())).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM assignment").fetch_one(&pool).await.unwrap();
        assert_eq!(n, 0);
    }

    #[tokio::test]
    async fn crud_items_and_due_window() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let c = create_course(
            &pool,
            &w.actor,
            CourseInput { title: "Math 5".into(), grading_scheme: "points".into(), ..Default::default() },
        )
        .await
        .unwrap();
        let mk = |t: &str, due: &str| AssignmentInput {
            course_id: c.row.id.clone(),
            student_id: w.eli.clone(),
            title: t.into(),
            answer_mode: Some("answer".into()),
            category: Some("Practice".into()),
            points_possible: Some(6.0),
            due_date: Some(due.into()),
            items: (1..=6).map(|n| ItemInput { label: format!("4.3.{n}"), ..Default::default() }).collect(),
            ..Default::default()
        };
        let a = create(&pool, &w.actor, mk("Section 4.3", "2026-11-12")).await.unwrap();
        assert_eq!(a.items.len(), 6);
        assert_eq!(a.items[5].label, "4.3.6");
        assert_eq!(a.items[0].answer_mode, "answer");
        create(&pool, &w.actor, mk("Section 4.4", "2026-11-20")).await.unwrap();
        let f = ListFilter {
            student_id: Some(w.eli.clone()),
            due_from: Some("2026-11-09".into()),
            due_to: Some("2026-11-13".into()),
            ..Default::default()
        };
        let week_list = list(&pool, &w.actor.household_id, &f).await.unwrap();
        assert_eq!(week_list.len(), 1);
        let none = ListFilter { student_id: Some(w.june.clone()), ..Default::default() };
        assert!(list(&pool, &w.actor.household_id, &none).await.unwrap().is_empty());
        let mut changed = mk("Section 4.3 (fixed)", "2026-11-13");
        changed.items.truncate(3);
        let u = update(&pool, &w.actor, &a.row.id, changed).await.unwrap();
        assert_eq!((u.items.len(), u.row.title.as_str()), (3, "Section 4.3 (fixed)"));
        assert!(
            create(&pool, &w.actor, AssignmentInput { grading_mode: Some("vibes".into()), ..mk("x", "2026-11-12") })
                .await
                .is_err()
        );
        delete(&pool, &w.actor, &a.row.id).await.unwrap();
        assert!(get(&pool, &w.actor.household_id, &a.row.id).await.is_err());
    }
}
