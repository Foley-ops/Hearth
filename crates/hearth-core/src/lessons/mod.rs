//! Units and lessons. Lessons move planned → in_progress → done, with skipped as a terminal
//! alternative (a guardian can always move a lesson back to planned).

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::time::now_iso;
use crate::{CoreError, CoreResult, audit, courses};

pub const STATUSES: [&str; 4] = ["planned", "in_progress", "done", "skipped"];

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Unit {
    pub id: String,
    pub course_id: String,
    pub position: i64,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Lesson {
    pub id: String,
    pub unit_id: String,
    pub student_id: Option<String>,
    pub position: i64,
    pub title: String,
    pub objectives: Option<String>,
    pub est_minutes: Option<i64>,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
}

/// A lesson with its course, for boards and lists.
#[derive(Debug, Clone, Serialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LessonView {
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub lesson: Lesson,
    pub course_id: String,
    pub course_title: String,
    pub unit_title: String,
}

pub async fn create_unit(pool: &Pool, actor: &Actor, course_id: &str, title: &str) -> CoreResult<Unit> {
    courses::get(pool, &actor.household_id, course_id).await?;
    if title.trim().is_empty() {
        return Err(CoreError::invalid("title", "Title is required"));
    }
    let pos: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(position), 0) + 1 FROM unit WHERE course_id=?")
        .bind(course_id)
        .fetch_one(pool)
        .await?;
    let id = new_id();
    sqlx::query("INSERT INTO unit (id,course_id,position,title) VALUES (?,?,?,?)")
        .bind(&id)
        .bind(course_id)
        .bind(pos)
        .bind(title.trim())
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "unit.create", &id, json!({})).await?;
    get_unit(pool, &actor.household_id, &id).await
}

pub async fn get_unit(pool: &Pool, household_id: &str, id: &str) -> CoreResult<Unit> {
    sqlx::query_as("SELECT u.* FROM unit u JOIN course c ON c.id=u.course_id WHERE u.id=? AND c.household_id=?")
        .bind(id)
        .bind(household_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("unit"))
}

pub async fn list_units(pool: &Pool, household_id: &str, course_id: &str) -> CoreResult<Vec<Unit>> {
    courses::get(pool, household_id, course_id).await?;
    Ok(sqlx::query_as("SELECT * FROM unit WHERE course_id=? ORDER BY position").bind(course_id).fetch_all(pool).await?)
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LessonInput {
    pub unit_id: String,
    pub title: String,
    pub student_id: Option<String>,
    pub objectives: Option<String>,
    pub est_minutes: Option<i64>,
}

pub async fn create(pool: &Pool, actor: &Actor, l: LessonInput) -> CoreResult<Lesson> {
    get_unit(pool, &actor.household_id, &l.unit_id).await?;
    if l.title.trim().is_empty() {
        return Err(CoreError::invalid("title", "Title is required"));
    }
    if let Some(s) = &l.student_id {
        crate::students::get_in(pool, actor, s).await?;
    }
    let pos: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(position), 0) + 1 FROM lesson WHERE unit_id=?")
        .bind(&l.unit_id)
        .fetch_one(pool)
        .await?;
    let id = new_id();
    let now = now_iso();
    sqlx::query(
        "INSERT INTO lesson (id,unit_id,student_id,position,title,objectives,est_minutes,created_at,updated_at) VALUES (?,?,?,?,?,?,?,?,?)",
    )
    .bind(&id)
    .bind(&l.unit_id)
    .bind(&l.student_id)
    .bind(pos)
    .bind(l.title.trim())
    .bind(&l.objectives)
    .bind(l.est_minutes)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await?;
    audit::record(pool, Some(actor), "lesson.create", &id, json!({})).await?;
    get(pool, &actor.household_id, &id).await
}

pub async fn get(pool: &Pool, household_id: &str, id: &str) -> CoreResult<Lesson> {
    sqlx::query_as(
        "SELECT l.* FROM lesson l JOIN unit u ON u.id=l.unit_id JOIN course c ON c.id=u.course_id WHERE l.id=? AND c.household_id=?",
    )
    .bind(id)
    .bind(household_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| CoreError::not_found("lesson"))
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LessonPatch {
    pub title: Option<String>,
    pub objectives: Option<Option<String>>,
    pub est_minutes: Option<Option<i64>>,
    pub student_id: Option<Option<String>>,
    pub position: Option<i64>,
    pub unit_id: Option<String>,
}

pub async fn update(pool: &Pool, actor: &Actor, id: &str, p: LessonPatch) -> CoreResult<Lesson> {
    let mut l = get(pool, &actor.household_id, id).await?;
    if let Some(t) = p.title {
        if t.trim().is_empty() {
            return Err(CoreError::invalid("title", "Title is required"));
        }
        l.title = t.trim().to_string();
    }
    if let Some(o) = p.objectives {
        l.objectives = o;
    }
    if let Some(m) = p.est_minutes {
        l.est_minutes = m;
    }
    if let Some(s) = p.student_id {
        if let Some(sid) = &s {
            crate::students::get_in(pool, actor, sid).await?;
        }
        l.student_id = s;
    }
    if let Some(u) = p.unit_id {
        get_unit(pool, &actor.household_id, &u).await?;
        l.unit_id = u;
    }
    if let Some(pos) = p.position {
        l.position = pos;
    }
    sqlx::query("UPDATE lesson SET unit_id=?, student_id=?, position=?, title=?, objectives=?, est_minutes=?, updated_at=? WHERE id=?")
        .bind(&l.unit_id)
        .bind(&l.student_id)
        .bind(l.position)
        .bind(&l.title)
        .bind(&l.objectives)
        .bind(l.est_minutes)
        .bind(now_iso())
        .bind(id)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "lesson.update", id, json!({})).await?;
    get(pool, &actor.household_id, id).await
}

