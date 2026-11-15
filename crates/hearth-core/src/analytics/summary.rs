//! The Progress page in one call, and single metrics for the book and course pickers
//! (PROGRESS_ANALYTICS §5, §7). Guardians only; students get [`super::student_view`].

use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use serde::Serialize;
use serde_json::{Value, json};

use super::lifecycle::{self, FlagList};
use super::{Range, external, grades, habits, reading, textbooks};
use crate::ai::policy;
use crate::auth::Actor;
use crate::db::Pool;
use crate::{CoreError, CoreResult, household, terms, time};

/// The page's context: whose, which range, and its days.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Scope {
    pub student_id: String,
    pub range: Range,
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// The current term's name, when there is one.
    pub term: Option<String>,
}

/// A textbook's three charts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextbookCharts {
    pub textbook_id: String,
    pub title: String,
    pub b1: textbooks::SectionTimes,
    pub b2: textbooks::BurnUp,
    pub b3: Vec<textbooks::MasteryCell>,
}

/// A course's grade charts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseCharts {
    pub course_id: String,
    pub title: String,
    pub c1: grades::CourseGrades,
    pub c2: Vec<grades::GapWeek>,
    pub c2_mean: grades::GapMean,
    pub c3: Option<grades::Assisted>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub scope: Scope,
    pub flags: FlagList,
    pub a1: reading::DaysToFinish,
    pub a2: reading::Pace,
    pub a3: Vec<reading::MinutesWeek>,
    pub textbooks: Vec<TextbookCharts>,
    pub courses: Vec<CourseCharts>,
    pub d1: Vec<habits::Adherence>,
    pub d2: Vec<habits::TimeOnTask>,
    pub e1: Vec<external::Line>,
    /// Whether the hint tutor is on for the student, or any problem was done with it (C3 shows
    /// only then).
    pub tutor_used: bool,
}

/// Resolve whose page this is and the range's days; guardians only.
pub async fn scope(
    pool: &Pool,
    actor: &Actor,
    student_id: &str,
    range: Range,
    now: DateTime<Utc>,
) -> CoreResult<(Scope, Tz)> {
    actor.require_guardian()?;
    crate::students::get_in(pool, actor, student_id).await?;
    let tz = household::get(pool, &actor.household_id).await?.tz();
    let today = time::local_date(now, tz);
    let current = terms::list(pool, &actor.household_id).await?.into_iter().find_map(|t| {
        let a = NaiveDate::parse_from_str(&t.term.start_date, "%Y-%m-%d").ok()?;
        let b = NaiveDate::parse_from_str(&t.term.end_date, "%Y-%m-%d").ok()?;
        (a <= today && today <= b).then_some((t.term.name, a, b))
    });
    let (from, to) = range.bounds(today, current.as_ref().map(|(_, a, b)| (*a, *b)));
    Ok((Scope { student_id: student_id.into(), range, from, to, term: current.map(|(n, _, _)| n) }, tz))
}

async fn course_titles(pool: &Pool, ids: &[String]) -> CoreResult<Vec<(String, String)>> {
    let mut out = Vec::new();
    for id in ids {
        let t: Option<String> =
            sqlx::query_scalar("SELECT title FROM course WHERE id=?").bind(id).fetch_optional(pool).await?;
        out.push((id.clone(), t.unwrap_or_else(|| id.clone())));
    }
    out.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(out)
}

/// The whole page. Flags are refreshed first, so the page always shows today's findings.
pub async fn summary(
    pool: &Pool,
    actor: &Actor,
    student_id: &str,
    range: Range,
    now: DateTime<Utc>,
) -> CoreResult<Summary> {
    let (scope, tz) = scope(pool, actor, student_id, range, now).await?;
    lifecycle::refresh(pool, &actor.household_id, student_id, now).await?;
    let flags = lifecycle::list(pool, actor, student_id, now).await?;
    let (from, to) = (scope.from, scope.to);

    let (books, sessions) = reading::load(pool, student_id).await?;
    let a1 = reading::days_to_finish(&books, Some(from));
    let a2 = reading::pace(&sessions, to, reading::PACE_WEEKS);
    let a3 = reading::minutes(&sessions, from, to);

    let tbs: Vec<String> =
        sqlx::query_scalar("SELECT id FROM textbook WHERE student_id=? AND status IN ('in_use','finished') ORDER BY status DESC, created_at")
            .bind(student_id)
            .fetch_all(pool)
            .await?;
    let mut tcharts = Vec::new();
    for id in tbs {
        let b = textbooks::load(pool, &id, tz).await?;
        tcharts.push(TextbookCharts {
            textbook_id: id,
            title: b.title.clone(),
            b1: textbooks::section_times(&b),
            b2: textbooks::burn_up(&b, to),
            b3: textbooks::mastery_map(&b),
        });
    }

    let (items, tries) = grades::load(pool, student_id, tz).await?;
    let in_range: Vec<grades::GradedItem> = items.iter().filter(|i| i.on >= from && i.on <= to).cloned().collect();
    // A course with first tries but no grade in range (wrong answers wait for the guardian) still
    // gets its C3, as the flags do (`lifecycle::refresh`).
    let mut ids: Vec<String> =
        in_range.iter().map(|i| i.course_id.clone()).chain(tries.iter().map(|t| t.course_id.clone())).collect();
    ids.sort();
    ids.dedup();
    let c3 = grades::assisted(&tries);
    let band = lifecycle::grade_baselines(pool, &actor.household_id, &items, to).await?;
    let mut courses = Vec::new();
    for (id, title) in course_titles(pool, &ids).await? {
        courses.push(CourseCharts {
            c1: grades::course_grades(&id, &in_range, band(&id)),
            c2: grades::category_gap(&items, &id, to),
            c2_mean: grades::category_mean(&items, &id, to),
            c3: c3.iter().find(|a| a.course_id == id).cloned(),
            course_id: id,
            title,
        });
    }

    let occs = habits::load(pool, &actor.household_id, student_id, from, to, tz, now).await?;
    let e1 = external::lines(&external::load(pool, student_id).await?);
    // C3 shows once the guardian turns the hint tutor on, before the first hinted problem.
    let tutor_used =
        tries.iter().any(|t| t.assisted) || policy::student_enabled(pool, student_id, "hint_tutor").await?;
    Ok(Summary {
        flags,
        a1,
        a2,
        a3,
        textbooks: tcharts,
        courses,
        d1: habits::adherence(&occs, from, to),
        d2: habits::time_on_task(&occs, from, to),
        e1,
        tutor_used,
        scope,
    })
}

