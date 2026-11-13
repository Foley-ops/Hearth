//! Grade metrics C1–C3 (PROGRESS_ANALYTICS §3).
//!
//! - C1 grades over time per course: one mark per graded item, shaped by kind (test, practice,
//!   project), an EWMA line (λ = 0.3), and the normal band (baseline mean ± 2σ from the first 8
//!   graded items in the range);
//! - C2 category gap: mean practice vs test percent per week, last 8 weeks;
//! - C3 assisted vs unassisted first-try accuracy per course.
//!
//! Percent scores are used as they are. Mastery levels (1–4) are mapped to 25/50/75/100 percent
//! only so they can be plotted; such marks say so (`mapped`). Complete/incomplete grades carry no
//! level and are left out.

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, NaiveDate};
use chrono_tz::Tz;
use serde::Serialize;

use super::{stats, week_start};
use crate::CoreResult;
use crate::db::Pool;

/// What kind of work a graded item was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Test,
    Practice,
    Project,
}

/// A category name to its kind: tests and quizzes, projects (projects, labs, essays, reports),
/// and everything else as practice.
pub fn kind_of(category: Option<&str>) -> Kind {
    let c = category.unwrap_or("").to_ascii_lowercase();
    if ["test", "quiz", "exam", "assessment", "midterm", "final"].iter().any(|k| c.contains(k)) {
        Kind::Test
    } else if ["project", "lab", "essay", "report", "presentation"].iter().any(|k| c.contains(k)) {
        Kind::Project
    } else {
        Kind::Practice
    }
}

/// One graded item.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GradedItem {
    pub assignment_id: String,
    pub course_id: String,
    pub title: String,
    pub kind: Kind,
    pub percent: f64,
    /// A mastery level mapped to percent for plotting only.
    pub mapped: bool,
    pub on: NaiveDate,
}

/// A grade as stored, to percent (`None` when it has no level: complete/incomplete or blank).
pub fn percent_of(score: Option<f64>, max: Option<f64>, mastery: Option<i64>) -> Option<(f64, bool)> {
    match (score, max, mastery) {
        (Some(s), Some(m), _) if m > 0.0 => Some((s / m * 100.0, false)),
        (_, _, Some(l)) if (1..=4).contains(&l) => Some((l as f64 * 25.0, true)),
        _ => None,
    }
}

/// C1 for one course.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseGrades {
    pub course_id: String,
    pub items: Vec<GradedItem>,
    /// EWMA of the items' percents, in order.
    pub ewma: Vec<f64>,
    /// Baseline from the first `BASELINE` items: mean and standard deviation.
    pub baseline: Option<Baseline>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Baseline {
    pub mean: f64,
    pub sd: f64,
    /// The shaded band: mean ± 2σ (clamped to 0–100).
    pub low: f64,
    pub high: f64,
}

pub const LAMBDA: f64 = 0.3;
pub const BASELINE: usize = 8;

pub fn baseline(items: &[GradedItem]) -> Option<Baseline> {
    if items.len() < BASELINE {
        return None;
    }
    let first: Vec<f64> = items[..BASELINE].iter().map(|i| i.percent).collect();
    let (mean, sd) = (stats::mean(&first)?, stats::std_dev(&first)?);
    Some(Baseline { mean, sd, low: (mean - 2.0 * sd).max(0.0), high: (mean + 2.0 * sd).min(100.0) })
}

/// C1: the course's items in date order with their EWMA and baseline band.
pub fn course_grades(course_id: &str, items: &[GradedItem]) -> CourseGrades {
    let mut mine: Vec<GradedItem> = items.iter().filter(|i| i.course_id == course_id).cloned().collect();
    mine.sort_by(|a, b| (a.on, &a.assignment_id).cmp(&(b.on, &b.assignment_id)));
    let ewma = stats::ewma(&mine.iter().map(|i| i.percent).collect::<Vec<_>>(), LAMBDA, None);
    let baseline = baseline(&mine);
    CourseGrades { course_id: course_id.into(), items: mine, ewma, baseline }
}

/// C2: one week's means by kind.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GapWeek {
    pub week_start: NaiveDate,
    pub practice: Option<f64>,
    pub test: Option<f64>,
}

pub const GAP_WEEKS: i64 = 8;

