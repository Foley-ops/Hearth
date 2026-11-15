//! Grade metrics C1–C3 (PROGRESS_ANALYTICS §3).
//!
//! - C1 grades over time per course: one mark per graded item, shaped by kind (test, practice,
//!   project), an EWMA line (λ = 0.3), and the normal band: the same baseline the grade flags
//!   judge against (`flags::grade_baseline`: the first 8 scored items this term, mean ± 2σ);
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
    /// The flags' baseline for this course this term (`flags::grade_baseline`).
    pub baseline: Option<Baseline>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Baseline {
    pub mean: f64,
    /// At least `flags::SD_FLOOR`.
    pub sd: f64,
    /// The shaded band: mean ± σ × sd (clamped to 0–100).
    pub low: f64,
    pub high: f64,
    /// How many items it was taken from.
    pub items: usize,
}

pub const LAMBDA: f64 = 0.3;

/// C1: the course's items in date order with their EWMA, and `baseline` (from
/// `flags::grade_baseline` over this term's items) as the band.
pub fn course_grades(course_id: &str, items: &[GradedItem], baseline: Option<Baseline>) -> CourseGrades {
    let mut mine: Vec<GradedItem> = items.iter().filter(|i| i.course_id == course_id).cloned().collect();
    mine.sort_by(|a, b| (a.on, &a.assignment_id).cmp(&(b.on, &b.assignment_id)));
    let ewma = stats::ewma(&mine.iter().map(|i| i.percent).collect::<Vec<_>>(), LAMBDA, None);
    CourseGrades { course_id: course_id.into(), items: mine, ewma, baseline }
}

/// C2: one week's means by kind.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GapWeek {
    pub week_start: NaiveDate,
    pub practice: Option<f64>,
    pub test: Option<f64>,
    /// The week's practice or test mean counts a mastery level mapped to percent, so the card's
    /// note says so.
    pub mapped: bool,
}

pub const GAP_WEEKS: i64 = 8;

/// C2: mean practice and test percent per week for the 8 weeks ending this week. Items after
/// `today` (the range end, or a future-dated item) are left out, as in `category_mean`, so the
/// headline and the lines cover the same dates. Mastery-mapped items are drawn here but left out
/// of the headline; a week whose practice or test mean counts one says so (`mapped`).
pub fn category_gap(items: &[GradedItem], course_id: &str, today: NaiveDate) -> Vec<GapWeek> {
    let last = week_start(today);
    (0..GAP_WEEKS)
        .rev()
        .map(|i| {
            let w = last - Duration::weeks(i);
            let of = |k: Kind| {
                items
                    .iter()
                    .filter(move |g| g.course_id == course_id && g.kind == k && week_start(g.on) == w && g.on <= today)
            };
            let mean = |k: Kind| stats::mean(&of(k).map(|g| g.percent).collect::<Vec<_>>());
            let mapped = of(Kind::Practice).chain(of(Kind::Test)).any(|g| g.mapped);
            GapWeek { week_start: w, practice: mean(Kind::Practice), test: mean(Kind::Test), mapped }
        })
        .collect()
}

/// C2's headline: mean practice and test percent over every scored item in the same 8 weeks (each
/// item counts once, so a busy week weighs more than a light one), with how many items each mean
/// has. Mastery levels mapped to percent are left out, as in `flags::practice_test_gap`: they are
/// drawn on the weekly lines but never stated as accuracy (ADR-073).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GapMean {
    pub practice: Option<f64>,
    pub practice_n: usize,
    pub test: Option<f64>,
    pub test_n: usize,
}

