//! Habits D1–D2 (PROGRESS_ANALYTICS §3), from the schedule.
//!
//! - D1 schedule adherence per subject per week: planned vs done hours, and carry-overs (blocks
//!   whose time has passed without being marked done) as a count line;
//! - D2 time on task: done minutes per subject per week, stacked.
//!
//! A "subject" is a block category used for learning; meals, life, appointments and co-op logistics
//! are left out. Weeks are the household's own Monday-to-Sunday weeks.

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, NaiveDate, Utc};
use chrono_tz::Tz;
use serde::Serialize;

use super::week_start;
use crate::CoreResult;
use crate::db::Pool;

/// Category kinds that count as learning time.
pub const LEARNING_KINDS: [&str; 6] = ["academic", "together", "enrichment", "outdoor", "physical", "coop"];

/// One scheduled occurrence for a student, already in the household's dates.
#[derive(Debug, Clone, PartialEq)]
pub struct Occ {
    pub on: NaiveDate,
    pub subject: String,
    pub minutes: i64,
    /// `planned`, `now`, `done` or `skipped`.
    pub status: String,
    /// Its time has passed.
    pub ended: bool,
}

/// D1: one subject's week.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdherenceWeek {
    pub week_start: NaiveDate,
    pub planned_hours: f64,
    pub done_hours: f64,
    /// Blocks that ended without being marked done (skipped or still planned).
    pub carry_overs: i64,
}

/// D1 for one subject.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Adherence {
    pub subject: String,
    pub weeks: Vec<AdherenceWeek>,
}

fn weeks_between(from: NaiveDate, to: NaiveDate) -> Vec<NaiveDate> {
    let mut out = Vec::new();
    let mut w = week_start(from);
    while w <= to {
        out.push(w);
        w += Duration::weeks(1);
    }
    out
}

/// D1 per subject (subjects sorted by name), every week from `from` to `to`.
pub fn adherence(occs: &[Occ], from: NaiveDate, to: NaiveDate) -> Vec<Adherence> {
    let weeks = weeks_between(from, to);
    let mut by: BTreeMap<&str, BTreeMap<NaiveDate, AdherenceWeek>> = BTreeMap::new();
    for o in occs.iter().filter(|o| o.on >= from && o.on <= to) {
        let subject = by.entry(o.subject.as_str()).or_insert_with(|| {
            weeks
                .iter()
                .map(|w| (*w, AdherenceWeek { week_start: *w, planned_hours: 0.0, done_hours: 0.0, carry_overs: 0 }))
                .collect()
        });
        let wk = subject.get_mut(&week_start(o.on)).expect("week in range");
        wk.planned_hours += o.minutes as f64 / 60.0;
        if o.status == "done" {
            wk.done_hours += o.minutes as f64 / 60.0;
        } else if o.ended {
            wk.carry_overs += 1;
        }
    }
    by.into_iter().map(|(s, w)| Adherence { subject: s.into(), weeks: w.into_values().collect() }).collect()
}

/// D2: one week's done minutes per subject.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimeOnTask {
    pub week_start: NaiveDate,
    pub minutes: BTreeMap<String, i64>,
}

pub fn time_on_task(occs: &[Occ], from: NaiveDate, to: NaiveDate) -> Vec<TimeOnTask> {
    let mut by: BTreeMap<NaiveDate, BTreeMap<String, i64>> =
        weeks_between(from, to).into_iter().map(|w| (w, BTreeMap::new())).collect();
    for o in occs.iter().filter(|o| o.on >= from && o.on <= to && o.status == "done") {
        if let Some(w) = by.get_mut(&week_start(o.on)) {
            *w.entry(o.subject.clone()).or_insert(0) += o.minutes;
        }
    }
    by.into_iter().map(|(w, minutes)| TimeOnTask { week_start: w, minutes }).collect()
}

