//! The student's own progress view (PROGRESS_ANALYTICS §6): growth, never alarms. Shown only when a
//! guardian turns it on for that student. It has:
//! - a shelf of the books finished this term (or this school year when there is no term);
//! - the current reading streak in days;
//! - personal bests: the fastest book and the longest book;
//! - progress through each textbook, and how many sections were done this week, with a strip of
//!   its chapters (done, current, still to come);
//! - a "getting faster" note when the student's own section times trend down;
//! - per-course trend arrows (up, steady, down), only if the guardian turned that on.
//!
//! It never shows red flags, comparisons with siblings or percentiles. Younger-student mode shows
//! only the shelf and a sticker-style count.

use std::collections::HashMap;

use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use super::stats::{self, Direction};
use super::{Range, grades, reading, textbooks, week_start};
use crate::auth::Actor;
use crate::books::structure::{Node, nodes};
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
    /// The book's chapters in order (empty when it has no chapter level).
    pub chapters: Vec<ChapterTile>,
}

/// One chapter on a textbook's chapter strip.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterTile {
    /// 1-based place among the book's chapters: the fallback label when `number` is missing, and a stable key.
    pub n: i64,
    /// The chapter's printed number (e.g. "4", or "0" in a book that starts at zero), when it has one.
    pub number: Option<String>,
    pub title: Option<String>,
    /// `done` (every unit in it done), `current` (the first one not done) or `todo`.
    pub state: &'static str,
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
    /// The current term's name; `None` when today is in no term (the shelf then covers the school year).
    pub term: Option<String>,
    /// Class trends are turned on (always for an adult's preview). `courses` can still be empty
    /// while there is too little graded work for a trend.
    pub show_grades: bool,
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
            term: None,
            show_grades: false,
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

