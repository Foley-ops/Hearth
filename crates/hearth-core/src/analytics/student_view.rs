//! The student's own progress view (PROGRESS_ANALYTICS §6): growth, never alarms. Shown only when a
//! guardian turns it on for that student. It has:
//! - a shelf of the books finished this term (or this school year when there is no term);
//! - the current reading streak in days;
//! - personal bests: the fastest book and the longest book;
//! - progress through each textbook, and how many sections were done this week;
//! - a "getting faster" note when the student's own section times trend down;
//! - per-course trend arrows (up, steady, down), only if the guardian turned that on.
//!
//! It never shows red flags, comparisons with siblings or percentiles. Younger-student mode shows
//! only the shelf and a sticker-style count.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use super::stats::{self, Direction};
use super::{Range, grades, reading, textbooks, week_start};
use crate::auth::Actor;
use crate::db::Pool;
use crate::{CoreError, CoreResult, household, settings, terms, time};

/// What a guardian turned on for a student (Settings → Students).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Options {
    /// The student can open their progress page.
    pub enabled: bool,
    /// Per-course trend arrows on that page.
    pub show_grades: bool,
    /// The younger-student page: only the shelf and a sticker count.
    pub younger: bool,
}

fn key(household_id: &str, student_id: &str) -> String {
    format!("progress.studentView:{household_id}:{student_id}")
}

pub async fn options(pool: &Pool, household_id: &str, student_id: &str) -> CoreResult<Options> {
    Ok(settings::get::<Options>(pool, &key(household_id, student_id)).await?.unwrap_or_default())
}

