//! Demo history for Progress (S283): a term of schedule, reading, textbook sections and grades, so
//! every chart has data and the demo shows real flags. Everything is made through Hearth's own
//! services; only timestamps (when something happened) are back-dated, since the services stamp "now".
//!
//! Eli's story: steady reading that slowed in the last month, one long book, Prealgebra on pace
//! with one slow section this week, and Math 5 tests slipping behind practice. June's history is
//! light and unflagged.

use chrono::{Datelike, Duration, NaiveDate, Utc};
use hearth_core::assignments::{self, AssignmentInput, ItemInput};
use hearth_core::auth::Actor;
use hearth_core::books::reading::{self, SessionInput, StartInput};
use hearth_core::books::structure::{self, NodeInput};
use hearth_core::books::{self, BookInput};
use hearth_core::db::Pool;
use hearth_core::grading::store::{self as grades, GradeInput};
use hearth_core::scheduler::{ops, rhythms};
use hearth_core::time::{format_date, parse_tz, today};
use hearth_core::{CoreError, CoreResult, ids};

use crate::seed::fall_term;

fn at(d: NaiveDate, hour: u32) -> String {
    // The household is in Chicago: 15:00 UTC is mid-morning there, always the same local date.
    format!("{}T{hour:02}:00:00Z", format_date(d))
}

async fn backdate(pool: &Pool, sql: &'static str, when: &str, id: &str) -> CoreResult<()> {
    sqlx::query(sql).bind(when).bind(id).execute(pool).await.map_err(CoreError::from)?;
    Ok(())
}

fn monday(d: NaiveDate) -> NaiveDate {
    d - Duration::days(d.weekday().num_days_from_monday() as i64)
}

pub async fn seed_progress(pool: &Pool, actor: &Actor, eli: &str, june: &str) -> CoreResult<()> {
    let now = today(parse_tz("America/Chicago")?);
    let (term_start, _, break_start, break_end) = fall_term(now);
    let start = term_start.min(now - Duration::days(60));
    schedule_history(pool, actor, start, now, (break_start, break_end)).await?;
    reading_history(pool, actor, eli, june, now).await?;
    let math5: String = sqlx::query_scalar("SELECT id FROM course WHERE household_id=? AND title='Math 5'")
        .bind(&actor.household_id)
        .fetch_one(pool)
        .await?;
    textbook_history(pool, actor, eli, &math5, now).await?;
    test_history(pool, actor, eli, &math5, now).await?;
    let t = Utc::now();
    for s in [eli, june] {
        hearth_core::analytics::lifecycle::refresh(pool, &actor.household_id, s, t).await?;
    }
    Ok(())
}

/// Apply the demo rhythms to every past school day of the term, then mark them done (about one in
/// eleven skipped), so the schedule charts have a history.
async fn schedule_history(
    pool: &Pool,
    actor: &Actor,
    start: NaiveDate,
    now: NaiveDate,
    brk: (NaiveDate, NaiveDate),
) -> CoreResult<()> {
    let all = rhythms::list(pool, &actor.household_id).await?;
    let id = |name: &str| all.iter().find(|r| r.name == name).map(|r| r.id.clone());
    let (Some(standard), Some(coop), Some(friday)) =
        (id("Standard weekday"), id("Co-op Wednesday"), id("Library & park Friday"))
    else {
        return Ok(());
    };
    let this_week = monday(now);
    let mut week = monday(start);
    while week < this_week {
        let day = |n: i64| week + Duration::days(n);
        let open = |d: NaiveDate| !(d >= brk.0 && d <= brk.1) && d >= start;
        let pick =
            |days: &[i64]| days.iter().map(|n| day(*n)).filter(|d| open(*d)).map(format_date).collect::<Vec<_>>();
        for (r, days) in [(&standard, pick(&[0, 1, 3])), (&coop, pick(&[2])), (&friday, pick(&[4]))] {
            if !days.is_empty() {
                rhythms::apply(pool, actor, r, &days, None).await?;
            }
        }
        week += Duration::weeks(1);
    }
    let past: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, start_at FROM schedule_block WHERE household_id=? AND rrule IS NULL AND start_at < ? ORDER BY start_at, id",
    )
    .bind(&actor.household_id)
    .bind(at(this_week, 5))
    .fetch_all(pool)
    .await?;
    // One block a week is skipped, the rest done. One a week, not every eleventh block: with a fixed
    // stride the per-subject carry-overs of the last three weeks rose on some dates, so the demo grew
    // a "piling up" flag (D1) depending on the day it was seeded.
    let mut week_of = None;
    let mut nth = 0;
    for (id, start_at) in &past {
        let week = start_at.get(..10).and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()).map(monday);
        if week != week_of {
            (week_of, nth) = (week, 0);
        }
        let status = if nth == 5 { "skipped" } else { "done" };
        nth += 1;
        ops::set_status(pool, actor, id, start_at, status).await?;
    }
    Ok(())
}