/// The chapter strip: each chapter node in book order, done when all its work units are done (or,
/// when the units are the chapters themselves, when it is marked done). The first chapter not done
/// is the current one.
pub fn chapter_tiles(all: &[Node], sections: &[textbooks::Section]) -> Vec<ChapterTile> {
    let by_id: HashMap<&str, &Node> = all.iter().map(|n| (n.id.as_str(), n)).collect();
    let chapter_of = |id: &str| {
        let mut cur = by_id.get(id).copied();
        while let Some(n) = cur {
            if n.kind == "chapter" {
                return Some(n.id.clone());
            }
            cur = n.parent_id.as_deref().and_then(|p| by_id.get(p).copied());
        }
        None
    };
    // Per chapter: (units, units done).
    let mut units: HashMap<String, (usize, usize)> = HashMap::new();
    for s in sections {
        if let Some(c) = chapter_of(&s.node_id) {
            let e = units.entry(c).or_default();
            e.0 += 1;
            e.1 += usize::from(s.done);
        }
    }
    let mut seen_current = false;
    textbooks::book_order(all)
        .iter()
        .filter(|n| n.kind == "chapter")
        .enumerate()
        .map(|(i, n)| {
            let done = match units.get(&n.id) {
                Some((total, done)) => total == done,
                None => n.status == "done",
            };
            let state = if done {
                "done"
            } else if !seen_current {
                seen_current = true;
                "current"
            } else {
                "todo"
            };
            ChapterTile { n: i as i64 + 1, number: n.number.clone(), title: n.title.clone(), state }
        })
        .collect()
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
        (a <= today && today <= b).then_some((a, t.term.name.clone()))
    });
    // This term, or this school year when there is no term.
    let from = match &term {
        Some((start, _)) => *start,
        None => Range::Year.bounds(today, None).0,
    };

    let (books, sessions) = reading::load(pool, student_id).await?;
    let a1 = reading::days_to_finish(&books, None);
    let shelf_book =
        |b: &reading::FinishedBook| ShelfBook { title: b.title.clone(), finished_on: b.finished_on, days: b.days };
    let shelf: Vec<ShelfBook> = a1.books.iter().filter(|b| b.finished_on >= from).map(shelf_book).collect();
    let stickers = shelf.len();
    let term = term.map(|(_, name)| name);
    if o.younger && actor.is_student() {
        return Ok(StudentView { enabled: true, younger: true, term, shelf, stickers, ..StudentView::off() });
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
            chapters: chapter_tiles(&nodes(pool, &id).await?, &b.sections),
        });
    }

    let show_grades = o.show_grades || !actor.is_student();
    let mut courses = Vec::new();
    if show_grades {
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
        term,
        show_grades,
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

    fn node(id: &str, parent: Option<&str>, kind: &str, position: i64, status: &str) -> Node {
        Node {
            id: id.into(),
            textbook_id: "tb".into(),
            parent_id: parent.map(Into::into),
            kind: kind.into(),
            position,
            number: None,
            title: Some(format!("Title {id}")),
            numbering: None,
            problem_count: None,
            page_from: None,
            page_to: None,
            status: status.into(),
        }
    }

    fn section(id: &str, done: bool) -> textbooks::Section {
        textbooks::Section {
            node_id: id.into(),
            label: id.into(),
            done,
            done_on: None,
            active_minutes: None,
            first_opened: None,
            last_submitted: None,
            first_try_correct: 0,
            first_try_total: 0,
        }
    }

    #[test]
    fn chapter_strip_marks_done_current_and_todo_in_book_order() {
        let all = vec![
            node("c2", None, "chapter", 2, "todo"),
            node("c1", None, "chapter", 1, "todo"),
            node("c3", None, "chapter", 3, "todo"),
            node("s1a", Some("c1"), "section", 1, "done"),
            node("s1b", Some("c1"), "section", 2, "done"),
            node("s2a", Some("c2"), "section", 1, "done"),
            node("s2b", Some("c2"), "section", 2, "todo"),
            node("s3a", Some("c3"), "section", 1, "todo"),
        ];
        let secs = [
            section("s1a", true),
            section("s1b", true),
            section("s2a", true),
            section("s2b", false),
            section("s3a", false),
        ];
        let got: Vec<(i64, &str, Option<String>)> =
            chapter_tiles(&all, &secs).into_iter().map(|t| (t.n, t.state, t.title)).collect();
        assert_eq!(
            got,
            vec![
                (1, "done", Some("Title c1".into())),
                (2, "current", Some("Title c2".into())),
                (3, "todo", Some("Title c3".into()))
            ]
        );
        // Chapters as the work units: their own status decides.
        let only = vec![node("c1", None, "chapter", 1, "done"), node("c2", None, "chapter", 2, "todo")];
        let states: Vec<&str> =
            chapter_tiles(&only, &[section("c1", true), section("c2", false)]).iter().map(|t| t.state).collect();
        assert_eq!(states, vec!["done", "current"]);
        // A finished book has no current chapter; a book with no chapter level has no strip.
        let finished = vec![node("c1", None, "chapter", 1, "done")];
        assert_eq!(chapter_tiles(&finished, &[section("c1", true)])[0].state, "done");
        assert!(chapter_tiles(&[node("s", None, "section", 1, "done")], &[section("s", true)]).is_empty());
    }

    #[test]
    fn chapter_tiles_keep_the_printed_number_after_an_unnumbered_intro() {
        let chapter = |id: &str, position: i64, number: Option<&str>| Node {
            number: number.map(Into::into),
            ..node(id, None, "chapter", position, "todo")
        };
        let all = vec![chapter("intro", 1, None), chapter("c0", 2, Some("0")), chapter("c4", 3, Some("4"))];
        let got: Vec<(i64, Option<String>)> = chapter_tiles(&all, &[]).into_iter().map(|t| (t.n, t.number)).collect();
        assert_eq!(got, vec![(1, None), (2, Some("0".into())), (3, Some("4".into()))]);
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
        assert!(v.enabled && v.courses.is_empty() && !v.show_grades);
        assert_eq!(v.term.as_deref(), Some("Fall term"));
        set_options(&pool, &w.actor, &w.eli, &Options { enabled: true, show_grades: true, ..Default::default() })
            .await
            .unwrap();
        let v = view(&pool, &eli, &w.eli, now).await.unwrap();
        assert!(v.show_grades && v.courses.is_empty(), "turned on, before there is enough work for a trend");
        set_options(&pool, &w.actor, &w.eli, &Options { enabled: true, younger: true, ..Default::default() })
            .await
            .unwrap();
        let v = view(&pool, &eli, &w.eli, now).await.unwrap();
        assert!(v.younger && v.textbooks.is_empty() && v.fastest_book.is_none());
        // A guardian can preview it.
        assert!(view(&pool, &w.actor, &w.june, now).await.is_ok());
    }
}