/// Allowed transitions. `skipped` is terminal except that any lesson can return to planned.
pub fn can_transition(from: &str, to: &str) -> bool {
    match (from, to) {
        (a, b) if a == b => true,
        (_, "planned") => true,
        ("planned", "in_progress" | "done" | "skipped") => true,
        ("in_progress", "done" | "skipped") => true,
        _ => false,
    }
}

pub async fn set_status(pool: &Pool, actor: &Actor, id: &str, status: &str) -> CoreResult<Lesson> {
    if !STATUSES.contains(&status) {
        return Err(CoreError::invalid("status", "Unknown status"));
    }
    let l = get(pool, &actor.household_id, id).await?;
    if !can_transition(&l.status, status) {
        return Err(CoreError::invalid("status", format!("A {} lesson cannot become {status}", l.status)));
    }
    sqlx::query("UPDATE lesson SET status=?, updated_at=? WHERE id=?")
        .bind(status)
        .bind(now_iso())
        .bind(id)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "lesson.setStatus", id, json!({ "status": status })).await?;
    get(pool, &actor.household_id, id).await
}

const VIEW_SQL: &str = "SELECT l.*, c.id AS course_id, c.title AS course_title, u.title AS unit_title FROM lesson l
     JOIN unit u ON u.id=l.unit_id JOIN course c ON c.id=u.course_id WHERE c.household_id=?";

/// Lessons of a household, filtered by student and/or course, in course order.
pub async fn list(
    pool: &Pool,
    household_id: &str,
    student_id: Option<&str>,
    course_id: Option<&str>,
) -> CoreResult<Vec<LessonView>> {
    let mut sql = VIEW_SQL.to_string();
    if student_id.is_some() {
        sql.push_str(" AND l.student_id=?");
    }
    if course_id.is_some() {
        sql.push_str(" AND c.id=?");
    }
    sql.push_str(" ORDER BY c.title, u.position, l.position");
    let mut q = sqlx::query_as::<_, LessonView>(sqlx::AssertSqlSafe(sql)).bind(household_id);
    if let Some(s) = student_id {
        q = q.bind(s);
    }
    if let Some(c) = course_id {
        q = q.bind(c);
    }
    Ok(q.fetch_all(pool).await?)
}

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Board {
    pub todo: Vec<LessonView>,
    pub in_progress: Vec<LessonView>,
    pub done: Vec<LessonView>,
}

/// To do / In progress / Done columns for a student (skipped lessons are left off).
pub async fn board(pool: &Pool, household_id: &str, student_id: &str, course_id: Option<&str>) -> CoreResult<Board> {
    let mut b = Board::default();
    for l in list(pool, household_id, Some(student_id), course_id).await? {
        match l.lesson.status.as_str() {
            "planned" => b.todo.push(l),
            "in_progress" => b.in_progress.push(l),
            "done" => b.done.push(l),
            _ => {}
        }
    }
    Ok(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::courses::{CourseInput, create as create_course};
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    #[tokio::test]
    async fn crud_ordering_transitions_and_board() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let c = create_course(
            &pool,
            &w.actor,
            CourseInput {
                title: "Math 5".into(),
                grading_scheme: "points".into(),
                student_ids: vec![w.eli.clone()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let u1 = create_unit(&pool, &w.actor, &c.row.id, "Ratios").await.unwrap();
        let u2 = create_unit(&pool, &w.actor, &c.row.id, "Percents").await.unwrap();
        assert_eq!((u1.position, u2.position), (1, 2));
        let mk = |t: &str, u: &str| LessonInput {
            unit_id: u.into(),
            title: t.into(),
            student_id: Some(w.eli.clone()),
            est_minutes: Some(40),
            ..Default::default()
        };
        let a = create(&pool, &w.actor, mk("4.1", &u1.id)).await.unwrap();
        let b = create(&pool, &w.actor, mk("4.2", &u1.id)).await.unwrap();
        let p = create(&pool, &w.actor, mk("5.1", &u2.id)).await.unwrap();
        assert_eq!((a.position, b.position), (1, 2));
        set_status(&pool, &w.actor, &a.id, "done").await.unwrap();
        set_status(&pool, &w.actor, &b.id, "in_progress").await.unwrap();
        set_status(&pool, &w.actor, &p.id, "skipped").await.unwrap();
        assert!(set_status(&pool, &w.actor, &p.id, "done").await.is_err(), "skipped is terminal");
        assert!(set_status(&pool, &w.actor, &a.id, "in_progress").await.is_err());
        set_status(&pool, &w.actor, &p.id, "planned").await.unwrap();
        let board = board(&pool, &w.actor.household_id, &w.eli, None).await.unwrap();
        let titles = |v: &Vec<LessonView>| v.iter().map(|l| l.lesson.title.clone()).collect::<Vec<_>>();
        assert_eq!(
            (titles(&board.todo), titles(&board.in_progress), titles(&board.done)),
            (vec!["5.1".to_string()], vec!["4.2".to_string()], vec!["4.1".to_string()])
        );
        let moved =
            update(&pool, &w.actor, &b.id, LessonPatch { position: Some(0), ..Default::default() }).await.unwrap();
        assert_eq!(moved.position, 0);
        let order: Vec<_> = list(&pool, &w.actor.household_id, None, Some(&c.row.id))
            .await
            .unwrap()
            .into_iter()
            .map(|l| l.lesson.title)
            .collect();
        assert_eq!(order, vec!["4.2", "4.1", "5.1"]);
    }
}
