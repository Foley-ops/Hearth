//! Per-student limits and where helpers are off (ADR-149): minutes a day, counts a day, hints per
//! problem, the guardian's course and assignment off-switches, "taking an assessment now", and
//! whether a model on this Hearth can answer a student at all. Every day is the household's.

use chrono::{Duration, NaiveDate};
use serde::Serialize;

use super::{ASSESSMENT_WINDOW_MINUTES, DEFAULT_DAILY_MINUTES, DEFAULT_HINTS_PER_PROBLEM, GAP_SECONDS};
use crate::ai::features::FeatureSpec;
use crate::ai::gateway::Gateway;
use crate::ai::policy::{self, Candidate, PolicyInput, Requester};
use crate::ai::router;
use crate::auth::Actor;
use crate::db::Pool;
use crate::time::{self, UtcTime};
use crate::{CoreError, CoreResult, assignments, audit, courses, household};

/// Helpers with a daily minute cap; the others count uses (word help, dictation).
pub const MINUTE_HELPERS: &[&str] = &["hint_tutor", "writing_coach", "practice_quiz"];
/// Word lookups a day (turns of kind `word`).
pub const WORD_HELP_DAILY: i64 = 40;
/// Practice quizzes started a day.
pub const QUIZ_DAILY: i64 = 10;
/// Dictation clips a day (turns of kind `dictation`).
pub const DICTATION_DAILY: i64 = 60;

/// A student's switch and limits for one helper (defaults when the guardian set none).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    pub enabled: bool,
    pub daily_minutes: i64,
    pub hints_per_problem: i64,
}

pub async fn limits(pool: &Pool, student_id: &str, key: &str) -> CoreResult<Limits> {
    let row: Option<(bool, Option<i64>, Option<i64>)> = sqlx::query_as(
        "SELECT enabled, daily_minutes, hints_per_problem FROM ai_student_setting WHERE student_id=? AND feature_key=?",
    )
    .bind(student_id)
    .bind(key)
    .fetch_optional(pool)
    .await?;
    Ok(Limits {
        enabled: row.is_some_and(|r| r.0),
        daily_minutes: row.and_then(|r| r.1).unwrap_or(DEFAULT_DAILY_MINUTES),
        hints_per_problem: row.and_then(|r| r.2).unwrap_or(DEFAULT_HINTS_PER_PROBLEM),
    })
}

/// The household's local date at `now`.
pub async fn household_day(pool: &Pool, household_id: &str, now: UtcTime) -> CoreResult<NaiveDate> {
    Ok(time::local_date(now, household::get(pool, household_id).await?.tz()))
}

/// The student's household day at `now`.
pub async fn student_day(pool: &Pool, student_id: &str, now: UtcTime) -> CoreResult<NaiveDate> {
    let h: String = sqlx::query_scalar("SELECT household_id FROM student WHERE id=?")
        .bind(student_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("student"))?;
    household_day(pool, &h, now).await
}

/// Seconds a student used a helper on a household day (every session of that day).
pub async fn seconds_used(pool: &Pool, student_id: &str, key: &str, on_date: NaiveDate) -> CoreResult<i64> {
    let s: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(active_seconds), 0) FROM tutor_session WHERE student_id=? AND feature_key=? AND on_date=?",
    )
    .bind(student_id)
    .bind(key)
    .bind(time::format_date(on_date))
    .fetch_one(pool)
    .await?;
    Ok(s)
}

/// Whole minutes left of a daily limit after `used` seconds.
pub fn minutes_left_of(l: &Limits, used: i64) -> i64 {
    (l.daily_minutes * 60 - used).max(0) / 60
}

/// Minutes a student has left today with a minute-capped helper; `None` for a helper that counts
/// uses instead (word help, dictation).
pub async fn minutes_left(pool: &Pool, student_id: &str, key: &str, now: UtcTime) -> CoreResult<Option<i64>> {
    if !MINUTE_HELPERS.contains(&key) {
        return Ok(None);
    }
    let l = limits(pool, student_id, key).await?;
    let used = seconds_used(pool, student_id, key, student_day(pool, student_id, now).await?).await?;
    Ok(Some(minutes_left_of(&l, used)))
}

/// Today's uses of a counted helper: student turns of `kind` in today's sessions, or, with no
/// kind, the sessions started today (a quiz is one session).
pub async fn count_today(
    pool: &Pool,
    student_id: &str,
    key: &str,
    kind: Option<&str>,
    now: UtcTime,
) -> CoreResult<i64> {
    let day = time::format_date(student_day(pool, student_id, now).await?);
    let transcripts: Vec<String> = sqlx::query_scalar(
        "SELECT transcript_json FROM tutor_session WHERE student_id=? AND feature_key=? AND on_date=?",
    )
    .bind(student_id)
    .bind(key)
    .bind(&day)
    .fetch_all(pool)
    .await?;
    let Some(kind) = kind else { return Ok(transcripts.len() as i64) };
    let n = transcripts
        .iter()
        .flat_map(|t| serde_json::from_str::<Vec<super::Turn>>(t).unwrap_or_default())
        .filter(|t| t.who == super::Who::Student && t.kind.as_deref() == Some(kind))
        .count();
    Ok(n as i64)
}

/// The daily count cap of a counted helper, with the turn kind it counts (`None` = sessions).
pub fn daily_count(key: &str) -> Option<(i64, Option<&'static str>)> {
    match key {
        "word_help" => Some((WORD_HELP_DAILY, Some("word"))),
        "dictation" => Some((DICTATION_DAILY, Some("dictation"))),
        "practice_quiz" => Some((QUIZ_DAILY, None)),
        _ => None,
    }
}

