//! Put a generated assignment on the week planner: into the student's block for that course
//! on the due date, or, if there is none, a new block at the time the day rhythms use for it.

use chrono::NaiveDate;

use crate::assignments::Assignment;
use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::scheduler::blocks::{self, NewBlock};
use crate::scheduler::expand::occurrences;
use crate::scheduler::rhythms;
use crate::time::{format_date, format_iso, local_to_utc, parse_hm};
use crate::{CoreResult, categories, courses, household};

/// Lower-case words (3+ letters) naming the course: its title and subject.
pub async fn course_words(pool: &Pool, household_id: &str, course_id: &str) -> CoreResult<Vec<String>> {
    let c = courses::find(pool, household_id, course_id).await?;
    let mut text = c.row.title.clone();
    if let Some(s) = &c.row.subject_id
        && let Ok(subject) = courses::get_subject(pool, household_id, s).await
    {
        text.push(' ');
        text.push_str(&subject.name);
    }
    let mut words: Vec<String> =
        text.split(|ch: char| !ch.is_alphabetic()).filter(|w| w.len() >= 3).map(str::to_lowercase).collect();
    // "Mathematics" also matches blocks called "Math".
    if words.iter().any(|w| w.starts_with("math")) {
        words.push("math".into());
    }
    words.sort();
    words.dedup();
    Ok(words)
}

fn matches(title: &str, words: &[String]) -> bool {
    let t = title.to_lowercase();
    words.iter().any(|w| t.contains(w.as_str()))
}

/// Portable SQL (ADR-178): runs unchanged on SQLite and, with `$n` placeholders, on Postgres.
pub(crate) const CANCEL_OCCURRENCE_SQL: &str =
    "INSERT INTO block_exception (id,block_id,occurrence_start,kind) VALUES (?,?,?,'cancelled') ON CONFLICT DO NOTHING";

