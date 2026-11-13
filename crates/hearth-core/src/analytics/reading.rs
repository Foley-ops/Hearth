//! Reading metrics A1–A3 (PROGRESS_ANALYTICS §3).
//!
//! - A1 days to finish each book (finished − started + 1; abandoned books excluded; read-together
//!   books marked), with a rolling median of the last 5;
//! - A2 reading pace: chapters (or pages, when no chapters are logged) per week for 12 weeks;
//! - A3 reading minutes per week, independent and read-together stacked.

use std::collections::BTreeMap;

use chrono::{Duration, NaiveDate};
use serde::Serialize;

use super::{stats, week_start};
use crate::CoreResult;
use crate::db::Pool;

/// One book a student started.
#[derive(Debug, Clone, PartialEq)]
pub struct Book {
    pub entry_id: String,
    pub title: String,
    pub started_on: NaiveDate,
    pub finished_on: Option<NaiveDate>,
    /// `reading`, `finished` or `abandoned`.
    pub status: String,
    pub read_together: bool,
    /// Marked harder or longer than usual (never flagged as a long book).
    pub harder: bool,
}

/// One logged reading session.
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub on: NaiveDate,
    pub minutes: Option<i64>,
    pub pages: Option<i64>,
    pub chapters: Option<i64>,
    pub read_together: bool,
}

/// A1: one finished book.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FinishedBook {
    pub entry_id: String,
    pub title: String,
    pub finished_on: NaiveDate,
    pub days: i64,
    pub read_together: bool,
    /// Median days of this book and the four finished before it.
    pub rolling_median: f64,
}

/// A1: days to finish each book, in the order they were finished.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DaysToFinish {
    pub books: Vec<FinishedBook>,
    /// Median days over every finished book (all time).
    pub median: Option<f64>,
}

pub const ROLLING: usize = 5;

/// A1 over all finished books; `from` limits which books are shown (the rolling median still
/// counts earlier books).
pub fn days_to_finish(books: &[Book], from: Option<NaiveDate>) -> DaysToFinish {
    let mut done: Vec<&Book> = books.iter().filter(|b| b.status == "finished" && b.finished_on.is_some()).collect();
    done.sort_by_key(|b| (b.finished_on, b.started_on, b.entry_id.clone()));
    let days: Vec<f64> =
        done.iter().map(|b| ((b.finished_on.unwrap() - b.started_on).num_days() + 1).max(1) as f64).collect();
    let rolling = stats::rolling_median(&days, ROLLING);
    let shown = done
        .iter()
        .zip(days.iter().zip(rolling))
        .filter(|(b, _)| from.is_none_or(|f| b.finished_on.unwrap() >= f))
        .map(|(b, (d, r))| FinishedBook {
            entry_id: b.entry_id.clone(),
            title: b.title.clone(),
            finished_on: b.finished_on.unwrap(),
            days: *d as i64,
            read_together: b.read_together,
            rolling_median: r,
        })
        .collect();
    DaysToFinish { books: shown, median: stats::median(&days) }
}

/// A2: a week's amount.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeekValue {
    pub week_start: NaiveDate,
    pub value: f64,
}

/// A2: reading pace per week.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pace {
    /// `chapters` when every session that logged an amount logged chapters, otherwise `pages`.
    pub unit: String,
    pub weeks: Vec<WeekValue>,
    /// The average of the last 4 whole weeks (the current week is not over).
    pub recent: f64,
}

/// Whole weeks the "lately" figure averages.
pub const RECENT_WEEKS: usize = 4;

pub const PACE_WEEKS: i64 = 12;

/// The `n` Monday-start weeks ending with the week containing `today`, oldest first.
pub fn weeks_ending(today: NaiveDate, n: i64) -> Vec<NaiveDate> {
    let last = week_start(today);
    (0..n).rev().map(|i| last - Duration::weeks(i)).collect()
}

/// A2: chapters (or pages) per week for the `weeks` weeks ending this week.
pub fn pace(sessions: &[Session], today: NaiveDate, weeks: i64) -> Pace {
    let ws = weeks_ending(today, weeks);
    let first = ws[0];
    let inside: Vec<&Session> = sessions.iter().filter(|s| s.on >= first && s.on <= today).collect();
    // Mixing units would add chapters to pages: use chapters only when every session that logged an
    // amount logged chapters.
    let logged: Vec<&&Session> =
        inside.iter().filter(|s| s.chapters.unwrap_or(0) > 0 || s.pages.unwrap_or(0) > 0).collect();
    let chapters = !logged.is_empty() && logged.iter().all(|s| s.chapters.unwrap_or(0) > 0);
    let mut by: BTreeMap<NaiveDate, i64> = ws.iter().map(|w| (*w, 0)).collect();
    for s in inside {
        let v = if chapters { s.chapters } else { s.pages }.unwrap_or(0);
        *by.entry(week_start(s.on)).or_insert(0) += v;
    }
    let weeks: Vec<WeekValue> = by.into_iter().map(|(w, v)| WeekValue { week_start: w, value: v as f64 }).collect();
    let whole = &weeks[..weeks.len().saturating_sub(1)];
    let last4: Vec<f64> = whole[whole.len().saturating_sub(RECENT_WEEKS)..].iter().map(|w| w.value).collect();
    Pace { unit: if chapters { "chapters" } else { "pages" }.into(), recent: stats::mean(&last4).unwrap_or(0.0), weeks }
}