/// Hints shown for one problem of one assignment (model or safe hints), by its label, so editing
/// the assignment (which gives items new ids) doesn't reset the cap.
pub async fn hints_shown(pool: &Pool, student_id: &str, assignment_id: &str, problem_label: &str) -> CoreResult<i64> {
    let n: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM tutor_hint WHERE student_id=? AND assignment_id=? AND problem_label=?",
    )
    .bind(student_id)
    .bind(assignment_id)
    .bind(problem_label)
    .fetch_one(pool)
    .await?;
    Ok(n)
}

/// Seconds to add for activity at `now` after `last`: the gap, at most five minutes, never negative.
pub fn add_seconds(last: UtcTime, now: UtcTime) -> i64 {
    (now - last).num_seconds().clamp(0, GAP_SECONDS)
}

/// The student is taking an assessment now: one of her in-progress attempts has a response from
/// the last 30 minutes. An attempt only assigned (`engine::assign` makes it in progress) doesn't count.
pub async fn assessment_active(pool: &Pool, student_id: &str, now: UtcTime) -> CoreResult<bool> {
    let since = time::format_iso(now - Duration::minutes(ASSESSMENT_WINDOW_MINUTES));
    let n: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM assessment_response r JOIN assessment_attempt a ON a.id = r.attempt_id
         WHERE a.student_id=? AND a.status='in_progress' AND r.created_at >= ?",
    )
    .bind(student_id)
    .bind(&since)
    .fetch_one(pool)
    .await?;
    Ok(n > 0)
}

/// Whether some model on this Hearth would answer this student for this helper, without a probe
/// (students never start one): the household's routes through the policy as the student, counting
/// only probed models. The household switch is taken as on (the gate checks it first, and the
/// Students tab asks before the first switch-on creates it).
pub async fn servable(
    pool: &Pool,
    gw: &Gateway,
    actor: &Actor,
    spec: &FeatureSpec,
    student_id: &str,
) -> CoreResult<bool> {
    let rows = router::load_routes(pool, &actor.household_id).await?;
    if rows.is_empty() {
        return Ok(false);
    }
    let setting =
        policy::FeatureSetting { enabled: true, ..policy::load_setting(pool, &actor.household_id, spec.key).await? };
    let requester = Requester::User(actor.clone());
    let subjects = [student_id.to_string()];
    let base = PolicyInput {
        spec,
        class: spec.class,
        setting: &setting,
        requester: &requester,
        student_enabled: true,
        subjects: &subjects,
        hosted: gw.hosted(),
        feature_plugin: None,
        candidate: Candidate { model_id: "", locality: crate::ai::Locality::Local, caps: None, chosen: false },
    };
    let (allowed, _) = router::candidates(&rows, &base);
    Ok(allowed.iter().any(|r| r.caps.is_some()))
}

/// Whether the guardian turned helpers off for this course or this assignment.
pub async fn is_off(pool: &Pool, household_id: &str, course_id: &str, assignment_id: Option<&str>) -> CoreResult<bool> {
    let n: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM tutor_off WHERE household_id=? AND
           ((target_type='course' AND target_id=?) OR (target_type='assignment' AND target_id=?))",
    )
    .bind(household_id)
    .bind(course_id)
    .bind(assignment_id.unwrap_or(""))
    .fetch_one(pool)
    .await?;
    Ok(n > 0)
}

/// Turn helpers off (or back on) for a course or one assignment (guardians). Another household's
/// target is NotFound before anything is written.
pub async fn set_off(pool: &Pool, actor: &Actor, target_type: &str, target_id: &str, off: bool) -> CoreResult<()> {
    actor.require_guardian()?;
    let h = &actor.household_id;
    let id = match target_type {
        "course" => courses::find(pool, h, target_id).await?.row.id,
        "assignment" => assignments::get(pool, h, target_id).await?.row.id,
        _ => return Err(CoreError::invalid("targetType", "Choose a course or an assignment")),
    };
    if off {
        sqlx::query(
            "INSERT INTO tutor_off (household_id, target_type, target_id, created_at) VALUES (?,?,?,?)
             ON CONFLICT (target_type, target_id) DO NOTHING",
        )
        .bind(h)
        .bind(target_type)
        .bind(&id)
        .bind(time::now_iso())
        .execute(pool)
        .await?;
    } else {
        sqlx::query("DELETE FROM tutor_off WHERE household_id=? AND target_type=? AND target_id=?")
            .bind(h)
            .bind(target_type)
            .bind(&id)
            .execute(pool)
            .await?;
    }
    audit::record(pool, Some(actor), "tutor.off", &id, serde_json::json!({ "targetType": target_type, "off": off }))
        .await
}

/// A course or assignment where the helpers are off.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OffRow {
    pub target_type: String,
    pub target_id: String,
    pub title: String,
    /// The assignment's student; `None` for a course.
    pub student_id: Option<String>,
}

/// Where the helpers are off (guardians), courses first, then by title.
pub async fn off_list(pool: &Pool, actor: &Actor) -> CoreResult<Vec<OffRow>> {
    actor.require_guardian()?;
    let rows: Vec<(String, String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT o.target_type, o.target_id, COALESCE(c.title, a.title), a.student_id FROM tutor_off o
         LEFT JOIN course c ON o.target_type='course' AND c.id=o.target_id
         LEFT JOIN assignment a ON o.target_type='assignment' AND a.id=o.target_id
         WHERE o.household_id=? ORDER BY o.target_type DESC, COALESCE(c.title, a.title), o.target_id",
    )
    .bind(&actor.household_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(target_type, target_id, title, student_id)| {
            // A course or assignment deleted since: nothing to show or switch.
            Some(OffRow { target_type, target_id, title: title?, student_id })
        })
        .collect())
}