/// Finished books (one much longer than the rest, finished last) and weekly reading that slowed in
/// the last month.
async fn reading_history(pool: &Pool, actor: &Actor, eli: &str, june: &str, now: NaiveDate) -> CoreResult<()> {
    let d = |days: i64| now + Duration::days(days);
    let book = |title: &str, authors: &str, pages: i64| BookInput {
        title: title.into(),
        authors: Some(authors.into()),
        pages: Some(pages),
        kind: "reading".into(),
        ..Default::default()
    };
    let mut entries = Vec::new();
    for (title, authors, pages, s, f) in [
        ("Peter Pan", "J. M. Barrie", 192, -120, -112),
        ("Heidi", "Johanna Spyri", 288, -110, -101),
        ("The Secret Garden", "Frances Hodgson Burnett", 288, -100, -91),
        ("The Jungle Book", "Rudyard Kipling", 224, -89, -78),
        ("Black Beauty", "Anna Sewell", 256, -70, -24),
    ] {
        let b = books::create(pool, actor, book(title, authors, pages)).await?;
        let e = reading::start(
            pool,
            actor,
            StartInput { student_id: eli.into(), book_id: b.id, started_on: format_date(d(s)), read_together: false },
        )
        .await?;
        reading::finish(pool, actor, &e.id, &format_date(d(f)), Some(4), None).await?;
        entries.push((e.id, d(s), d(f)));
    }
    // Two sessions a week, 4 chapters each, for the weeks before the last month.
    let first = monday(now) - Duration::weeks(12);
    let last_month = monday(now) - Duration::weeks(4);
    let mut day = first;
    while day < last_month {
        for offset in [1, 4] {
            let on = day + Duration::days(offset);
            if let Some((entry, ..)) = entries.iter().find(|(_, s, f)| *s <= on && on <= *f) {
                reading::log_session(
                    pool,
                    actor,
                    SessionInput {
                        entry_id: entry.clone(),
                        on_date: format_date(on),
                        minutes: Some(30),
                        pages: Some(30),
                        chapters: Some(4),
                    },
                )
                .await?;
            }
        }
        day += Duration::weeks(1);
    }
    // June: three short read-together books.
    for (title, authors, s, f) in [
        ("The Tale of Benjamin Bunny", "Beatrix Potter", -60, -57),
        ("The Tale of Squirrel Nutkin", "Beatrix Potter", -40, -38),
        ("The Tale of Tom Kitten", "Beatrix Potter", -20, -18),
    ] {
        let b = books::create(pool, actor, book(title, authors, 64)).await?;
        let e = reading::start(
            pool,
            actor,
            StartInput { student_id: june.into(), book_id: b.id, started_on: format_date(d(s)), read_together: true },
        )
        .await?;
        reading::log_session(
            pool,
            actor,
            SessionInput {
                entry_id: e.id.clone(),
                on_date: format_date(d(s + 1)),
                minutes: Some(15),
                pages: Some(30),
                chapters: None,
            },
        )
        .await?;
        reading::finish(pool, actor, &e.id, &format_date(d(f)), Some(5), None).await?;
    }
    Ok(())
}