/// The metric keys `metric` answers.
pub const METRICS: [&str; 12] = ["A1", "A2", "A3", "B1", "B2", "B3", "C1", "C2", "C3", "D1", "D2", "E1"];

/// One metric (`subject` is the textbook for B*, the course for C1/C2).
pub async fn metric(
    pool: &Pool,
    actor: &Actor,
    student_id: &str,
    key: &str,
    range: Range,
    subject: Option<&str>,
    now: DateTime<Utc>,
) -> CoreResult<Value> {
    if !METRICS.contains(&key) {
        return Err(CoreError::invalid("metricKey", format!("{key} is not a metric")));
    }
    let (scope, tz) = scope(pool, actor, student_id, range, now).await?;
    let (from, to) = (scope.from, scope.to);
    let need = || subject.ok_or_else(|| CoreError::invalid("subjectId", "choose a book or course"));
    let v = match key {
        "A1" | "A2" | "A3" => {
            let (books, sessions) = reading::load(pool, student_id).await?;
            match key {
                "A1" => json!(reading::days_to_finish(&books, Some(from))),
                "A2" => json!(reading::pace(&sessions, to, reading::PACE_WEEKS)),
                _ => json!(reading::minutes(&sessions, from, to)),
            }
        }
        "B1" | "B2" | "B3" => {
            let id = need()?;
            let owner: Option<String> =
                sqlx::query_scalar("SELECT student_id FROM textbook WHERE id=?").bind(id).fetch_optional(pool).await?;
            if owner.as_deref() != Some(student_id) {
                return Err(CoreError::not_found("textbook"));
            }
            let b = textbooks::load(pool, id, tz).await?;
            match key {
                "B1" => json!(textbooks::section_times(&b)),
                "B2" => json!(textbooks::burn_up(&b, to)),
                _ => json!(textbooks::mastery_map(&b)),
            }
        }
        "C1" | "C2" | "C3" => {
            let (items, tries) = grades::load(pool, student_id, tz).await?;
            match key {
                "C1" => {
                    let band = lifecycle::grade_baselines(pool, &actor.household_id, &items, to).await?;
                    let in_range: Vec<grades::GradedItem> =
                        items.into_iter().filter(|i| i.on >= from && i.on <= to).collect();
                    let id = need()?;
                    json!(grades::course_grades(id, &in_range, band(id)))
                }
                "C2" => json!(grades::category_gap(&items, need()?, to)),
                _ => json!(grades::assisted(&tries)),
            }
        }
        "D1" | "D2" => {
            let occs = habits::load(pool, &actor.household_id, student_id, from, to, tz, now).await?;
            if key == "D1" {
                json!(habits::adherence(&occs, from, to))
            } else {
                json!(habits::time_on_task(&occs, from, to))
            }
        }
        _ => json!(external::lines(&external::load(pool, student_id).await?)),
    };
    Ok(json!({ "scope": scope, "metric": key, "value": v }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    #[tokio::test]
    async fn summary_and_metrics_for_a_guardian_only() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let now = DateTime::parse_from_rfc3339("2026-11-12T15:00:00Z").unwrap().to_utc();
        let s = summary(&pool, &w.actor, &w.eli, Range::Term, now).await.unwrap();
        assert_eq!(s.scope.term.as_deref(), Some("Fall term"));
        assert_eq!(s.a2.weeks.len(), 12);
        assert!(s.flags.shown.is_empty() && s.textbooks.is_empty() && s.courses.is_empty());
        let m = metric(&pool, &w.actor, &w.eli, "A3", Range::Weeks4, None, now).await.unwrap();
        assert_eq!(m["metric"], "A3");
        assert!(metric(&pool, &w.actor, &w.eli, "B1", Range::Term, None, now).await.is_err(), "needs a book");
        assert!(metric(&pool, &w.actor, &w.eli, "Z9", Range::Term, None, now).await.is_err());
        let co = Actor { role: crate::auth::Role::Coteacher, ..w.actor.clone() };
        assert!(summary(&pool, &co, &w.eli, Range::Term, now).await.is_err());
        assert!(summary(&pool, &w.actor, "someone-else", Range::Term, now).await.is_err());
    }
}