/// Guardians set a student's options.
pub async fn set_options(pool: &Pool, actor: &Actor, student_id: &str, o: &Options) -> CoreResult<Options> {
    actor.require_guardian()?;
    crate::students::get_in(pool, actor, student_id).await?;
    settings::set(pool, &key(&actor.household_id, student_id), o).await?;
    crate::audit::record(
        pool,
        Some(actor),
        "progress.studentOptions",
        student_id,
        serde_json::to_value(o).unwrap_or_default(),
    )
    .await?;
    Ok(o.clone())
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShelfBook {
    pub title: String,
    pub finished_on: NaiveDate,
    pub days: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextbookProgress {
    pub title: String,
    pub done: i64,
    pub total: i64,
    pub done_this_week: i64,
    /// The student's own section times are trending down.
    pub getting_faster: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseTrend {
    pub title: String,
    pub direction: Direction,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StudentView {
    pub enabled: bool,
    pub younger: bool,
    pub shelf: Vec<ShelfBook>,
    /// Books finished this term (the younger page's sticker count).
    pub stickers: usize,
    /// The book being read now, if any.
    pub reading_now: Option<String>,
    pub streak_days: i64,
    pub fastest_book: Option<ShelfBook>,
    pub longest_book: Option<ShelfBook>,
    pub textbooks: Vec<TextbookProgress>,
    /// Empty unless the guardian turned grade arrows on.
    pub courses: Vec<CourseTrend>,
}

impl StudentView {
    fn off() -> Self {
        StudentView {
            enabled: false,
            younger: false,
            shelf: vec![],
            stickers: 0,
            reading_now: None,
            streak_days: 0,
            fastest_book: None,
            longest_book: None,
            textbooks: vec![],
            courses: vec![],
        }
    }
}

/// Days in a row with reading up to today (or up to yesterday, so today's reading can still come).
pub fn streak(days_read: &[NaiveDate], today: NaiveDate) -> i64 {
    let set: std::collections::BTreeSet<NaiveDate> = days_read.iter().copied().collect();
    let mut d = if set.contains(&today) { today } else { today - Duration::days(1) };
    let mut n = 0;
    while set.contains(&d) {
        n += 1;
        d -= Duration::days(1);
    }
    n
}

/// "Getting faster": the Theil–Sen trend of the student's own done-section minutes is down.
pub fn getting_faster(book: &textbooks::Book) -> bool {
    let m = textbooks::done_minutes(book);
    let pts: Vec<(f64, f64)> = m.iter().enumerate().map(|(i, v)| (i as f64, *v)).collect();
    stats::theil_sen(&pts, 6, 1).is_some_and(|t| t.direction() == Direction::Down)
}

/// The student's view. A student sees only their own; adults may preview any of the household's.
pub async fn view(pool: &Pool, actor: &Actor, student_id: &str, now: DateTime<Utc>) -> CoreResult<StudentView> {
    actor.require_student_scope(student_id)?;
    crate::students::get_in(pool, actor, student_id).await.map_err(|_| CoreError::not_found("student"))?;
    let o = options(pool, &actor.household_id, student_id).await?;
    if !o.enabled && actor.is_student() {
        return Ok(StudentView::off());
    }
    let tz = household::get(pool, &actor.household_id).await?.tz();
    let today = time::local_date(now, tz);
    let term = terms::list(pool, &actor.household_id).await?.into_iter().find_map(|t| {
        let a = NaiveDate::parse_from_str(&t.term.start_date, "%Y-%m-%d").ok()?;
        let b = NaiveDate::parse_from_str(&t.term.end_date, "%Y-%m-%d").ok()?;
        (a <= today && today <= b).then_some((a, b))
    });
    // This term, or this school year when there is no term.
    let from = match term {
        Some((start, _)) => start,
        None => Range::Year.bounds(today, None).0,
    };

    let (books, sessions) = reading::load(pool, student_id).await?;
    let a1 = reading::days_to_finish(&books, None);
    let shelf_book =
        |b: &reading::FinishedBook| ShelfBook { title: b.title.clone(), finished_on: b.finished_on, days: b.days };
    let shelf: Vec<ShelfBook> = a1.books.iter().filter(|b| b.finished_on >= from).map(shelf_book).collect();
    let stickers = shelf.len();
    if o.younger && actor.is_student() {
        return Ok(StudentView { enabled: true, younger: true, shelf, stickers, ..StudentView::off() });
    }
    let fastest_book = a1.books.iter().min_by_key(|b| (b.days, b.finished_on)).map(shelf_book);
    let longest_book = a1.books.iter().max_by_key(|b| (b.days, std::cmp::Reverse(b.finished_on))).map(shelf_book);
    let days_read: Vec<NaiveDate> = sessions.iter().map(|s| s.on).collect();
    let reading_now =
        books.iter().filter(|b| b.status == "reading").max_by_key(|b| b.started_on).map(|b| b.title.clone());

    let tbs: Vec<String> =
        sqlx::query_scalar("SELECT id FROM textbook WHERE student_id=? AND status='in_use' ORDER BY created_at")
            .bind(student_id)
            .fetch_all(pool)
            .await?;
    let mut tprog = Vec::new();
    for id in tbs {
        let b = textbooks::load(pool, &id, tz).await?;
        let week = week_start(today);
        tprog.push(TextbookProgress {
            title: b.title.clone(),
            done: b.sections.iter().filter(|s| s.done).count() as i64,
            total: b.sections.len() as i64,
            done_this_week: b.sections.iter().filter(|s| s.done_on.is_some_and(|d| d >= week)).count() as i64,
            getting_faster: getting_faster(&b),
        });
    }

    let mut courses = Vec::new();
    if o.show_grades || !actor.is_student() {
        let (items, _) = grades::load(pool, student_id, tz).await?;
        let mut ids: Vec<String> = items.iter().filter(|i| i.on >= from).map(|i| i.course_id.clone()).collect();
        ids.sort();
        ids.dedup();
        for id in ids {
            let c =
                grades::course_grades(&id, &items.iter().filter(|i| i.on >= from).cloned().collect::<Vec<_>>(), None);
            let pts: Vec<(f64, f64)> = c.items.iter().enumerate().map(|(i, g)| (i as f64, g.percent)).collect();
            if let Some(t) = stats::theil_sen(&pts, 6, 1) {
                let title: Option<String> =
                    sqlx::query_scalar("SELECT title FROM course WHERE id=?").bind(&id).fetch_optional(pool).await?;
                courses.push(CourseTrend { title: title.unwrap_or(id), direction: t.direction() });
            }
        }
        if actor.is_student() && !o.show_grades {
            courses.clear();
        }
    }
    Ok(StudentView {
        enabled: o.enabled,
        younger: o.younger,
        shelf,
        stickers,
        reading_now,
        streak_days: streak(&days_read, today),
        fastest_book,
        longest_book,
        textbooks: tprog,
        courses,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Role;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn streaks_count_back_from_today_or_yesterday() {
        let days = [d("2026-11-09"), d("2026-11-10"), d("2026-11-11"), d("2026-11-07")];
        assert_eq!(streak(&days, d("2026-11-11")), 3);
        assert_eq!(streak(&days, d("2026-11-12")), 3, "today's reading can still come");
        assert_eq!(streak(&days, d("2026-11-13")), 0);
        assert_eq!(streak(&[], d("2026-11-13")), 0);
    }

    #[tokio::test]
    async fn off_until_a_guardian_turns_it_on_and_never_for_a_sibling() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let now = DateTime::parse_from_rfc3339("2026-11-12T15:00:00Z").unwrap().to_utc();
        let eli = Actor { role: Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        let june = Actor { role: Role::Student, student_id: Some(w.june.clone()), ..w.actor.clone() };
        assert!(!view(&pool, &eli, &w.eli, now).await.unwrap().enabled);
        assert!(view(&pool, &june, &w.eli, now).await.is_err(), "never a sibling's");
        assert!(
            set_options(&pool, &eli, &w.eli, &Options { enabled: true, ..Default::default() }).await.is_err(),
            "guardians decide"
        );
        set_options(&pool, &w.actor, &w.eli, &Options { enabled: true, ..Default::default() }).await.unwrap();
        let v = view(&pool, &eli, &w.eli, now).await.unwrap();
        assert!(v.enabled && v.courses.is_empty());
        set_options(&pool, &w.actor, &w.eli, &Options { enabled: true, younger: true, ..Default::default() })
            .await
            .unwrap();
        let v = view(&pool, &eli, &w.eli, now).await.unwrap();
        assert!(v.younger && v.textbooks.is_empty() && v.fastest_book.is_none());
        // A guardian can preview it.
        assert!(view(&pool, &w.actor, &w.june, now).await.is_ok());
    }
}
