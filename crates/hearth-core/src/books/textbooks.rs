//! The textbook shelf: which textbook each student uses for which course, its companions,
//! status, pace and position in a series. Finishing a book promotes the next queued one.

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{Book, BookInput, create as create_book, get as get_book};
use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::time::{now_iso, parse_date};
use crate::{CoreError, CoreResult, audit, courses, students};

pub const STATUSES: [&str; 3] = ["in_use", "finished", "queued"];

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TextbookRow {
    pub id: String,
    pub book_id: String,
    pub student_id: String,
    pub course_id: Option<String>,
    pub series: Option<String>,
    pub series_position: Option<i64>,
    pub status: String,
    pub started_on: Option<String>,
    pub finished_on: Option<String>,
    pub pace_units_per_week: i64,
    pub companions_json: String,
    pub structure_pack_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Textbook {
    #[serde(flatten)]
    pub row: TextbookRow,
    pub book: Book,
    pub companions: Vec<String>,
    pub course_title: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextbookInput {
    /// An existing book, or `book` to create one.
    pub book_id: Option<String>,
    pub book: Option<BookInput>,
    pub student_id: String,
    pub course_id: Option<String>,
    pub series: Option<String>,
    pub series_position: Option<i64>,
    pub status: Option<String>,
    pub started_on: Option<String>,
    pub finished_on: Option<String>,
    pub pace_units_per_week: Option<i64>,
    #[serde(default)]
    pub companions: Vec<String>,
}

fn check_status(s: &str) -> CoreResult<()> {
    if STATUSES.contains(&s) { Ok(()) } else { Err(CoreError::invalid("status", "Unknown status")) }
}

fn check_pace(p: i64) -> CoreResult<()> {
    if (1..=14).contains(&p) { Ok(()) } else { Err(CoreError::invalid("pace", "Pace is 1 to 14 units a week")) }
}

pub async fn add(pool: &Pool, actor: &Actor, t: TextbookInput) -> CoreResult<Textbook> {
    students::get_in(pool, actor, &t.student_id).await?;
    if let Some(c) = &t.course_id {
        courses::find(pool, &actor.household_id, c).await?;
    }
    let book_id = match (&t.book_id, t.book.clone()) {
        (Some(id), _) => get_book(pool, &actor.household_id, id).await?.id,
        (None, Some(mut b)) => {
            b.kind = "textbook".into();
            create_book(pool, actor, b).await?.id
        }
        (None, None) => return Err(CoreError::invalid("bookId", "Pick or add the book")),
    };
    let status = t.status.clone().unwrap_or_else(|| "in_use".into());
    check_status(&status)?;
    let pace = t.pace_units_per_week.unwrap_or(4);
    check_pace(pace)?;
    for d in [&t.started_on, &t.finished_on].into_iter().flatten() {
        parse_date(d)?;
    }
    let id = new_id();
    let now = now_iso();
    sqlx::query(
        "INSERT INTO textbook (id,book_id,student_id,course_id,series,series_position,status,started_on,finished_on,pace_units_per_week,companions_json,created_at,updated_at)
         VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)",
    )
    .bind(&id)
    .bind(&book_id)
    .bind(&t.student_id)
    .bind(&t.course_id)
    .bind(&t.series)
    .bind(t.series_position)
    .bind(&status)
    .bind(&t.started_on)
    .bind(&t.finished_on)
    .bind(pace)
    .bind(json!(t.companions).to_string())
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await?;
    if status == "in_use"
        && let Some(c) = &t.course_id
    {
        sqlx::query("UPDATE course SET textbook_id=? WHERE id=?").bind(&id).bind(c).execute(pool).await?;
    }
    audit::record(pool, Some(actor), "textbook.add", &id, json!({})).await?;
    get(pool, actor, &id).await
}

pub async fn get(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<Textbook> {
    let row: TextbookRow = sqlx::query_as(
        "SELECT t.* FROM textbook t JOIN student s ON s.id=t.student_id WHERE t.id=? AND s.household_id=?",
    )
    .bind(id)
    .bind(&actor.household_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| CoreError::not_found("textbook"))?;
    actor.require_student_scope(&row.student_id)?;
    let book = get_book(pool, &actor.household_id, &row.book_id).await?;
    let course_title = match &row.course_id {
        Some(c) => sqlx::query_scalar("SELECT title FROM course WHERE id=?").bind(c).fetch_optional(pool).await?,
        None => None,
    };
    let companions = serde_json::from_str(&row.companions_json).unwrap_or_default();
    Ok(Textbook { row, book, companions, course_title })
}

/// Textbooks, optionally for one student: in use first, then queued, then finished.
pub async fn list(pool: &Pool, actor: &Actor, student_id: Option<&str>) -> CoreResult<Vec<Textbook>> {
    if let Some(s) = student_id {
        actor.require_student_scope(s)?;
    }
    // A student only ever sees their own shelf, even without a filter.
    let student_id = if actor.is_student() { actor.student_id.as_deref() } else { student_id };
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT t.id FROM textbook t JOIN student s ON s.id=t.student_id
         WHERE s.household_id=?1 AND (?2 IS NULL OR t.student_id=?2)
         ORDER BY CASE t.status WHEN 'in_use' THEN 0 WHEN 'queued' THEN 1 ELSE 2 END, s.birthdate, t.series, t.series_position, t.created_at",
    )
    .bind(&actor.household_id)
    .bind(student_id)
    .fetch_all(pool)
    .await?;
    let mut out = Vec::new();
    for id in ids {
        out.push(get(pool, actor, &id).await?);
    }
    Ok(out)
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextbookPatch {
    pub course_id: Option<Option<String>>,
    pub series: Option<Option<String>>,
    pub series_position: Option<Option<i64>>,
    pub pace_units_per_week: Option<i64>,
    pub companions: Option<Vec<String>>,
    pub started_on: Option<Option<String>>,
}

pub async fn update(pool: &Pool, actor: &Actor, id: &str, p: TextbookPatch) -> CoreResult<Textbook> {
    let mut t = get(pool, actor, id).await?.row;
    if let Some(c) = p.course_id {
        if let Some(cid) = &c {
            courses::find(pool, &actor.household_id, cid).await?;
        }
        t.course_id = c;
    }
    if let Some(s) = p.series {
        t.series = s;
    }
    if let Some(s) = p.series_position {
        t.series_position = s;
    }
    if let Some(pace) = p.pace_units_per_week {
        check_pace(pace)?;
        t.pace_units_per_week = pace;
    }
    if let Some(c) = p.companions {
        t.companions_json = json!(c).to_string();
    }
    if let Some(s) = p.started_on {
        t.started_on = s;
    }
    sqlx::query("UPDATE textbook SET course_id=?, series=?, series_position=?, pace_units_per_week=?, companions_json=?, started_on=?, updated_at=? WHERE id=?")
        .bind(&t.course_id)
        .bind(&t.series)
        .bind(t.series_position)
        .bind(t.pace_units_per_week)
        .bind(&t.companions_json)
        .bind(&t.started_on)
        .bind(now_iso())
        .bind(id)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "textbook.update", id, json!({})).await?;
    get(pool, actor, id).await
}

/// Change status. Finishing a book promotes the next queued book in the same series for the
/// same student (taking over the course). Returns the updated book and any promoted one.
pub async fn set_status(
    pool: &Pool,
    actor: &Actor,
    id: &str,
    status: &str,
    on: &str,
) -> CoreResult<(Textbook, Option<Textbook>)> {
    check_status(status)?;
    parse_date(on)?;
    let t = get(pool, actor, id).await?.row;
    let (started, finished) = match status {
        "in_use" => (t.started_on.clone().or(Some(on.to_string())), None),
        "finished" => (t.started_on.clone(), Some(on.to_string())),
        _ => (t.started_on.clone(), None),
    };
    sqlx::query("UPDATE textbook SET status=?, started_on=?, finished_on=?, updated_at=? WHERE id=?")
        .bind(status)
        .bind(&started)
        .bind(&finished)
        .bind(now_iso())
        .bind(id)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "textbook.setStatus", id, json!({ "status": status })).await?;
    let mut promoted = None;
    if status == "finished"
        && let Some(series) = &t.series
    {
        let next: Option<String> = sqlx::query_scalar(
            "SELECT id FROM textbook WHERE student_id=? AND series=? AND status='queued' AND id!=?
             ORDER BY COALESCE(series_position, 1e9), created_at LIMIT 1",
        )
        .bind(&t.student_id)
        .bind(series)
        .bind(id)
        .fetch_optional(pool)
        .await?;
        if let Some(n) = next {
            sqlx::query("UPDATE textbook SET status='in_use', started_on=?, course_id=COALESCE(course_id, ?), updated_at=? WHERE id=?")
                .bind(on)
                .bind(&t.course_id)
                .bind(now_iso())
                .bind(&n)
                .execute(pool)
                .await?;
            if let Some(c) = &t.course_id {
                sqlx::query("UPDATE course SET textbook_id=? WHERE id=?").bind(&n).bind(c).execute(pool).await?;
            }
            audit::record(pool, Some(actor), "textbook.promote", &n, json!({ "after": id })).await?;
            promoted = Some(get(pool, actor, &n).await?);
        }
    }
    Ok((get(pool, actor, id).await?, promoted))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    #[tokio::test]
    async fn finishing_1b_promotes_1c() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let math1 = courses::create(
            &pool,
            &w.actor,
            courses::CourseInput { title: "Math 1".into(), grading_scheme: "mastery4".into(), ..Default::default() },
        )
        .await
        .unwrap();
        let mk = |title: &str, pos: i64, status: &str, course: Option<String>| TextbookInput {
            book: Some(BookInput {
                title: title.into(),
                publisher: Some("Art of Problem Solving".into()),
                kind: "textbook".into(),
                ..Default::default()
            }),
            student_id: w.june.clone(),
            course_id: course,
            series: Some("Beast Academy 1".into()),
            series_position: Some(pos),
            status: Some(status.into()),
            companions: vec!["Guide and Practice in one book".into()],
            ..Default::default()
        };
        add(&pool, &w.actor, mk("Beast Academy 1A", 1, "finished", None)).await.unwrap();
        let b1 = add(&pool, &w.actor, mk("Beast Academy 1B", 2, "in_use", Some(math1.row.id.clone()))).await.unwrap();
        add(&pool, &w.actor, mk("Beast Academy 1D", 4, "queued", None)).await.unwrap();
        add(&pool, &w.actor, mk("Beast Academy 1C", 3, "queued", None)).await.unwrap();
        assert_eq!(b1.book.kind, "textbook");
        assert_eq!(b1.course_title.as_deref(), Some("Math 1"));
        let (done, promoted) = set_status(&pool, &w.actor, &b1.row.id, "finished", "2026-11-20").await.unwrap();
        assert_eq!(done.row.finished_on.as_deref(), Some("2026-11-20"));
        let p = promoted.unwrap();
        assert_eq!(p.book.title, "Beast Academy 1C");
        assert_eq!((p.row.status.as_str(), p.row.course_id.as_deref()), ("in_use", Some(math1.row.id.as_str())));
        let course = courses::find(&pool, &w.actor.household_id, &math1.row.id).await.unwrap();
        assert_eq!(course.row.textbook_id.as_deref(), Some(p.row.id.as_str()));
        let shelf = list(&pool, &w.actor, Some(&w.june)).await.unwrap();
        let statuses: Vec<_> = shelf.iter().map(|t| (t.book.title.as_str(), t.row.status.as_str())).collect();
        assert_eq!(statuses[0], ("Beast Academy 1C", "in_use"));
        // A student sees only their own shelf, even without a filter.
        let eli = crate::auth::Actor {
            user_id: "u".into(),
            role: crate::auth::Role::Student,
            household_id: w.actor.household_id.clone(),
            student_id: Some(w.eli.clone()),
        };
        assert!(list(&pool, &eli, None).await.unwrap().is_empty());
        assert!(matches!(list(&pool, &eli, Some(&w.june)).await, Err(crate::error::CoreError::Forbidden(_))));
        let june = crate::auth::Actor { student_id: Some(w.june.clone()), ..eli };
        assert_eq!(list(&pool, &june, None).await.unwrap().len(), 4);
        assert!(
            update(&pool, &w.actor, &p.row.id, TextbookPatch { pace_units_per_week: Some(99), ..Default::default() })
                .await
                .is_err()
        );
    }
}