/// C2: mean practice and test percent per week for the 8 weeks ending this week.
pub fn category_gap(items: &[GradedItem], course_id: &str, today: NaiveDate) -> Vec<GapWeek> {
    let last = week_start(today);
    (0..GAP_WEEKS)
        .rev()
        .map(|i| {
            let w = last - Duration::weeks(i);
            let mean = |k: Kind| {
                stats::mean(
                    &items
                        .iter()
                        .filter(|g| g.course_id == course_id && g.kind == k && week_start(g.on) == w)
                        .map(|g| g.percent)
                        .collect::<Vec<_>>(),
                )
            };
            GapWeek { week_start: w, practice: mean(Kind::Practice), test: mean(Kind::Test) }
        })
        .collect()
}

/// One first-try result on an auto-checked problem.
#[derive(Debug, Clone, PartialEq)]
pub struct FirstTry {
    pub course_id: String,
    pub correct: bool,
    pub assisted: bool,
}

/// C3: accuracy with and without the hint tutor for one course.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Assisted {
    pub course_id: String,
    pub assisted_pct: Option<f64>,
    pub assisted_n: usize,
    pub unassisted_pct: Option<f64>,
    pub unassisted_n: usize,
}

pub fn assisted(tries: &[FirstTry]) -> Vec<Assisted> {
    let mut by: BTreeMap<&str, [(usize, usize); 2]> = BTreeMap::new();
    for t in tries {
        let e = by.entry(t.course_id.as_str()).or_default();
        let slot = &mut e[usize::from(t.assisted)];
        slot.0 += usize::from(t.correct);
        slot.1 += 1;
    }
    let pct = |(c, n): (usize, usize)| (n > 0).then(|| c as f64 * 100.0 / n as f64);
    by.into_iter()
        .map(|(course, [un, a])| Assisted {
            course_id: course.into(),
            assisted_pct: pct(a),
            assisted_n: a.1,
            unassisted_pct: pct(un),
            unassisted_n: un.1,
        })
        .collect()
}

/// A student's graded items (in the household's dates) and first-try results.
pub async fn load(pool: &Pool, student_id: &str, tz: Tz) -> CoreResult<(Vec<GradedItem>, Vec<FirstTry>)> {
    let rows: Vec<GradeRow> = sqlx::query_as(
        "SELECT a.id, a.course_id, a.title, a.category, g.score, COALESCE(g.max_score, a.points_possible), g.mastery_level, g.graded_at
         FROM grade g JOIN assignment a ON a.id = g.assignment_id WHERE g.student_id = ? AND g.graded_at IS NOT NULL",
    )
    .bind(student_id)
    .fetch_all(pool)
    .await?;
    let items = rows
        .into_iter()
        .filter_map(|(id, course, title, category, score, max, mastery, at)| {
            let (percent, mapped) = percent_of(score, max, mastery)?;
            let on = DateTime::parse_from_rfc3339(&at).ok()?.with_timezone(&tz).date_naive();
            Some(GradedItem {
                assignment_id: id,
                course_id: course,
                title,
                kind: kind_of(category.as_deref()),
                percent,
                mapped,
                on,
            })
        })
        .collect();
    let tries: Vec<(String, String, bool)> = sqlx::query_as(
        "SELECT a.course_id, ia.result, ia.assisted FROM item_attempt ia JOIN assignment_item i ON i.id = ia.assignment_item_id
         JOIN assignment a ON a.id = i.assignment_id
         WHERE ia.student_id = ? AND ia.attempt_no = 1 AND ia.result IN ('correct','incorrect')",
    )
    .bind(student_id)
    .fetch_all(pool)
    .await?;
    let tries = tries
        .into_iter()
        .map(|(course_id, r, assisted)| FirstTry { course_id, correct: r == "correct", assisted })
        .collect();
    Ok((items, tries))
}

