//! Attendance and hours, derived from completed calendar blocks so there is nothing extra to fill in.
//!
//! An occurrence counts when it is done, in the student's lane (or the together lane), and either
//! academic/together or a life block whose category is mapped to a compliance subject. Hours go to
//! the category's mapped subjects, else the linked lesson's or assignment's course subject.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::NaiveDate;
use chrono_tz::Tz;
use serde::Serialize;

use crate::CoreResult;
use crate::db::Pool;
use crate::scheduler::expand;
use crate::time::{local_date, local_to_utc};

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub student_id: String,
    pub from: String,
    pub to: String,
    /// Distinct school days with at least one counted block.
    pub days: i64,
    pub minutes: i64,
    /// Compliance subject → minutes; "other" for counted time with no subject.
    pub by_subject: BTreeMap<String, i64>,
}

#[derive(sqlx::FromRow)]
struct Cat {
    id: String,
    kind: String,
    compliance_subjects_json: String,
}

async fn course_subjects(pool: &Pool, table: &str, id: &str) -> CoreResult<Vec<String>> {
    let sql = format!(
        "SELECT s.compliance_subjects_json FROM {table} x JOIN course c ON c.id = x.course_id
         JOIN subject s ON s.id = c.subject_id WHERE x.id = ?"
    );
    let json: Option<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql)).bind(id).fetch_optional(pool).await?;
    Ok(json.and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default())
}

/// Whether a done block of a category of `kind`, mapped to `mapped_subjects`, counts toward
/// attendance: academic and together blocks always do; any other kind only where the guardian mapped
/// it to a compliance subject. The one rule: [`summary`] uses it, and voice logging (S348) shows it.
pub fn counts_toward(kind: &str, mapped_subjects: &[String]) -> bool {
    kind == "academic" || kind == "together" || !mapped_subjects.is_empty()
}

/// Attendance for `student_id` between `from` and `to` (inclusive, household-local dates).
pub async fn summary(
    pool: &Pool,
    household_id: &str,
    tz: Tz,
    student_id: &str,
    from: NaiveDate,
    to: NaiveDate,
) -> CoreResult<Summary> {
    let start = local_to_utc(from.and_time(chrono::NaiveTime::MIN), tz);
    let end = local_to_utc(to.succ_opt().unwrap_or(to).and_time(chrono::NaiveTime::MIN), tz);
    let occ = expand::occurrences(pool, household_id, start, end).await?;
    let cats: HashMap<String, Cat> =
        sqlx::query_as::<_, Cat>("SELECT id, kind, compliance_subjects_json FROM block_category WHERE household_id=?")
            .bind(household_id)
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|c| (c.id.clone(), c))
            .collect();
    let mut days = BTreeSet::new();
    let mut out =
        Summary { student_id: student_id.into(), from: from.to_string(), to: to.to_string(), ..Default::default() };
    for o in occ.iter().filter(|o| o.status == "done" && o.source != "external" && o.in_lane(student_id)) {
        let cat = o.category_id.as_ref().and_then(|c| cats.get(c));
        let mapped: Vec<String> =
            cat.and_then(|c| serde_json::from_str(&c.compliance_subjects_json).ok()).unwrap_or_default();
        if !counts_toward(cat.map_or("", |c| c.kind.as_str()), &mapped) {
            continue; // life blocks count only where mapped
        }
        let mut subjects = mapped;
        if subjects.is_empty() {
            if let Some(l) = &o.lesson_id {
                subjects = course_subjects(pool, "lesson", l).await?;
            } else if let Some(a) = &o.assignment_id {
                subjects = course_subjects(pool, "assignment", a).await?;
            }
        }
        out.minutes += o.duration_min;
        if subjects.is_empty() {
            *out.by_subject.entry("other".into()).or_default() += o.duration_min;
        } else {
            // Split the block evenly across the subjects it covers.
            let share = o.duration_min / subjects.len() as i64;
            for s in subjects {
                *out.by_subject.entry(s).or_default() += share;
            }
        }
        days.insert(local_date(o.start_utc(), tz));
    }
    out.days = days.len() as i64;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::categories::{self, CategoryPatch};
    use crate::db::open_in_memory;
    use crate::scheduler::blocks::{self, NewBlock};
    use crate::scheduler::ops;
    use crate::scheduler::testkit::week;

    /// S348: the rule voice logging shows is the one the summary applies.
    #[test]
    fn counts_toward_matches_summary() {
        let none: Vec<String> = vec![];
        let science = vec!["science".to_string()];
        assert!(counts_toward("academic", &none));
        assert!(counts_toward("together", &none));
        assert!(!counts_toward("life", &none));
        assert!(counts_toward("life", &science));
        assert!(!counts_toward("meal", &none));
        assert!(!counts_toward("", &none), "no category: not counted");
    }

    #[tokio::test]
    async fn days_and_hours_from_done_blocks() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let tz: Tz = "America/Chicago".parse().unwrap();
        // Gardening counts as science once its category is mapped.
        categories::update(
            &pool,
            &w.actor,
            &w.cat_life,
            CategoryPatch { compliance_subjects: Some(vec!["science".into()]), ..Default::default() },
        )
        .await
        .unwrap();
        let block = |title: &str, cat: &str, start: &str, min: i64, students: Vec<String>, together: bool| NewBlock {
            title: title.into(),
            category_id: cat.into(),
            start_at: start.into(),
            duration_min: min,
            student_ids: students,
            together,
            ..Default::default()
        };
        let eli = vec![w.eli.clone()];
        let made = [
            // Mon Nov 9: Eli's math (academic, own lane) and a together read-aloud.
            (block("Math", &w.cat_eli, "2026-11-09T14:30:00Z", 60, eli.clone(), false), true),
            (block("Read-aloud", &w.cat_together, "2026-11-09T14:00:00Z", 30, vec![], true), true),
            // Tue Nov 10: gardening (mapped life block) done; meal (unmapped) done but not counted.
            (block("Gardening", &w.cat_life, "2026-11-10T15:00:00Z", 45, eli.clone(), false), true),
            (block("Lunch", &w.cat_meal, "2026-11-10T18:00:00Z", 30, vec![], true), true),
            // Wed Nov 11: math planned, not done.
            (block("Math", &w.cat_eli, "2026-11-11T14:30:00Z", 60, eli.clone(), false), false),
            // June's own block: not Eli's.
            (block("Phonics", &w.cat_june, "2026-11-11T15:00:00Z", 30, vec![w.june.clone()], false), true),
        ];
        for (b, done) in made {
            let start = b.start_at.clone();
            let created = blocks::insert(&pool, &w.actor.household_id, &b).await.unwrap();
            if done {
                ops::set_status(&pool, &w.actor, &created.row.id, &start, "done").await.unwrap();
            }
        }
        let from = NaiveDate::from_ymd_opt(2026, 11, 9).unwrap();
        let to = NaiveDate::from_ymd_opt(2026, 11, 13).unwrap();
        let s = summary(&pool, &w.actor.household_id, tz, &w.eli, from, to).await.unwrap();
        assert_eq!(s.days, 2);
        assert_eq!(s.minutes, 60 + 30 + 45);
        assert_eq!(s.by_subject.get("science"), Some(&45));
        assert_eq!(s.by_subject.get("other"), Some(&90), "math and read-aloud have no mapped subject here");
        let june = summary(&pool, &w.actor.household_id, tz, &w.june, from, to).await.unwrap();
        assert_eq!((june.days, june.minutes), (2, 30 + 30), "the together read-aloud counts for June too");
    }
}