pub fn category_mean(items: &[GradedItem], course_id: &str, today: NaiveDate) -> GapMean {
    let from = week_start(today) - Duration::weeks(GAP_WEEKS - 1);
    let of = |k: Kind| {
        items
            .iter()
            .filter(|g| g.course_id == course_id && g.kind == k && !g.mapped && g.on >= from && g.on <= today)
            .map(|g| g.percent)
            .collect::<Vec<_>>()
    };
    let (p, t) = (of(Kind::Practice), of(Kind::Test));
    GapMean { practice: stats::mean(&p), practice_n: p.len(), test: stats::mean(&t), test_n: t.len() }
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
    fn c1_ewma() {
        // Eight items: 80, 90 alternating (the band is tested with the flags' baseline).
        let mut items: Vec<GradedItem> = (0..8)
            .map(|n| item(n, &format!("2026-09-{:02}", n + 1), Kind::Practice, if n % 2 == 0 { 80.0 } else { 90.0 }))
            .collect();
        items.push(item(8, "2026-09-10", Kind::Test, 60.0));
        items.push(GradedItem { course_id: "reading".into(), ..item(9, "2026-09-11", Kind::Test, 10.0) });
        let c = course_grades("math", &items, None);
        assert_eq!(c.items.len(), 9, "only this course");
        // EWMA starts at the first value and moves 30% toward each new one.
        assert_eq!(c.ewma[0], 80.0);
        assert!((c.ewma[1] - 83.0).abs() < 1e-9);
        assert!(c.ewma[8] < c.ewma[7], "the 60 pulls it down");
    }

    #[test]
    fn c2_practice_vs_tests_by_week() {
        let items = [
            item(1, "2026-11-10", Kind::Practice, 90.0),
            item(2, "2026-11-11", Kind::Practice, 80.0),
            item(3, "2026-11-12", Kind::Test, 60.0),
            item(4, "2026-11-03", Kind::Test, 70.0),
            item(5, "2026-11-03", Kind::Project, 100.0), // projects are in neither line
            item(6, "2026-11-13", Kind::Test, 0.0),      // after `today`, in the same week: left out
        ];
        let g = category_gap(&items, "math", d("2026-11-12"));
        assert_eq!(g.len(), 8);
        assert_eq!(
            g[7],
            GapWeek { week_start: d("2026-11-09"), practice: Some(85.0), test: Some(60.0), mapped: false }
        );
        assert_eq!(g[6], GapWeek { week_start: d("2026-11-02"), practice: None, test: Some(70.0), mapped: false });
        assert_eq!(g[0].week_start, d("2026-09-21"));
        assert!(g.iter().all(|w| !w.mapped), "no item is mastery-mapped");
    }

    #[test]
    fn c2_weeks_say_which_hold_mastery_levels() {
        let mapped = |n: usize, on: &str, kind: Kind| GradedItem { mapped: true, ..item(n, on, kind, 75.0) };
        let items = [
            item(1, "2026-11-10", Kind::Practice, 90.0),
            mapped(2, "2026-11-03", Kind::Practice), // on the practice line
            mapped(3, "2026-10-27", Kind::Test),     // on the quiz line
            item(4, "2026-10-27", Kind::Test, 85.0),
            mapped(5, "2026-10-20", Kind::Project), // projects are in neither line
            mapped(6, "2026-11-13", Kind::Test),    // after `today`: not drawn, so not counted
            mapped(7, "2026-09-20", Kind::Practice), // the Sunday before the first shown week
            GradedItem { course_id: "reading".into(), ..mapped(8, "2026-10-13", Kind::Practice) },
        ];
        let g = category_gap(&items, "math", d("2026-11-12"));
        let weeks: Vec<NaiveDate> = g.iter().filter(|w| w.mapped).map(|w| w.week_start).collect();
        assert_eq!(weeks, [d("2026-10-26"), d("2026-11-02")]);
        // A mapped week's mean still counts the level as its percent.
        assert_eq!((g[5].test, g[5].mapped), (Some(80.0), true));
        assert_eq!((g[7].practice, g[7].mapped), (Some(90.0), false));
        // The summary and the C2 metric carry it to the card as `mapped`.
        let wire = serde_json::to_value(&g[5]).unwrap();
        assert_eq!(
            wire,
            serde_json::json!({ "weekStart": "2026-10-26", "practice": null, "test": 80.0, "mapped": true })
        );
    }

    #[test]
    fn c2_headline_and_lines_cover_the_same_items() {
        // A range that ends on a Wednesday, with a later item that week and one dated in the future.
        // No item is mastery-mapped: those are on the lines but not in the headline (next test).
        let items = [
            item(1, "2026-11-10", Kind::Practice, 90.0),
            item(2, "2026-11-11", Kind::Test, 70.0),
            item(3, "2026-11-13", Kind::Test, 10.0),
            item(4, "2026-11-14", Kind::Practice, 10.0),
        ];
        let today = d("2026-11-11");
        let last = category_gap(&items, "math", today)[7].clone();
        let m = category_mean(&items, "math", today);
        assert_eq!((last.practice, last.test), (Some(90.0), Some(70.0)));
        assert_eq!((m.practice, m.test), (last.practice, last.test));
        assert_eq!((m.practice_n, m.test_n), (1, 1));
    }

    #[test]
    fn c2_mean_leaves_out_mastery_levels() {
        // Four practice worksheets graded at mastery level 4 (drawn as 100%) and two quizzes at 70%.
        let mapped = |n: usize, on: &str| GradedItem { mapped: true, ..item(n, on, Kind::Practice, 100.0) };
        let items = [
            mapped(1, "2026-10-20"),
            mapped(2, "2026-10-27"),
            mapped(3, "2026-11-03"),
            mapped(4, "2026-11-10"),
            item(5, "2026-10-28", Kind::Test, 70.0),
            item(6, "2026-11-11", Kind::Test, 70.0),
        ];
        let today = d("2026-11-12");
        let m = category_mean(&items, "math", today);
        assert_eq!(m, GapMean { practice: None, practice_n: 0, test: Some(70.0), test_n: 2 });
        // The weekly lines still draw them.
        assert_eq!(category_gap(&items, "math", today)[7].practice, Some(100.0));
        // A scored practice item next to them is the only one the headline counts.
        let mut more = items.to_vec();
        more.push(item(7, "2026-11-12", Kind::Practice, 80.0));
        let m = category_mean(&more, "math", today);
        assert_eq!((m.practice, m.practice_n), (Some(80.0), 1));
    }

    #[test]
    fn c2_mean_counts_each_item_once_over_the_8_weeks() {
        let items = [
            item(1, "2026-11-10", Kind::Practice, 90.0),
            item(2, "2026-11-11", Kind::Practice, 80.0),
            item(3, "2026-11-12", Kind::Test, 60.0),
            item(4, "2026-11-03", Kind::Practice, 70.0),
            item(5, "2026-11-03", Kind::Project, 100.0), // projects are in neither mean
            item(6, "2026-09-20", Kind::Test, 10.0),     // the Sunday before the first shown week
            GradedItem { course_id: "reading".into(), ..item(7, "2026-11-10", Kind::Test, 0.0) },
        ];
        let m = category_mean(&items, "math", d("2026-11-12"));
        // (90 + 80 + 70) / 3 = 80, not the mean of the weekly means (85 and 70, so 77.5).
        assert_eq!(m, GapMean { practice: Some(80.0), practice_n: 3, test: Some(60.0), test_n: 1 });
        let none = category_mean(&items[..2], "math", d("2026-11-12"));
        assert_eq!((none.test, none.test_n), (None, 0));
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