/// Prealgebra sections for chapters 1–5, done at the textbook's pace (one behind plan, under the
/// alert), each with an assignment, active time, opened/submitted dates, first-try results and a
/// practice grade. The latest done section took about twice as long as usual.
async fn textbook_history(pool: &Pool, actor: &Actor, eli: &str, math5: &str, now: NaiveDate) -> CoreResult<()> {
    let tb: Option<(String, String)> = sqlx::query_as(
        "SELECT t.id, t.started_on FROM textbook t JOIN book b ON b.id = t.book_id WHERE t.student_id=? AND b.title='Prealgebra'",
    )
    .bind(eli)
    .fetch_optional(pool)
    .await?;
    let Some((tb, started)) = tb else { return Ok(()) };
    let started = NaiveDate::parse_from_str(&started, "%Y-%m-%d").unwrap_or(now - Duration::days(87));
    let pace: i64 = 2;
    sqlx::query("UPDATE textbook SET pace_units_per_week=? WHERE id=?").bind(pace).bind(&tb).execute(pool).await?;
    // Sections 1.1 … 5.8 under the existing chapters.
    let chapters: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, number FROM structure_node WHERE textbook_id=? AND kind='chapter' AND CAST(number AS INTEGER) BETWEEN 1 AND 5 ORDER BY CAST(number AS INTEGER)",
    )
    .bind(&tb)
    .fetch_all(pool)
    .await?;
    let mut sections = Vec::new();
    for (chapter, number) in &chapters {
        for n in 1..=8 {
            let node = structure::upsert(
                pool,
                actor,
                NodeInput {
                    textbook_id: tb.clone(),
                    parent_id: Some(chapter.clone()),
                    kind: "section".into(),
                    position: Some(n),
                    number: Some(format!("{number}.{n}")),
                    ..Default::default()
                },
            )
            .await?;
            sections.push((node.id, format!("{number}.{n}")));
        }
    }
    // On pace minus one: the plan counts every week from the start week through this one.
    let weeks = ((monday(now) - monday(started)).num_days() / 7 + 1).max(1);
    let done = ((pace * weeks) - 1).clamp(1, sections.len() as i64 - 2) as usize;
    let span = (now - Duration::days(1) - started).num_days().max(done as i64);
    for (i, (node, label)) in sections.iter().take(done).enumerate() {
        let last = i + 1 == done;
        // Done dates spread evenly from the start to yesterday; the last one this week.
        let done_on = started + Duration::days(((i as i64 + 1) * span) / done as i64);
        let opened = done_on - Duration::days(if last { 2 } else { 1 });
        let minutes: i64 = if last { 96 } else { [38, 42, 35, 44, 40, 39, 41, 37][i % 8] };
        let a = assignments::create(
            pool,
            actor,
            AssignmentInput {
                course_id: math5.into(),
                student_id: eli.into(),
                structure_node_id: Some(node.clone()),
                title: format!("Prealgebra {label}"),
                category: Some("Practice".into()),
                points_possible: Some(10.0),
                answer_mode: Some("answer".into()),
                grading_mode: Some("auto".into()),
                due_date: Some(format_date(done_on)),
                items: (1..=4)
                    .map(|k| ItemInput {
                        label: format!("{label}.{k}"),
                        answer_mode: Some("answer".into()),
                        points: Some(2.5),
                    })
                    .collect(),
                ..Default::default()
            },
        )
        .await?;
        sqlx::query("INSERT INTO work_time (assignment_id, student_id, on_date, active_seconds, last_beat_at) VALUES (?,?,?,?,?)")
            .bind(&a.row.id)
            .bind(eli)
            .bind(format_date(done_on))
            .bind(minutes * 60)
            .bind(at(done_on, 16))
            .execute(pool)
            .await?;
        for (kind, when) in [("opened", at(opened, 15)), ("submitted", at(done_on, 16))] {
            sqlx::query("INSERT INTO assignment_event (id, assignment_id, student_id, kind, at) VALUES (?,?,?,?,?)")
                .bind(ids::new_id())
                .bind(&a.row.id)
                .bind(eli)
                .bind(kind)
                .bind(when)
                .execute(pool)
                .await?;
        }
        // First tries: mostly right, with a shaky stretch in chapter 4.
        let wrong = if label.starts_with("4.") { 2 } else { usize::from(i % 5 == 0) };
        for (k, item) in a.items.iter().enumerate() {
            let result = if k < wrong { "incorrect" } else { "correct" };
            sqlx::query("INSERT INTO item_attempt (id, assignment_item_id, student_id, attempt_no, result, assisted, at) VALUES (?,?,?,1,?,0,?)")
                .bind(ids::new_id())
                .bind(&item.id)
                .bind(eli)
                .bind(result)
                .bind(at(done_on, 16))
                .execute(pool)
                .await?;
        }
        let score = [9.5, 9.0, 8.5, 10.0, 9.0, 9.5, 8.5, 9.0][i % 8];
        grades::set(
            pool,
            actor,
            GradeInput { assignment_id: a.row.id.clone(), score: Some(score), ..Default::default() },
        )
        .await?;
        backdate(pool, "UPDATE grade SET graded_at=? WHERE assignment_id=?", &at(done_on, 18), &a.row.id).await?;
        backdate(
            pool,
            "UPDATE assignment_event SET at=? WHERE assignment_id=? AND kind='graded'",
            &at(done_on, 18),
            &a.row.id,
        )
        .await?;
        sqlx::query("UPDATE structure_node SET status='done' WHERE id=?").bind(node).execute(pool).await?;
        sqlx::query("INSERT INTO structure_event (id, node_id, student_id, kind, at) VALUES (?,?,?,'done',?)")
            .bind(ids::new_id())
            .bind(node)
            .bind(eli)
            .bind(at(done_on, 17))
            .execute(pool)
            .await?;
    }
    Ok(())
}