/// A student's learning occurrences between two dates (household dates), from the schedule.
pub async fn load(
    pool: &Pool,
    household_id: &str,
    student_id: &str,
    from: NaiveDate,
    to: NaiveDate,
    tz: Tz,
    now: DateTime<Utc>,
) -> CoreResult<Vec<Occ>> {
    let start = crate::time::local_to_utc(from.and_hms_opt(0, 0, 0).unwrap_or_default(), tz);
    let end = crate::time::local_to_utc((to + Duration::days(1)).and_hms_opt(0, 0, 0).unwrap_or_default(), tz);
    let cats: BTreeMap<String, (String, String, Option<String>)> =
        sqlx::query_as::<_, (String, String, String, Option<String>)>(
            "SELECT id, label, kind, student_id FROM block_category WHERE household_id=?",
        )
        .bind(household_id)
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|(id, label, kind, sid)| (id, (label, kind, sid)))
        .collect();
    // Deleted blocks still count with their done and skipped occurrences (ADR-170).
    let occs = crate::scheduler::expand::history_occurrences(pool, household_id, start, end).await?;
    Ok(occs
        .into_iter()
        .filter_map(|o| {
            let (label, kind, cat_student) = cats.get(o.category_id.as_deref()?)?;
            if !LEARNING_KINDS.contains(&kind.as_str()) {
                return None;
            }
            let mine = o.student_ids.iter().any(|s| s == student_id)
                || o.together
                || cat_student.as_deref() == Some(student_id);
            if !mine {
                return None;
            }
            let begin = DateTime::parse_from_rfc3339(&o.start).ok()?;
            let finish = DateTime::parse_from_rfc3339(&o.end).ok()?.to_utc();
            Some(Occ {
                on: begin.with_timezone(&tz).date_naive(),
                subject: label.clone(),
                minutes: o.duration_min,
                status: o.status,
                ended: finish <= now,
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn occ(on: &str, subject: &str, minutes: i64, status: &str, ended: bool) -> Occ {
        Occ { on: d(on), subject: subject.into(), minutes, status: status.into(), ended }
    }

    #[test]
    fn d1_planned_done_and_carry_overs() {
        let occs = [
            occ("2026-11-02", "Math", 60, "done", true),
            occ("2026-11-03", "Math", 60, "skipped", true),
            occ("2026-11-04", "Math", 60, "planned", true), // passed, never marked: carried over
            occ("2026-11-10", "Math", 30, "done", true),
            occ("2026-11-13", "Math", 60, "planned", false), // later this week: planned, not carried
            occ("2026-11-10", "Reading", 45, "done", true),
            occ("2026-10-20", "Math", 60, "done", true), // outside the range
        ];
        let a = adherence(&occs, d("2026-11-02"), d("2026-11-15"));
        assert_eq!(a.iter().map(|s| s.subject.as_str()).collect::<Vec<_>>(), ["Math", "Reading"]);
        assert_eq!(
            a[0].weeks,
            [
                AdherenceWeek { week_start: d("2026-11-02"), planned_hours: 3.0, done_hours: 1.0, carry_overs: 2 },
                AdherenceWeek { week_start: d("2026-11-09"), planned_hours: 1.5, done_hours: 0.5, carry_overs: 0 },
            ]
        );
        assert_eq!(a[1].weeks[0].planned_hours, 0.0);
        assert_eq!(a[1].weeks[1].done_hours, 0.75);
    }

    #[test]
    fn d2_done_minutes_by_subject() {
        let occs = [
            occ("2026-11-02", "Math", 60, "done", true),
            occ("2026-11-03", "Math", 60, "skipped", true),
            occ("2026-11-10", "Math", 30, "done", true),
            occ("2026-11-10", "Reading", 45, "done", true),
        ];
        let t = time_on_task(&occs, d("2026-11-02"), d("2026-11-15"));
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].minutes, BTreeMap::from([("Math".to_string(), 60)]));
        assert_eq!(t[1].minutes, BTreeMap::from([("Math".to_string(), 30), ("Reading".to_string(), 45)]));
    }

    #[tokio::test]
    async fn the_loader_keeps_a_students_learning_blocks() {
        use crate::scheduler::{blocks, ops, testkit::week};
        let pool = crate::db::open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let new = |title: &str, cat: &str, start: &str, students: Vec<String>| blocks::NewBlock {
            title: title.into(),
            category_id: cat.into(),
            start_at: start.into(),
            duration_min: 60,
            student_ids: students,
            ..Default::default()
        };
        let math =
            blocks::create(&pool, &w.actor, new("Math", &w.cat_eli, "2026-11-10T15:00:00Z", vec![w.eli.clone()]))
                .await
                .unwrap();
        blocks::create(&pool, &w.actor, new("Lunch", &w.cat_meal, "2026-11-10T18:00:00Z", vec![w.eli.clone()]))
            .await
            .unwrap();
        blocks::create(&pool, &w.actor, new("June math", &w.cat_june, "2026-11-10T15:00:00Z", vec![w.june.clone()]))
            .await
            .unwrap();
        ops::set_status(&pool, &w.actor, &math.row.id, "2026-11-10T15:00:00Z", "done").await.unwrap();
        let tz = crate::household::get(&pool, &w.actor.household_id).await.unwrap().tz();
        let now = DateTime::parse_from_rfc3339("2026-11-12T15:00:00Z").unwrap().to_utc();
        let occs = load(&pool, &w.actor.household_id, &w.eli, d("2026-11-09"), d("2026-11-15"), tz, now).await.unwrap();
        assert_eq!(occs.len(), 1, "{occs:?}");
        assert_eq!((occs[0].on, occs[0].status.as_str(), occs[0].ended), (d("2026-11-10"), "done", true));
    }
}
