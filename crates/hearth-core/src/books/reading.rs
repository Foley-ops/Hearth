//! Reading log: what each student reads, from start to finish, with sessions for pace.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{Book, get as get_book};
use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::time::{format_date, parse_date};
use crate::{CoreError, CoreResult, audit, students};

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReadingEntry {
    pub id: String,
    pub student_id: String,
    pub book_id: String,
    pub status: String,
    pub started_on: String,
    pub finished_on: Option<String>,
    pub rating: Option<i64>,
    pub notes: Option<String>,
    pub read_together: bool,
    /// Marked harder or longer than usual by an adult (never flagged as a long book).
    #[sqlx(default)]
    pub harder: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub reading_entry_id: String,
    pub on_date: String,
    pub minutes: Option<i64>,
    pub pages: Option<i64>,
    pub chapters: Option<i64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EntryView {
    #[serde(flatten)]
    pub entry: ReadingEntry,
    pub book: Book,
    pub minutes: i64,
    pub pages_read: i64,
    pub chapters_read: i64,
    pub days_to_finish: Option<i64>,
    pub sessions: Vec<Session>,
    pub checks: Vec<super::checks::Check>,
}

/// Load an entry the actor may touch (students: their own only).
pub async fn get_entry(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<ReadingEntry> {
    let e: ReadingEntry = sqlx::query_as(
        "SELECT r.* FROM reading_entry r JOIN student s ON s.id=r.student_id WHERE r.id=? AND s.household_id=?",
    )
    .bind(id)
    .bind(&actor.household_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| CoreError::not_found("reading entry"))?;
    actor.require_student_scope(&e.student_id)?;
    Ok(e)
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartInput {
    pub student_id: String,
    pub book_id: String,
    pub started_on: String,
    #[serde(default)]
    pub read_together: bool,
}

pub async fn start(pool: &Pool, actor: &Actor, s: StartInput) -> CoreResult<ReadingEntry> {
    actor.require_student_scope(&s.student_id)?;
    students::get_in(pool, actor, &s.student_id).await?;
    get_book(pool, &actor.household_id, &s.book_id).await?;
    parse_date(&s.started_on)?;
    let id = new_id();
    sqlx::query("INSERT INTO reading_entry (id,student_id,book_id,status,started_on,read_together) VALUES (?,?,?,'reading',?,?)")
        .bind(&id)
        .bind(&s.student_id)
        .bind(&s.book_id)
        .bind(&s.started_on)
        .bind(s.read_together)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "reading.start", &id, json!({})).await?;
    get_entry(pool, actor, &id).await
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInput {
    pub entry_id: String,
    pub on_date: String,
    pub minutes: Option<i64>,
    pub pages: Option<i64>,
    pub chapters: Option<i64>,
}

pub async fn log_session(pool: &Pool, actor: &Actor, s: SessionInput) -> CoreResult<Session> {
    let e = get_entry(pool, actor, &s.entry_id).await?;
    parse_date(&s.on_date)?;
    if [s.minutes, s.pages, s.chapters].iter().all(Option::is_none) {
        return Err(CoreError::invalid("minutes", "Log minutes, pages or chapters"));
    }
    if [s.minutes, s.pages, s.chapters].iter().flatten().any(|v| *v < 0) {
        return Err(CoreError::invalid("minutes", "Numbers cannot be negative"));
    }
    let id = new_id();
    sqlx::query(
        "INSERT INTO reading_session (id,reading_entry_id,on_date,minutes,pages,chapters) VALUES (?,?,?,?,?,?)",
    )
    .bind(&id)
    .bind(&e.id)
    .bind(&s.on_date)
    .bind(s.minutes)
    .bind(s.pages)
    .bind(s.chapters)
    .execute(pool)
    .await?;
    let ev = json!({ "entry_id": e.id, "student_id": e.student_id, "minutes": s.minutes, "pages": s.pages, "chapters": s.chapters });
    crate::plugins::events::emit(pool, &actor.household_id, "reading.session_logged", ev).await;
    audit::record(pool, Some(actor), "reading.logSession", &e.id, json!({ "minutes": s.minutes })).await?;
    Ok(sqlx::query_as("SELECT * FROM reading_session WHERE id=?").bind(&id).fetch_one(pool).await?)
}

pub async fn finish(
    pool: &Pool,
    actor: &Actor,
    id: &str,
    on: &str,
    rating: Option<i64>,
    notes: Option<String>,
) -> CoreResult<ReadingEntry> {
    let e = get_entry(pool, actor, id).await?;
    if parse_date(on)? < parse_date(&e.started_on)? {
        return Err(CoreError::invalid("finishedOn", "A book can't be finished before it was started"));
    }
    if rating.is_some_and(|r| !(1..=5).contains(&r)) {
        return Err(CoreError::invalid("rating", "Rating is 1 to 5"));
    }
    sqlx::query("UPDATE reading_entry SET status='finished', finished_on=?, rating=COALESCE(?, rating), notes=COALESCE(?, notes) WHERE id=?")
        .bind(on)
        .bind(rating)
        .bind(notes)
        .bind(id)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "reading.finish", id, json!({})).await?;
    let days = (parse_date(on)? - parse_date(&e.started_on)?).num_days() + 1;
    let ev = json!({ "entry_id": e.id, "student_id": e.student_id, "days": days });
    crate::plugins::events::emit(pool, &actor.household_id, "reading.finished", ev).await;
    get_entry(pool, actor, id).await
}

/// An adult marks a book as harder or longer than usual (PROGRESS_ANALYTICS §4, "Long book").
pub async fn set_harder(pool: &Pool, actor: &Actor, id: &str, harder: bool) -> CoreResult<ReadingEntry> {
    actor.require_adult()?;
    get_entry(pool, actor, id).await?;
    sqlx::query("UPDATE reading_entry SET harder=? WHERE id=?").bind(harder).bind(id).execute(pool).await?;
    audit::record(pool, Some(actor), "reading.setHarder", id, json!({ "harder": harder })).await?;
    get_entry(pool, actor, id).await
}

pub async fn abandon(pool: &Pool, actor: &Actor, id: &str, on: &str) -> CoreResult<ReadingEntry> {
    get_entry(pool, actor, id).await?;
    parse_date(on)?;
    sqlx::query("UPDATE reading_entry SET status='abandoned', finished_on=? WHERE id=?")
        .bind(on)
        .bind(id)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "reading.abandon", id, json!({})).await?;
    get_entry(pool, actor, id).await
}

fn days_between(a: &str, b: &str) -> Option<i64> {
    Some((parse_date(b).ok()? - parse_date(a).ok()?).num_days() + 1)
}

/// A student's reading log, newest first.
pub async fn list(pool: &Pool, actor: &Actor, student_id: &str) -> CoreResult<Vec<EntryView>> {
    actor.require_student_scope(student_id)?;
    students::get_in(pool, actor, student_id).await?;
    let entries: Vec<ReadingEntry> = sqlx::query_as(
        "SELECT * FROM reading_entry WHERE student_id=? ORDER BY status='reading' DESC, started_on DESC",
    )
    .bind(student_id)
    .fetch_all(pool)
    .await?;
    let mut out = Vec::new();
    for entry in entries {
        let sessions: Vec<Session> =
            sqlx::query_as("SELECT * FROM reading_session WHERE reading_entry_id=? ORDER BY on_date")
                .bind(&entry.id)
                .fetch_all(pool)
                .await?;
        let sum = |f: fn(&Session) -> Option<i64>| sessions.iter().filter_map(f).sum::<i64>();
        out.push(EntryView {
            book: get_book(pool, &actor.household_id, &entry.book_id).await?,
            minutes: sum(|s| s.minutes),
            pages_read: sum(|s| s.pages),
            chapters_read: sum(|s| s.chapters),
            days_to_finish: (entry.status == "finished")
                .then(|| entry.finished_on.as_deref().and_then(|f| days_between(&entry.started_on, f)))
                .flatten(),
            sessions,
            checks: sqlx::query_as("SELECT * FROM comprehension_check WHERE reading_entry_id=? ORDER BY rowid")
                .bind(&entry.id)
                .fetch_all(pool)
                .await?,
            entry,
        });
    }
    Ok(out)
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReadingStats {
    pub books_finished: i64,
    pub pages_per_week: f64,
    pub avg_days_per_book: Option<f64>,
    pub last_finished: Option<String>,
}

/// Stats for `[from, to]` (usually the current term): books finished, pages per week over the
/// span, and the average days a finished book took.
pub async fn stats(
    pool: &Pool,
    actor: &Actor,
    student_id: &str,
    from: NaiveDate,
    to: NaiveDate,
) -> CoreResult<ReadingStats> {
    let log = list(pool, actor, student_id).await?;
    let (f, t) = (format_date(from), format_date(to));
    let finished: Vec<&EntryView> = log
        .iter()
        .filter(|e| {
            e.entry.status == "finished"
                && e.entry.finished_on.as_deref().is_some_and(|d| d >= f.as_str() && d <= t.as_str())
        })
        .collect();
    let pages: i64 =
        log.iter().flat_map(|e| &e.sessions).filter(|s| s.on_date >= f && s.on_date <= t).filter_map(|s| s.pages).sum();
    let weeks = (((to - from).num_days() + 1) as f64 / 7.0).max(1.0);
    let days: Vec<i64> = finished.iter().filter_map(|e| e.days_to_finish).collect();
    let last = finished.iter().max_by_key(|e| e.entry.finished_on.clone()).map(|e| e.book.title.clone());
    Ok(ReadingStats {
        books_finished: finished.len() as i64,
        pages_per_week: (pages as f64 / weeks * 10.0).round() / 10.0,
        avg_days_per_book: (!days.is_empty()).then(|| days.iter().sum::<i64>() as f64 / days.len() as f64),
        last_finished: last,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::books::{BookInput, create};
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    #[tokio::test]
    async fn start_log_finish_abandon_and_stats() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let mk = |t: &str| BookInput { title: t.into(), kind: "reading".into(), ..Default::default() };
        let ti = create(&pool, &w.actor, mk("Treasure Island")).await.unwrap();
        let bk = create(&pool, &w.actor, mk("The Wind in the Willows")).await.unwrap();
        let e = start(
            &pool,
            &w.actor,
            StartInput {
                student_id: w.eli.clone(),
                book_id: ti.id.clone(),
                started_on: "2026-11-01".into(),
                read_together: false,
            },
        )
        .await
        .unwrap();
        for (d, p) in [("2026-11-02", 20), ("2026-11-03", 25), ("2026-11-09", 30)] {
            log_session(
                &pool,
                &w.actor,
                SessionInput {
                    entry_id: e.id.clone(),
                    on_date: d.into(),
                    minutes: Some(20),
                    pages: Some(p),
                    chapters: Some(1),
                },
            )
            .await
            .unwrap();
        }
        assert!(
            log_session(
                &pool,
                &w.actor,
                SessionInput { entry_id: e.id.clone(), on_date: "2026-11-09".into(), ..Default::default() }
            )
            .await
            .is_err()
        );
        assert!(finish(&pool, &w.actor, &e.id, "2026-10-01", None, None).await.is_err());
        finish(&pool, &w.actor, &e.id, "2026-11-10", Some(5), None).await.unwrap();
        let e2 = start(
            &pool,
            &w.actor,
            StartInput {
                student_id: w.eli.clone(),
                book_id: bk.id.clone(),
                started_on: "2026-11-11".into(),
                read_together: true,
            },
        )
        .await
        .unwrap();
        abandon(&pool, &w.actor, &e2.id, "2026-11-12").await.unwrap();
        let log = list(&pool, &w.actor, &w.eli).await.unwrap();
        let ti_view = log.iter().find(|v| v.book.title == "Treasure Island").unwrap();
        assert_eq!((ti_view.pages_read, ti_view.minutes, ti_view.days_to_finish), (75, 60, Some(10)));
        let st = stats(&pool, &w.actor, &w.eli, parse_date("2026-11-01").unwrap(), parse_date("2026-11-14").unwrap())
            .await
            .unwrap();
        assert_eq!(st.books_finished, 1);
        assert_eq!(st.pages_per_week, 37.5);
        assert_eq!(st.avg_days_per_book, Some(10.0));
        assert_eq!(st.last_finished.as_deref(), Some("Treasure Island"));
    }
}
