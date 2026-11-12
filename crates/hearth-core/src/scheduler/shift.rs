//! "Shift unfinished forward": when a lesson is not finished, every later unpinned
//! lesson/assignment occurrence of the same course moves to the next slot of that course,
//! and the last one moves to the next school day (skipping breaks) at the same time.

use std::collections::{BTreeMap, HashMap};

use chrono::{Duration, NaiveDate};
use serde::Serialize;

use super::expand::{Occurrence, occurrences};
use super::ops::{Scope, move_occurrence};
use crate::auth::Actor;
use crate::db::Pool;
use crate::terms::SchoolCalendar;
use crate::time::{format_iso, local_to_utc, to_local};
use crate::{CoreError, CoreResult, household};

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ShiftMove {
    pub block_id: String,
    /// The occurrence's identity after the move (original start for recurring blocks).
    pub occurrence_start: String,
    pub recurring: bool,
    pub title: String,
    pub from: String,
    pub to: String,
}

/// The course an occurrence belongs to, via its lesson or assignment.
async fn course_of(
    pool: &Pool,
    o: &Occurrence,
    cache: &mut HashMap<String, Option<String>>,
) -> CoreResult<Option<String>> {
    let key =
        o.lesson_id.clone().map(|l| format!("l:{l}")).or_else(|| o.assignment_id.clone().map(|a| format!("a:{a}")));
    let Some(key) = key else { return Ok(None) };
    if let Some(c) = cache.get(&key) {
        return Ok(c.clone());
    }
    let course: Option<String> = if let Some(l) = key.strip_prefix("l:") {
        sqlx::query_scalar("SELECT u.course_id FROM lesson l JOIN unit u ON u.id = l.unit_id WHERE l.id=?")
            .bind(l)
            .fetch_optional(pool)
            .await?
    } else {
        sqlx::query_scalar("SELECT course_id FROM assignment WHERE id=?").bind(&key[2..]).fetch_optional(pool).await?
    };
    cache.insert(key, course.clone());
    Ok(course)
}

fn unfinished(o: &Occurrence) -> bool {
    !matches!(o.status.as_str(), "done" | "skipped")
}