/// A3: one week's minutes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MinutesWeek {
    pub week_start: NaiveDate,
    pub independent: i64,
    pub together: i64,
}

/// A3: minutes per week from `from` to `to`, independent vs read-together.
pub fn minutes(sessions: &[Session], from: NaiveDate, to: NaiveDate) -> Vec<MinutesWeek> {
    let mut by: BTreeMap<NaiveDate, (i64, i64)> = BTreeMap::new();
    let mut w = week_start(from);
    while w <= to {
        by.insert(w, (0, 0));
        w += Duration::weeks(1);
    }
    for s in sessions.iter().filter(|s| s.on >= from && s.on <= to) {
        let e = by.entry(week_start(s.on)).or_insert((0, 0));
        if s.read_together {
            e.1 += s.minutes.unwrap_or(0);
        } else {
            e.0 += s.minutes.unwrap_or(0);
        }
    }
    by.into_iter().map(|(w, (i, t))| MinutesWeek { week_start: w, independent: i, together: t }).collect()
}

fn date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()
}

/// (entry id, title, started on, finished on, status, read together, harder)
type EntryRow = (String, String, String, Option<String>, String, bool, bool);
/// (on date, minutes, pages, chapters, read together)
type SessionRow = (String, Option<i64>, Option<i64>, Option<i64>, bool);