/// (assignment id, course id, title, category, score, max, mastery level, graded at)
type GradeRow = (String, String, String, Option<String>, Option<f64>, Option<f64>, Option<i64>, String);

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn item(n: usize, on: &str, kind: Kind, percent: f64) -> GradedItem {
        GradedItem {
            assignment_id: format!("a{n:02}"),
            course_id: "math".into(),
            title: format!("Item {n}"),
            kind,
            percent,
            mapped: false,
            on: d(on),
        }
    }

    #[test]
    fn kinds_and_percents() {
        assert_eq!(kind_of(Some("Chapter Test")), Kind::Test);
        assert_eq!(kind_of(Some("quizzes")), Kind::Test);
        assert_eq!(kind_of(Some("Science lab")), Kind::Project);
        assert_eq!(kind_of(Some("Homework")), Kind::Practice);
        assert_eq!(kind_of(None), Kind::Practice);
        assert_eq!(percent_of(Some(8.0), Some(10.0), None), Some((80.0, false)));
        assert_eq!(percent_of(None, None, Some(3)), Some((75.0, true)), "mastery mapped for plotting only");
        assert_eq!(percent_of(None, None, None), None, "complete/incomplete carries no level");
        assert_eq!(percent_of(Some(1.0), Some(0.0), None), None);
    }

    #[test]
    fn c1_ewma_and_baseline_band() {
        // Eight items: 80, 90 alternating → mean 85, sample sd = sqrt(8·25/7).
        let mut items: Vec<GradedItem> = (0..8)
            .map(|n| item(n, &format!("2026-09-{:02}", n + 1), Kind::Practice, if n % 2 == 0 { 80.0 } else { 90.0 }))
            .collect();
        items.push(item(8, "2026-09-10", Kind::Test, 60.0));
        items.push(GradedItem { course_id: "reading".into(), ..item(9, "2026-09-11", Kind::Test, 10.0) });
        let c = course_grades("math", &items);
        assert_eq!(c.items.len(), 9, "only this course");
        let b = c.baseline.unwrap();
        let sd = (200.0_f64 / 7.0).sqrt();
        assert!((b.mean - 85.0).abs() < 1e-9 && (b.sd - sd).abs() < 1e-9);
        assert!((b.low - (85.0 - 2.0 * sd)).abs() < 1e-9 && (b.high - (85.0 + 2.0 * sd)).abs() < 1e-9);
        // EWMA starts at the first value and moves 30% toward each new one.
        assert_eq!(c.ewma[0], 80.0);
        assert!((c.ewma[1] - 83.0).abs() < 1e-9);
        assert!(c.ewma[8] < c.ewma[7], "the 60 pulls it down");
        assert_eq!(course_grades("math", &items[..7]).baseline, None, "8 items needed");
    }

    #[test]
    fn c2_practice_vs_tests_by_week() {
        let items = [
            item(1, "2026-11-10", Kind::Practice, 90.0),
            item(2, "2026-11-11", Kind::Practice, 80.0),
            item(3, "2026-11-12", Kind::Test, 60.0),
            item(4, "2026-11-03", Kind::Test, 70.0),
            item(5, "2026-11-03", Kind::Project, 100.0), // projects are in neither line
        ];
        let g = category_gap(&items, "math", d("2026-11-12"));
        assert_eq!(g.len(), 8);
        assert_eq!(g[7], GapWeek { week_start: d("2026-11-09"), practice: Some(85.0), test: Some(60.0) });
        assert_eq!(g[6], GapWeek { week_start: d("2026-11-02"), practice: None, test: Some(70.0) });
        assert_eq!(g[0].week_start, d("2026-09-21"));
    }

    #[test]
    fn c3_assisted_vs_unassisted() {
        let t = |course: &str, correct: bool, assisted: bool| FirstTry { course_id: course.into(), correct, assisted };
        let tries = [
            t("math", true, true),
            t("math", true, true),
            t("math", false, true),
            t("math", true, false),
            t("math", false, false),
        ];
        let a = assisted(&tries);
        assert_eq!(a.len(), 1);
        assert!((a[0].assisted_pct.unwrap() - 200.0 / 3.0).abs() < 1e-9);
        assert_eq!((a[0].assisted_n, a[0].unassisted_pct, a[0].unassisted_n), (3, Some(50.0), 2));
        assert_eq!(assisted(&[t("x", true, false)])[0].assisted_pct, None);
    }

    #[tokio::test]
    async fn the_loader_reads_grades_and_first_tries() {
        let pool = crate::db::open_in_memory().await.unwrap();
        let fx = crate::submissions::tests::fixture(&pool, "parent").await;
        let g = crate::grading::store::GradeInput {
            assignment_id: fx.assignment.row.id.clone(),
            score: Some(2.0),
            ..Default::default()
        };
        crate::grading::store::set(&pool, &fx.w.actor, g).await.unwrap();
        let tz = crate::household::get(&pool, &fx.w.actor.household_id).await.unwrap().tz();
        let (items, tries) = load(&pool, &fx.w.eli, tz).await.unwrap();
        assert_eq!(items.len(), 1);
        assert!((items[0].percent - 200.0 / 3.0).abs() < 1e-9, "2 of 3 points");
        assert!(tries.is_empty());
        assert!(load(&pool, &fx.w.june, tz).await.unwrap().0.is_empty());
    }
}
