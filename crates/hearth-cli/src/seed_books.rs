//! Demo courses, textbooks (structure only) and a reading log with public-domain titles.
//! Dates are relative to today.

use chrono::Duration;
use hearth_core::CoreResult;
use hearth_core::auth::Actor;
use hearth_core::books::reading::{self, SessionInput, StartInput};
use hearth_core::books::structure::{self, QuickEntry};
use hearth_core::books::textbooks::{self, TextbookInput};
use hearth_core::books::{self, BookInput};
use hearth_core::courses::{self, CourseInput, SubjectInput};
use hearth_core::db::Pool;
use hearth_core::time::{format_date, parse_tz, today};
use std::collections::BTreeMap;

fn textbook(title: &str, isbn: Option<&str>, authors: Option<&str>, pages: Option<i64>) -> BookInput {
    BookInput {
        title: title.into(),
        isbn: isbn.map(Into::into),
        authors: authors.map(Into::into),
        publisher: Some("Art of Problem Solving".into()),
        pages,
        kind: "textbook".into(),
        openlibrary_id: None,
    }
}

pub async fn seed_books(pool: &Pool, actor: &Actor, eli: &str, june: &str) -> CoreResult<()> {
    let now = today(parse_tz("America/Chicago")?);
    let d = |days: i64| format_date(now + Duration::days(days));
    let math = courses::create_subject(
        pool,
        actor,
        SubjectInput { name: "Mathematics".into(), compliance_subjects: vec!["mathematics".into()], area: None },
    )
    .await?;
    let la = courses::create_subject(
        pool,
        actor,
        SubjectInput {
            name: "Language Arts".into(),
            compliance_subjects: vec!["reading".into(), "spelling".into(), "grammar".into()],
            area: None,
        },
    )
    .await?;
    let math5 = courses::create(
        pool,
        actor,
        CourseInput {
            title: "Math 5".into(),
            subject_id: Some(math.id.clone()),
            grade_band: Some("5".into()),
            grading_scheme: "weighted".into(),
            weights: BTreeMap::from([("Test".into(), 40.0), ("Practice".into(), 30.0), ("Project".into(), 30.0)]),
            student_ids: vec![eli.to_string()],
            ..Default::default()
        },
    )
    .await?;
    courses::create(
        pool,
        actor,
        CourseInput {
            title: "Language Arts 5".into(),
            subject_id: Some(la.id.clone()),
            grade_band: Some("5".into()),
            grading_scheme: "weighted".into(),
            weights: BTreeMap::from([("Writing".into(), 50.0), ("Grammar".into(), 30.0), ("Reading".into(), 20.0)]),
            student_ids: vec![eli.to_string()],
            ..Default::default()
        },
    )
    .await?;
    // Coverage for the Texas subjects (Compliance mockup: June has nothing mapped to Grammar yet).
    let reading = courses::create_subject(
        pool,
        actor,
        SubjectInput {
            name: "Reading".into(),
            compliance_subjects: vec!["reading".into(), "spelling".into()],
            area: None,
        },
    )
    .await?;
    let history = courses::create_subject(
        pool,
        actor,
        SubjectInput {
            name: "History & civics".into(),
            compliance_subjects: vec!["good_citizenship".into()],
            area: None,
        },
    )
    .await?;
    for (title, subject, who) in [
        ("Civics block", &history.id, eli),
        ("Reading 1", &reading.id, june),
        ("Read-aloud & history", &history.id, june),
    ] {
        courses::create(
            pool,
            actor,
            CourseInput {
                title: title.into(),
                subject_id: Some(subject.clone()),
                grading_scheme: "complete".into(),
                student_ids: vec![who.to_string()],
                ..Default::default()
            },
        )
        .await?;
    }
    let math1 = courses::create(
        pool,
        actor,
        CourseInput {
            title: "Math 1".into(),
            subject_id: Some(math.id.clone()),
            grade_band: Some("1".into()),
            grading_scheme: "mastery4".into(),
            student_ids: vec![june.to_string()],
            ..Default::default()
        },
    )
    .await?;

    // Eli: Prealgebra (15 chapters, titles left blank for the guardian, no section data).
    let pa = textbooks::add(
        pool,
        actor,
        TextbookInput {
            book: Some(textbook(
                "Prealgebra",
                Some("9781934124215"),
                Some("Richard Rusczyk, David Patrick, Ravi Boppana"),
                None,
            )),
            student_id: eli.into(),
            course_id: Some(math5.row.id.clone()),
            status: Some("in_use".into()),
            started_on: Some(d(-87)),
            companions: vec!["Prealgebra Solutions Manual (owned)".into()],
            ..Default::default()
        },
    )
    .await?;
    structure::quick_entry(
        pool,
        actor,
        QuickEntry { textbook_id: pa.row.id.clone(), chapters: 15, ..Default::default() },
    )
    .await?;
    textbooks::add(
        pool,
        actor,
        TextbookInput {
            book: Some(textbook("Introduction to Algebra", None, None, None)),
            student_id: eli.into(),
            status: Some("queued".into()),
            ..Default::default()
        },
    )
    .await?;

    // June: Beast Academy 1A finished, 1B in use, 1C and 1D queued (titles only).
    for (title, pos, status) in [
        ("Beast Academy 1A", 1, "finished"),
        ("Beast Academy 1B", 2, "in_use"),
        ("Beast Academy 1C", 3, "queued"),
        ("Beast Academy 1D", 4, "queued"),
    ] {
        textbooks::add(
            pool,
            actor,
            TextbookInput {
                book: Some(textbook(title, None, None, None)),
                student_id: june.into(),
                course_id: (status == "in_use").then(|| math1.row.id.clone()),
                series: Some("Beast Academy 1".into()),
                series_position: Some(pos),
                status: Some(status.into()),
                started_on: match status {
                    "in_use" => Some(d(-17)),
                    "finished" => Some(d(-80)),
                    _ => None,
                },
                finished_on: (status == "finished").then(|| d(-20)),
                companions: vec!["Guide and Practice combined in one book".into()],
                ..Default::default()
            },
        )
        .await?;
    }

    // Reading log (public-domain titles only).
    let reading = |title: &str, authors: &str, pages: i64| BookInput {
        title: title.into(),
        authors: Some(authors.into()),
        pages: Some(pages),
        kind: "reading".into(),
        ..Default::default()
    };
    let ti = books::create(pool, actor, reading("Treasure Island", "Robert Louis Stevenson", 304)).await?;
    let ww = books::create(pool, actor, reading("The Wind in the Willows", "Kenneth Grahame", 256)).await?;
    let pr = books::create(pool, actor, reading("The Tale of Peter Rabbit", "Beatrix Potter", 72)).await?;
    let e = reading::start(
        pool,
        actor,
        StartInput { student_id: eli.into(), book_id: ww.id, started_on: d(-40), read_together: false },
    )
    .await?;
    reading::finish(pool, actor, &e.id, &d(-28), Some(5), None).await?;
    let now_reading = reading::start(
        pool,
        actor,
        StartInput { student_id: eli.into(), book_id: ti.id, started_on: d(-11), read_together: false },
    )
    .await?;
    for (offset, pages) in [(-10, 20), (-8, 25), (-5, 30), (-2, 25)] {
        reading::log_session(
            pool,
            actor,
            SessionInput {
                entry_id: now_reading.id.clone(),
                on_date: d(offset),
                minutes: Some(25),
                pages: Some(pages),
                chapters: Some(2),
            },
        )
        .await?;
    }
    let pr_entry = reading::start(
        pool,
        actor,
        StartInput { student_id: june.into(), book_id: pr.id, started_on: d(-6), read_together: true },
    )
    .await?;
    reading::log_session(
        pool,
        actor,
        SessionInput { entry_id: pr_entry.id, on_date: d(-1), minutes: Some(15), pages: Some(20), chapters: None },
    )
    .await?;
    Ok(())
}