/// A student's books and sessions.
pub async fn load(pool: &Pool, student_id: &str) -> CoreResult<(Vec<Book>, Vec<Session>)> {
    let rows: Vec<EntryRow> = sqlx::query_as(
        "SELECT re.id, b.title, re.started_on, re.finished_on, re.status, re.read_together, re.harder
         FROM reading_entry re JOIN book b ON b.id = re.book_id WHERE re.student_id = ?",
    )
    .bind(student_id)
    .fetch_all(pool)
    .await?;
    let books = rows
        .into_iter()
        .filter_map(|(id, title, started, finished, status, together, harder)| {
            Some(Book {
                entry_id: id,
                title,
                started_on: date(&started)?,
                finished_on: finished.as_deref().and_then(date),
                status,
                read_together: together,
                harder,
            })
        })
        .collect();
    let rows: Vec<SessionRow> = sqlx::query_as(
        "SELECT rs.on_date, rs.minutes, rs.pages, rs.chapters, re.read_together
         FROM reading_session rs JOIN reading_entry re ON re.id = rs.reading_entry_id WHERE re.student_id = ?",
    )
    .bind(student_id)
    .fetch_all(pool)
    .await?;
    let sessions = rows
        .into_iter()
        .filter_map(|(on, minutes, pages, chapters, together)| {
            Some(Session { on: date(&on)?, minutes, pages, chapters, read_together: together })
        })
        .collect();
    Ok((books, sessions))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn book(id: &str, start: &str, finish: Option<&str>, status: &str, together: bool) -> Book {
        Book {
            entry_id: id.into(),
            title: format!("Book {id}"),
            started_on: d(start),
            finished_on: finish.map(d),
            status: status.into(),
            read_together: together,
            harder: false,
        }
    }

    fn session(on: &str, minutes: i64, pages: Option<i64>, chapters: Option<i64>, together: bool) -> Session {
        Session { on: d(on), minutes: Some(minutes), pages, chapters, read_together: together }
    }

    #[test]
    fn a1_days_to_finish_with_a_rolling_median() {
        let books = [
            book("c", "2026-09-10", Some("2026-09-19"), "finished", false), // 10 days
            book("a", "2026-08-20", Some("2026-08-24"), "finished", true),  // 5 days, read together
            book("x", "2026-08-01", Some("2026-08-30"), "abandoned", false), // excluded
            book("b", "2026-08-25", Some("2026-09-07"), "finished", false), // 14 days
            book("r", "2026-11-01", None, "reading", false),                // not finished
            book("d", "2026-09-20", Some("2026-10-19"), "finished", false), // 30 days
        ];
        let a1 = days_to_finish(&books, None);
        let rows: Vec<(&str, i64, bool, f64)> =
            a1.books.iter().map(|b| (b.entry_id.as_str(), b.days, b.read_together, b.rolling_median)).collect();
        // Order of finishing: a (5), b (14), c (10), d (30). Rolling medians: 5, 9.5, 10, 12.
        assert_eq!(rows, [("a", 5, true, 5.0), ("b", 14, false, 9.5), ("c", 10, false, 10.0), ("d", 30, false, 12.0)]);
        assert_eq!(a1.median, Some(12.0));
        // Showing only books finished from October keeps the earlier books in the rolling median.
        let later = days_to_finish(&books, Some(d("2026-10-01")));
        assert_eq!(later.books.len(), 1);
        assert_eq!(later.books[0].rolling_median, 12.0);
        assert_eq!(days_to_finish(&[], None), DaysToFinish { books: vec![], median: None });
    }

    #[test]
    fn a2_pace_in_chapters_or_pages() {
        let today = d("2026-11-12"); // Thursday; the week starts Monday 2026-11-09
        let s = [
            session("2026-11-10", 20, Some(15), Some(1), false),
            session("2026-11-11", 30, Some(25), Some(2), false),
            session("2026-11-03", 25, Some(20), None, false),
            session("2026-08-01", 30, Some(40), Some(3), false), // older than 12 weeks
        ];
        // Every session logged chapters: chapters.
        let p = pace(&s[..2], today, 12);
        assert_eq!(p.unit, "chapters");
        assert_eq!(p.weeks.len(), 12);
        assert_eq!(p.weeks[0].week_start, d("2026-08-24"));
        assert_eq!((p.weeks[11].week_start, p.weeks[11].value), (d("2026-11-09"), 3.0));
        assert_eq!(p.recent, 0.0, "the current week is not in the recent average");
        // One session logged only pages: pages throughout, never chapters added to pages.
        let p = pace(&s, today, 12);
        assert_eq!(p.unit, "pages");
        assert_eq!((p.weeks[10].value, p.weeks[11].value), (20.0, 40.0));
        // Last 4 whole weeks: Oct 12, 19, 26 (nothing) and Nov 2 (20 pages).
        assert_eq!(p.recent, 5.0);
    }

    #[test]
    fn a3_minutes_split_by_read_together() {
        let s = [
            session("2026-11-10", 20, None, None, false),
            session("2026-11-11", 30, None, None, true),
            session("2026-11-03", 25, None, None, false),
            session("2026-11-15", 10, None, None, true), // Sunday, same week
        ];
        let m = minutes(&s, d("2026-10-27"), d("2026-11-15"));
        assert_eq!(
            m,
            [
                MinutesWeek { week_start: d("2026-10-26"), independent: 0, together: 0 },
                MinutesWeek { week_start: d("2026-11-02"), independent: 25, together: 0 },
                MinutesWeek { week_start: d("2026-11-09"), independent: 20, together: 40 },
            ]
        );
    }

    #[tokio::test]
    async fn the_loader_reads_a_students_books_and_sessions() {
        use crate::books::{self, BookInput, reading};
        let pool = crate::db::open_in_memory().await.unwrap();
        let w = crate::scheduler::testkit::week(&pool).await;
        let b = books::create(
            &pool,
            &w.actor,
            BookInput { title: "Hatchet".into(), kind: "reading".into(), ..Default::default() },
        )
        .await
        .unwrap();
        let start = reading::StartInput {
            student_id: w.eli.clone(),
            book_id: b.id.clone(),
            started_on: "2026-11-01".into(),
            read_together: true,
        };
        let e = reading::start(&pool, &w.actor, start).await.unwrap();
        let s = reading::SessionInput {
            entry_id: e.id.clone(),
            on_date: "2026-11-02".into(),
            minutes: Some(20),
            pages: Some(12),
            chapters: None,
        };
        reading::log_session(&pool, &w.actor, s).await.unwrap();
        reading::finish(&pool, &w.actor, &e.id, "2026-11-05", None, None).await.unwrap();
        let (books, sessions) = load(&pool, &w.eli).await.unwrap();
        assert_eq!(books.len(), 1);
        assert_eq!(
            (books[0].title.as_str(), books[0].finished_on, books[0].read_together),
            ("Hatchet", Some(d("2026-11-05")), true)
        );
        assert_eq!(
            sessions,
            [Session { on: d("2026-11-02"), minutes: Some(20), pages: Some(12), chapters: None, read_together: true }]
        );
        assert_eq!(days_to_finish(&books, None).books[0].days, 5);
        assert!(load(&pool, &w.june).await.unwrap().0.is_empty(), "only that student's books");
    }
}
