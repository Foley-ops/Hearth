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
        let academic = cat.is_some_and(|c| c.kind == "academic" || c.kind == "together");
        if !academic && mapped.is_empty() {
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