pub async fn shift_forward(
    pool: &Pool,
    actor: &Actor,
    course_id: Option<&str>,
    student_id: Option<&str>,
    from_date: NaiveDate,
) -> CoreResult<Vec<ShiftMove>> {
    if course_id.is_none() && student_id.is_none() {
        return Err(CoreError::invalid("scope", "Pick a course or a student"));
    }
    let hid = actor.household_id.clone();
    let tz = household::get(pool, &hid).await?.tz();
    let cal = SchoolCalendar::load(pool, &hid).await?;
    let from = local_to_utc(from_date.and_hms_opt(0, 0, 0).expect("midnight"), tz);
    let occ = occurrences(pool, &hid, from, from + Duration::days(180)).await?;

    let mut cache = HashMap::new();
    let mut groups: BTreeMap<String, Vec<Occurrence>> = BTreeMap::new();
    for o in occ {
        if o.pinned || o.source != "local" || (o.lesson_id.is_none() && o.assignment_id.is_none()) {
            continue;
        }
        if let Some(s) = student_id
            && !o.student_ids.iter().any(|x| x == s)
        {
            continue;
        }
        let Some(course) = course_of(pool, &o, &mut cache).await? else { continue };
        if course_id.is_some_and(|c| c != course) {
            continue;
        }
        groups.entry(course).or_default().push(o);
    }

    let mut moves = Vec::new();
    for (_, mut list) in groups {
        list.sort_by(|a, b| a.start.cmp(&b.start));
        let Some(first) = list.iter().position(unfinished) else { continue };
        let items: Vec<Occurrence> = list[first..].iter().filter(|o| unfinished(o)).cloned().collect();
        let Some(last) = items.last() else { continue };
        // The slot after the last one: next school day, same local time of day.
        let last_local = to_local(last.start_utc(), tz);
        let mut day = last_local.date();
        let mut guard = 0;
        loop {
            day = day.succ_opt().ok_or_else(|| CoreError::internal("date overflow"))?;
            guard += 1;
            if cal.is_school_day(day) {
                break;
            }
            if guard > 400 {
                return Err(CoreError::invalid("fromDate", "No school day found to shift into; add a term"));
            }
        }
        let next = local_to_utc(day.and_time(last_local.time()), tz);
        let mut slots: Vec<_> = items.iter().skip(1).map(|o| o.start_utc()).collect();
        slots.push(next);
        // Move the latest first so nothing ever lands on a slot that is still occupied.
        for (o, target) in items.iter().zip(slots).rev() {
            let scope = if o.recurring { Scope::This } else { Scope::All };
            move_occurrence(pool, actor, &o.block_id, &o.occurrence_start, &format_iso(target), None, scope).await?;
            moves.push(ShiftMove {
                block_id: o.block_id.clone(),
                occurrence_start: if o.recurring { o.occurrence_start.clone() } else { format_iso(target) },
                recurring: o.recurring,
                title: o.title.clone(),
                from: o.start.clone(),
                to: format_iso(target),
            });
        }
    }
    moves.reverse();
    Ok(moves)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::blocks::{NewBlock, create};
    use crate::scheduler::testkit::week;
    use crate::time::{parse_date, parse_iso};

    #[tokio::test]
    async fn unfinished_tuesday_pushes_the_rest_and_skips_the_break() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let hid = w.actor.household_id.clone();
        sqlx::query("INSERT INTO course (id,household_id,title,grading_scheme,created_at,updated_at) VALUES (\x27math\x27,?,\x27Math 5\x27,\x27points\x27,\x27x\x27,\x27x\x27)")
            .bind(&hid)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO unit (id,course_id,position,title) VALUES ('u1','math',1,'Ch 4')")
            .execute(&pool)
            .await
            .unwrap();
        // Lessons Tue–Fri of the week before Thanksgiving, 9:00 CST, plus a pinned review.
        let days = ["2026-11-17", "2026-11-18", "2026-11-19", "2026-11-20"];
        for (i, d) in days.iter().enumerate() {
            let lid = format!("l{i}");
            sqlx::query(
                "INSERT INTO lesson (id,unit_id,position,title,created_at,updated_at) VALUES (?,'u1',?,?,'x','x')",
            )
            .bind(&lid)
            .bind(i as i64)
            .bind(format!("4.{}", i + 1))
            .execute(&pool)
            .await
            .unwrap();
            create(
                &pool,
                &w.actor,
                NewBlock {
                    title: format!("Section 4.{}", i + 1),
                    category_id: w.cat_eli.clone(),
                    start_at: format!("{d}T15:00:00Z"),
                    duration_min: 45,
                    student_ids: vec![w.eli.clone()],
                    lesson_id: Some(lid),
                    pinned: false,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        }
        let moves =
            shift_forward(&pool, &w.actor, Some("math"), None, parse_date("2026-11-17").unwrap()).await.unwrap();
        let summary: Vec<_> = moves.iter().map(|m| (m.title.as_str(), m.to.as_str())).collect();
        assert_eq!(
            summary,
            vec![
                ("Section 4.1", "2026-11-18T15:00:00Z"),
                ("Section 4.2", "2026-11-19T15:00:00Z"),
                ("Section 4.3", "2026-11-20T15:00:00Z"),
                // Thanksgiving week (Nov 23–27) is skipped.
                ("Section 4.4", "2026-11-30T15:00:00Z"),
            ]
        );
        let after = occurrences(
            &pool,
            &hid,
            parse_iso("2026-11-17T00:00:00Z").unwrap(),
            parse_iso("2026-12-01T06:00:00Z").unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(after.first().unwrap().start, "2026-11-18T15:00:00Z");
        // Nothing to do when everything from that day is done.
        for o in &after {
            crate::scheduler::ops::set_status(&pool, &w.actor, &o.block_id, &o.occurrence_start, "done").await.unwrap();
        }
        assert!(
            shift_forward(&pool, &w.actor, Some("math"), None, parse_date("2026-11-18").unwrap())
                .await
                .unwrap()
                .is_empty()
        );
    }
}