/// Link `a` to a block on `due`; returns the block id.
pub async fn place(pool: &Pool, actor: &Actor, a: &Assignment, due: NaiveDate) -> CoreResult<String> {
    let hid = actor.household_id.clone();
    let h = household::get(pool, &hid).await?;
    let tz = h.tz();
    let category = categories::by_key(pool, &hid, &categories::student_key(&a.row.student_id)).await?;
    let words = course_words(pool, &hid, &a.row.course_id).await?;
    let from = local_to_utc(due.and_hms_opt(0, 0, 0).expect("midnight"), tz);
    let to = from + chrono::Duration::days(1);
    let day = occurrences(pool, &hid, from, to).await?;
    let found = day.iter().find(|o| {
        o.source == "local"
            && !o.together
            && o.student_ids.contains(&a.row.student_id)
            && o.category_id.as_deref() == Some(category.id.as_str())
            && o.assignment_id.is_none()
            && o.lesson_id.is_none()
            && matches(&o.title, &words)
    });
    if let Some(o) = found {
        if !o.recurring {
            sqlx::query("UPDATE schedule_block SET assignment_id=?, title=? WHERE id=?")
                .bind(&a.row.id)
                .bind(format!("{} · {}", o.title, a.row.title))
                .bind(&o.block_id)
                .execute(pool)
                .await?;
            return Ok(o.block_id.clone());
        }
        // Recurring subject block: this day's copy becomes a linked block at the same time.
        sqlx::query(CANCEL_OCCURRENCE_SQL)
            .bind(new_id())
            .bind(&o.block_id)
            .bind(&o.occurrence_start)
            .execute(pool)
            .await?;
        let b = blocks::insert(
            pool,
            &hid,
            &NewBlock {
                title: format!("{} · {}", o.title, a.row.title),
                category_id: category.id.clone(),
                start_at: o.start.clone(),
                duration_min: o.duration_min,
                student_ids: vec![a.row.student_id.clone()],
                assignment_id: Some(a.row.id.clone()),
                ..Default::default()
            },
        )
        .await?;
        return Ok(b.row.id);
    }
    // No subject block that day: use the rhythm's time for this subject, else the day start.
    let mut start = parse_hm(&h.day_start)?;
    let mut duration = 45;
    'outer: for r in rhythms::list(pool, &hid).await? {
        for rb in &r.blocks {
            if rb.category_id == category.id && matches(&rb.title, &words) {
                start = parse_hm(&rb.start_time)?;
                duration = rb.duration_min;
                break 'outer;
            }
        }
    }
    let b = blocks::insert(
        pool,
        &hid,
        &NewBlock {
            title: a.row.title.clone(),
            category_id: category.id,
            start_at: format_iso(local_to_utc(due.and_time(start), tz)),
            duration_min: duration,
            student_ids: vec![a.row.student_id.clone()],
            assignment_id: Some(a.row.id.clone()),
            notes: Some(format!("Due {}", format_date(due))),
            ..Default::default()
        },
    )
    .await?;
    Ok(b.row.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assignments::{AssignmentInput, create};
    use crate::courses::{CourseInput, SubjectInput, create_subject};
    use crate::db::open_in_memory;
    use crate::scheduler::rhythms::{RhythmBlockInput, RhythmInput};
    use crate::scheduler::testkit::week;
    use crate::time::{parse_date, parse_iso};

    #[tokio::test]
    async fn generated_assignment_appears_in_the_schedule() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let hid = w.actor.household_id.clone();
        let math = create_subject(&pool, &w.actor, SubjectInput { name: "Mathematics".into(), ..Default::default() })
            .await
            .unwrap();
        let c = courses::create(
            &pool,
            &w.actor,
            CourseInput {
                title: "Math 5".into(),
                subject_id: Some(math.id),
                grading_scheme: "points".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let r = rhythms::create(
            &pool,
            &w.actor,
            RhythmInput {
                name: "Standard weekday".into(),
                blocks: vec![RhythmBlockInput {
                    title: "Math (independent)".into(),
                    category_id: w.cat_eli.clone(),
                    start_time: "08:30".into(),
                    duration_min: 60,
                    lanes: vec![w.eli.clone()],
                }],
            },
        )
        .await
        .unwrap();
        rhythms::apply(&pool, &w.actor, &r.id, &["2026-11-10".to_string()], None).await.unwrap();
        let mk = |t: &str| AssignmentInput {
            course_id: c.row.id.clone(),
            student_id: w.eli.clone(),
            title: t.into(),
            ..Default::default()
        };
        let a1 = create(&pool, &w.actor, mk("Prealgebra 4.3")).await.unwrap();
        let a2 = create(&pool, &w.actor, mk("Prealgebra 4.4")).await.unwrap();
        // Tuesday has a Math block: the assignment goes into it.
        place(&pool, &w.actor, &a1, parse_date("2026-11-10").unwrap()).await.unwrap();
        // Wednesday has none: a new block at the rhythm's 8:30.
        place(&pool, &w.actor, &a2, parse_date("2026-11-11").unwrap()).await.unwrap();
        let occ = occurrences(
            &pool,
            &hid,
            parse_iso("2026-11-09T06:00:00Z").unwrap(),
            parse_iso("2026-11-14T06:00:00Z").unwrap(),
        )
        .await
        .unwrap();
        let linked: Vec<_> = occ
            .iter()
            .filter_map(|o| o.assignment_id.as_ref().map(|a| (a.clone(), o.start.clone(), o.title.clone())))
            .collect();
        assert_eq!(linked.len(), 2);
        assert!(linked.contains(&(
            a1.row.id.clone(),
            "2026-11-10T14:30:00Z".into(),
            "Math (independent) · Prealgebra 4.3".into()
        )));
        assert!(linked.contains(&(a2.row.id.clone(), "2026-11-11T14:30:00Z".into(), "Prealgebra 4.4".into())));
        assert_eq!(occ.len(), 2, "the rhythm block was reused, not duplicated");
    }
}