/// Chapter quizzes and tests across the term: strong early, slipping in the last month while
/// practice stays high.
async fn test_history(pool: &Pool, actor: &Actor, eli: &str, math5: &str, now: NaiveDate) -> CoreResult<()> {
    for (title, days_ago, score) in [
        ("Chapter 1 test", 70, 92.0),
        ("Chapter 2 quiz", 50, 88.0),
        ("Chapter 3 test", 30, 84.0),
        ("Chapter 4 quiz A", 20, 72.0),
        ("Chapter 4 quiz B", 12, 70.0),
        ("Chapter 4 test", 4, 66.0),
    ] {
        let on = now - Duration::days(days_ago);
        let a = assignments::create(
            pool,
            actor,
            AssignmentInput {
                course_id: math5.into(),
                student_id: eli.into(),
                title: title.into(),
                category: Some("Test".into()),
                points_possible: Some(100.0),
                grading_mode: Some("parent".into()),
                due_date: Some(format_date(on)),
                ..Default::default()
            },
        )
        .await?;
        grades::set(
            pool,
            actor,
            GradeInput { assignment_id: a.row.id.clone(), score: Some(score), ..Default::default() },
        )
        .await?;
        backdate(pool, "UPDATE grade SET graded_at=? WHERE assignment_id=?", &at(on, 18), &a.row.id).await?;
        backdate(
            pool,
            "UPDATE assignment_event SET at=? WHERE assignment_id=? AND kind='graded'",
            &at(on, 18),
            &a.row.id,
        )
        .await?;
    }
    Ok(())
}
