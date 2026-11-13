//! Active time on an assignment (PROGRESS_ANALYTICS §2). The student portal sends a heartbeat
//! every 30 seconds while the assignment is on screen and the student did something in the last
//! two minutes; each counted beat adds 30 seconds to that day's total, in the household's own date.
//! Beats closer together than 25 seconds add nothing, so a page open twice, or a misbehaving
//! client, cannot inflate the time.

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::auth::Actor;
use crate::db::Pool;
use crate::{CoreError, CoreResult, assignments, household, time};

/// Seconds one beat counts for.
pub const BEAT_SECONDS: i64 = 30;
/// The least time between counted beats.
pub const MIN_GAP_SECONDS: i64 = 25;

/// A student's heartbeat on their own assignment. Returns whether it counted.
pub async fn heartbeat(pool: &Pool, actor: &Actor, assignment_id: &str, now: DateTime<Utc>) -> CoreResult<bool> {
    if !actor.is_student() {
        // Only the student's own work time counts; a guardian previewing adds nothing.
        return Ok(false);
    }
    let a = assignments::get(pool, &actor.household_id, assignment_id).await?;
    actor.require_student_scope(&a.row.student_id)?;
    // Work that is turned in or graded is being looked at, not worked on.
    if matches!(a.row.status.as_str(), "submitted" | "graded") {
        return Ok(false);
    }
    let tz = household::get(pool, &actor.household_id).await?.tz();
    let on = time::local_date(now, tz).format("%Y-%m-%d").to_string();
    let at = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let earliest = (now - chrono::Duration::seconds(MIN_GAP_SECONDS)).format("%Y-%m-%dT%H:%M:%SZ").to_string();
    // One statement: add a beat unless the last counted beat (on any day) was too recent.
    let n = sqlx::query(
        "INSERT INTO work_time (assignment_id, student_id, on_date, active_seconds, last_beat_at)
         SELECT ?1, ?2, ?3, ?4, ?5
         WHERE NOT EXISTS (SELECT 1 FROM work_time WHERE assignment_id=?1 AND student_id=?2 AND last_beat_at > ?6)
         ON CONFLICT (assignment_id, student_id, on_date)
         DO UPDATE SET active_seconds = active_seconds + ?4, last_beat_at = ?5",
    )
    .bind(assignment_id)
    .bind(&a.row.student_id)
    .bind(&on)
    .bind(BEAT_SECONDS)
    .bind(&at)
    .bind(&earliest)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(n > 0)
}

/// Active seconds for one day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Day {
    pub assignment_id: String,
    pub on_date: String,
    pub active_seconds: i64,
}

/// A student's active time per assignment per day (adults, or the student themself).
pub async fn days(pool: &Pool, actor: &Actor, student_id: &str) -> CoreResult<Vec<Day>> {
    actor.require_student_scope(student_id)?;
    crate::students::get_in(pool, actor, student_id).await.map_err(|_| CoreError::not_found("student"))?;
    Ok(sqlx::query_as(
        "SELECT assignment_id, on_date, active_seconds FROM work_time WHERE student_id=? ORDER BY on_date, assignment_id",
    )
    .bind(student_id)
    .fetch_all(pool)
    .await?)
}

/// Total active seconds on an assignment (all days).
pub async fn total(pool: &Pool, assignment_id: &str) -> CoreResult<i64> {
    Ok(sqlx::query_scalar("SELECT COALESCE(SUM(active_seconds), 0) FROM work_time WHERE assignment_id=?")
        .bind(assignment_id)
        .fetch_one(pool)
        .await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assignments::AssignmentInput;
    use crate::auth::Role;
    use crate::courses;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    fn t(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().to_utc()
    }

    /// The S260 check: beats add up per household day; too-close beats and non-students add nothing.
    #[tokio::test]
    async fn beats_add_up_per_day() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let course = courses::create(
            &pool,
            &w.actor,
            courses::CourseInput {
                title: "Math".into(),
                grading_scheme: "points".into(),
                student_ids: vec![w.eli.clone()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let input = AssignmentInput {
            course_id: course.row.id.clone(),
            student_id: w.eli.clone(),
            title: "4.2".into(),
            ..Default::default()
        };
        let a = assignments::create(&pool, &w.actor, input).await.unwrap().row.id;
        let eli = Actor { role: Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        let june = Actor { role: Role::Student, student_id: Some(w.june.clone()), ..w.actor.clone() };
        // Tuesday afternoon, Chicago: four beats 30 s apart, one 10 s after the last (ignored).
        for (at, counted) in [
            ("2026-11-10T21:00:00Z", true),
            ("2026-11-10T21:00:30Z", true),
            ("2026-11-10T21:01:00Z", true),
            ("2026-11-10T21:01:10Z", false),
            ("2026-11-10T21:01:30Z", true),
        ] {
            assert_eq!(heartbeat(&pool, &eli, &a, t(at)).await.unwrap(), counted, "{at}");
        }
        // 11:59 pm and 12:00 am local time fall on different days.
        heartbeat(&pool, &eli, &a, t("2026-11-11T05:59:00Z")).await.unwrap();
        heartbeat(&pool, &eli, &a, t("2026-11-11T06:00:00Z")).await.unwrap();
        assert!(!heartbeat(&pool, &w.actor, &a, t("2026-11-11T07:00:00Z")).await.unwrap(), "a guardian adds nothing");
        assert!(heartbeat(&pool, &june, &a, t("2026-11-11T08:00:00Z")).await.is_err(), "not her assignment");
        let got = days(&pool, &w.actor, &w.eli).await.unwrap();
        let by_day: Vec<(&str, i64)> = got.iter().map(|d| (d.on_date.as_str(), d.active_seconds)).collect();
        assert_eq!(by_day, [("2026-11-10", 150), ("2026-11-11", 30)]);
        assert_eq!(total(&pool, &a).await.unwrap(), 180);
        assert!(days(&pool, &june, &w.eli).await.is_err(), "a sibling never sees it");
        // Turned in: looking at it again adds nothing.
        crate::assignments::set_status(&pool, &a, "submitted").await.unwrap();
        assert!(!heartbeat(&pool, &eli, &a, t("2026-11-12T21:00:00Z")).await.unwrap());
        assert_eq!(total(&pool, &a).await.unwrap(), 180);
    }
}
