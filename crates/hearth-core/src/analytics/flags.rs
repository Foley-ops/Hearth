//! Early-warning flags (PROGRESS_ANALYTICS §4). Each rule is a pure function over the metric
//! structs that returns `Fires` (with the numbers and thresholds it used, so the flag can always be
//! reproduced), `Quiet`, or `Insufficient` (not enough data to judge, with what it needs). Rules
//! compare a student only with their own history, never with a sibling.
//!
//! Thresholds are household settings; these are the defaults from §4.

use std::collections::BTreeMap;

use chrono::{Duration, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::grades::{Baseline, FirstTry, GradedItem, Kind};
use super::habits::Adherence;
use super::reading::{Book as ReadingBook, Session};
use super::textbooks::{Book as Textbook, BurnUp};
use super::{stats, week_start};
use crate::db::Pool;
use crate::{CoreResult, settings};

/// Every threshold, stored per household (`progress.flags:<household id>`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub slowdown_factor: f64,
    pub slowdown_percentile: f64,
    pub slowdown_min_sections: usize,
    pub behind_sections: i64,
    pub behind_weeks: f64,
    pub pace_drop_ratio: f64,
    pub pace_min_weeks: usize,
    pub long_book_factor: f64,
    pub long_book_min_books: usize,
    pub drift_lambda: f64,
    pub drift_sigma: f64,
    pub baseline_items: usize,
    pub cusum_h: f64,
    pub cusum_k: f64,
    pub cusum_min_items: usize,
    pub declines_in_a_row: usize,
    pub gap_points: f64,
    pub gap_weeks: i64,
    pub gap_min_tests: usize,
    pub gap_min_practice: usize,
    pub crutch_points: f64,
    pub crutch_min_each: usize,
    pub carry_weeks: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            slowdown_factor: 2.0,
            slowdown_percentile: 75.0,
            slowdown_min_sections: 5,
            behind_sections: 3,
            behind_weeks: 1.0,
            pace_drop_ratio: 0.6,
            pace_min_weeks: 8,
            long_book_factor: 2.0,
            long_book_min_books: 5,
            drift_lambda: 0.3,
            drift_sigma: 2.0,
            baseline_items: 8,
            cusum_h: 4.0,
            cusum_k: 0.5,
            cusum_min_items: 10,
            declines_in_a_row: 3,
            gap_points: 20.0,
            gap_weeks: 4,
            gap_min_tests: 3,
            gap_min_practice: 6,
            crutch_points: 25.0,
            crutch_min_each: 10,
            carry_weeks: 3,
        }
    }
}

fn settings_key(household_id: &str) -> String {
    format!("progress.flags:{household_id}")
}

/// The household's thresholds (defaults where unset).
pub async fn load_settings(pool: &Pool, household_id: &str) -> CoreResult<Settings> {
    Ok(settings::get::<Settings>(pool, &settings_key(household_id)).await?.unwrap_or_default())
}

pub async fn save_settings(pool: &Pool, household_id: &str, s: &Settings) -> CoreResult<()> {
    s.validate()?;
    settings::set(pool, &settings_key(household_id), s).await
}

impl Settings {
    /// Refuse thresholds a rule cannot work with (a zero count, a percentile over 100, NaN).
    pub fn validate(&self) -> CoreResult<()> {
        let bad = |field: &str, why: &str| Err(crate::CoreError::invalid(field, why));
        let positive = [
            ("slowdownFactor", self.slowdown_factor),
            ("behindWeeks", self.behind_weeks),
            ("longBookFactor", self.long_book_factor),
            ("driftSigma", self.drift_sigma),
            ("cusumH", self.cusum_h),
        ];
        for (f, v) in positive {
            if !v.is_finite() || v <= 0.0 {
                return bad(f, "Must be a number above 0");
            }
        }
        for (f, v) in [("cusumK", self.cusum_k), ("gapPoints", self.gap_points), ("crutchPoints", self.crutch_points)] {
            if !v.is_finite() || v < 0.0 {
                return bad(f, "Must be a number, 0 or more");
            }
        }
        for (f, v) in [("paceDropRatio", self.pace_drop_ratio), ("driftLambda", self.drift_lambda)] {
            if !v.is_finite() || v <= 0.0 || v > 1.0 {
                return bad(f, "Must be above 0 and at most 1");
            }
        }
        if !self.slowdown_percentile.is_finite() || !(0.0..=100.0).contains(&self.slowdown_percentile) {
            return bad("slowdownPercentile", "Must be a percentile from 0 to 100");
        }
        let counts = [
            ("behindSections", self.behind_sections.max(0) as usize, 1),
            ("slowdownMinSections", self.slowdown_min_sections, 3),
            ("paceMinWeeks", self.pace_min_weeks, 1),
            ("longBookMinBooks", self.long_book_min_books, 2),
            ("baselineItems", self.baseline_items, 2),
            ("cusumMinItems", self.cusum_min_items, 1),
            ("declinesInARow", self.declines_in_a_row, 1),
            ("gapWeeks", self.gap_weeks.max(0) as usize, 1),
            ("gapMinTests", self.gap_min_tests, 1),
            ("gapMinPractice", self.gap_min_practice, 1),
            ("crutchMinEach", self.crutch_min_each, 1),
            ("carryWeeks", self.carry_weeks, 2),
        ];
        for (f, v, min) in counts {
            if v < min {
                return bad(f, &format!("Must be at least {min}"));
            }
        }
        if self.pace_min_weeks > 12 {
            return bad("paceMinWeeks", "The pace rule looks at 12 weeks");
        }
        Ok(())
    }
}

/// The rules (§4).
pub const RULES: [&str; 10] = [
    "section_slowdown",
    "behind_plan",
    "reading_pace_drop",
    "long_book",
    "grade_drift",
    "slow_slide",
    "consecutive_declines",
    "practice_test_gap",
    "crutch_pattern",
    "carry_over_buildup",
];

/// A raised flag, with everything needed to reproduce it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Flag {
    pub rule: String,
    /// The chart it belongs to (A1, B1, C1, …).
    pub metric: String,
    /// What it is about: a textbook, course or subject id/name.
    pub subject: String,
    /// A sentence stating the finding.
    pub title: String,
    /// The numbers, in words.
    pub detail: String,
    /// The rule in words, with its thresholds.
    pub rule_text: String,
    /// Higher is more serious (for ranking; at most three are shown).
    pub severity: u8,
    pub numbers: Value,
    pub thresholds: Value,
    pub from: NaiveDate,
    pub to: NaiveDate,
}

/// What a rule found.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Fires(Box<Flag>),
    Quiet,
    /// Not enough data to judge: `needed` in plain words, and how much there is.
    Insufficient {
        needed: String,
        have: usize,
    },
}

impl Outcome {
    pub fn flag(self) -> Option<Flag> {
        match self {
            Outcome::Fires(f) => Some(*f),
            _ => None,
        }
    }
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

#[allow(clippy::too_many_arguments)]
fn fires(
    rule: &str,
    metric: &str,
    subject: &str,
    title: String,
    detail: String,
    rule_text: String,
    severity: u8,
    numbers: Value,
    thresholds: Value,
    from: NaiveDate,
    to: NaiveDate,
) -> Outcome {
    Outcome::Fires(Box::new(Flag {
        rule: rule.into(),
        metric: metric.into(),
        subject: subject.into(),
        title,
        detail,
        rule_text,
        severity,
        numbers,
        thresholds,
        from,
        to,
    }))
}

/// Section slowdown (B1): the latest done section took more than `factor` × the student's median
/// for the book, or the latest 3 were all above the 75th percentile. Needs 5 done sections.
pub fn section_slowdown(book: &Textbook, name: &str, s: &Settings, today: NaiveDate) -> Outcome {
    let done: Vec<(&super::textbooks::Section, f64)> =
        book.sections.iter().filter(|x| x.done).filter_map(|x| x.active_minutes.map(|m| (x, m))).collect();
    if done.len() < s.slowdown_min_sections {
        return Outcome::Insufficient {
            needed: format!("{} done sections with time recorded", s.slowdown_min_sections),
            have: done.len(),
        };
    }
    let minutes: Vec<f64> = done.iter().map(|(_, m)| *m).collect();
    let median = stats::median(&minutes).unwrap_or(0.0);
    let p75 = stats::percentile(&minutes, s.slowdown_percentile).unwrap_or(f64::MAX);
    let (last, last_min) = done[done.len() - 1];
    let latest3 = &done[done.len() - 3..];
    let dates = |xs: &[(&super::textbooks::Section, f64)]| {
        let ds: Vec<NaiveDate> =
            xs.iter().filter_map(|(x, _)| x.done_on.or(x.last_submitted).or(x.first_opened)).collect();
        (ds.iter().min().copied(), ds.iter().max().copied())
    };
    let thresholds = json!({ "factor": s.slowdown_factor, "percentile": s.slowdown_percentile, "minSections": s.slowdown_min_sections });
    let rule_text = format!(
        "section time > {} × median, or the latest 3 above the {}th percentile; {}+ sections",
        s.slowdown_factor, s.slowdown_percentile, s.slowdown_min_sections
    );
    if median > 0.0 && last_min > s.slowdown_factor * median {
        let (from, to) = dates(&done[done.len() - 1..]);
        let to = to.unwrap_or(today);
        return fires(
            "section_slowdown",
            "B1",
            &book.textbook_id,
            format!("Section {} took about {} times as long as usual", last.label, round1(last_min / median)),
            format!(
                "About {} active minutes. {name}'s typical section in {} takes {} minutes.",
                last_min.round(),
                book.title,
                median.round()
            ),
            rule_text,
            2,
            json!({ "section": last.label, "minutes": round1(last_min), "median": round1(median) }),
            thresholds,
            from.unwrap_or(to),
            to,
        );
    }
    if latest3.iter().all(|(_, m)| *m > p75) {
        let (from, to) = dates(latest3);
        let to = to.unwrap_or(today);
        let labels: Vec<&str> = latest3.iter().map(|(x, _)| x.label.as_str()).collect();
        return fires(
            "section_slowdown",
            "B1",
            &book.textbook_id,
            format!("Sections are taking longer in {}", book.title),
            format!(
                "The last 3 sections ({}) each took longer than most: {} minutes or more, against a typical {}.",
                labels.join(", "),
                p75.round(),
                median.round()
            ),
            rule_text,
            2,
            json!({ "sections": labels, "minutes": latest3.iter().map(|(_, m)| round1(*m)).collect::<Vec<_>>(), "p75": round1(p75), "median": round1(median) }),
            thresholds,
            from.unwrap_or(to),
            to,
        );
    }
    Outcome::Quiet
}

/// Behind plan (B2): done units trail the plan by `behind_sections` or `behind_weeks` of pace.
pub fn behind_plan(b: &BurnUp, title: &str, s: &Settings, today: NaiveDate) -> Outcome {
    if b.weeks.is_empty() || b.total == 0 {
        return Outcome::Insufficient { needed: "a textbook with a plan (a start date and pace)".into(), have: 0 };
    }
    if b.finished || (b.behind_by < s.behind_sections && b.behind_weeks < s.behind_weeks) {
        return Outcome::Quiet;
    }
    let unit = b.unit_kind.replace('_', " ");
    fires(
        "behind_plan",
        "B2",
        &b.textbook_id,
        format!("{} {}s behind plan in {title}", b.behind_by, unit),
        format!(
            "{} done so far and {} planned by the end of last week. That is about {} week{} of the planned pace.",
            b.done_now,
            b.planned_now,
            round1(b.behind_weeks),
            if round1(b.behind_weeks) == 1.0 { "" } else { "s" }
        ),
        format!(
            "{} or more behind the plan through last week, or {} week{} of pace; break weeks plan nothing",
            s.behind_sections,
            s.behind_weeks,
            if s.behind_weeks == 1.0 { "" } else { "s" }
        ),
        if b.behind_weeks >= 2.0 { 3 } else { 2 },
        json!({ "done": b.done_now, "planned": b.planned_now, "behindBy": b.behind_by, "behindWeeks": round1(b.behind_weeks) }),
        json!({ "sections": s.behind_sections, "weeks": s.behind_weeks }),
        *b.weeks.first().unwrap_or(&today),
        today,
    )
}

/// Reading pace drop (A2): the last 4 weeks' average chapters (or pages) per week is under
/// `ratio` × the median of the 8 weeks before. Needs sessions in `pace_min_weeks` of those 12 weeks.
pub fn reading_pace_drop(sessions: &[Session], today: NaiveDate, s: &Settings) -> Outcome {
    // The current week is not over: compare whole weeks only (12 ending last week, in one unit).
    let p = super::reading::pace(sessions, today - Duration::weeks(1), 12);
    let weeks: Vec<(NaiveDate, f64)> = p.weeks.iter().map(|w| (w.week_start, w.value)).collect();
    let first = weeks[0].0;
    let with_sessions: std::collections::BTreeSet<NaiveDate> =
        sessions.iter().filter(|x| x.on >= first && x.on < week_start(today)).map(|x| week_start(x.on)).collect();
    if with_sessions.len() < s.pace_min_weeks {
        return Outcome::Insufficient {
            needed: format!("reading logged in {} of the last 12 weeks", s.pace_min_weeks),
            have: with_sessions.len(),
        };
    }
    let prior: Vec<f64> = weeks[..8].iter().map(|(_, v)| *v).collect();
    let recent: Vec<f64> = weeks[8..].iter().map(|(_, v)| *v).collect();
    let baseline = stats::median(&prior).unwrap_or(0.0);
    let now = stats::mean(&recent).unwrap_or(0.0);
    if baseline <= 0.0 || now >= s.pace_drop_ratio * baseline {
        return Outcome::Quiet;
    }
    fires(
        "reading_pace_drop",
        "A2",
        "reading",
        "Reading has slowed down".into(),
        format!(
            "About {} {} a week over the last 4 weeks, down from a usual {}.",
            round1(now),
            p.unit,
            round1(baseline)
        ),
        format!("last 4 weeks < {}% of the previous 8 weeks' median", (s.pace_drop_ratio * 100.0).round()),
        1,
        json!({ "unit": p.unit, "recent": round1(now), "baseline": round1(baseline) }),
        json!({ "ratio": s.pace_drop_ratio, "minWeeks": s.pace_min_weeks }),
        weeks[8].0,
        today,
    )
}

/// Long book (A1): the latest finished book took more than `factor` × the rolling median of the
/// books before it, and it is not marked harder or longer. Needs 5 finished books.
pub fn long_book(books: &[ReadingBook], name: &str, s: &Settings) -> Outcome {
    let a1 = super::reading::days_to_finish(books, None);
    if a1.books.len() < s.long_book_min_books {
        return Outcome::Insufficient {
            needed: format!("{} finished books", s.long_book_min_books),
            have: a1.books.len(),
        };
    }
    let last = a1.books.last().expect("non-empty");
    let before: Vec<f64> =
        a1.books[..a1.books.len() - 1].iter().rev().take(super::reading::ROLLING).map(|b| b.days as f64).collect();
    let median = stats::median(&before).unwrap_or(0.0);
    let harder = books.iter().any(|b| b.entry_id == last.entry_id && b.harder);
    if harder || median <= 0.0 || (last.days as f64) <= s.long_book_factor * median {
        return Outcome::Quiet;
    }
    let started = books.iter().find(|b| b.entry_id == last.entry_id).map(|b| b.started_on).unwrap_or(last.finished_on);
    fires(
        "long_book",
        "A1",
        &last.entry_id,
        format!("{} took {} days", last.title, last.days),
        format!(
            "{name}'s recent books took about {} days each. If this one was harder or longer, mark it so.",
            median.round()
        ),
        format!("days to finish > {} × the recent median; {}+ books", s.long_book_factor, s.long_book_min_books),
        1,
        json!({ "book": last.title, "days": last.days, "median": round1(median) }),
        json!({ "factor": s.long_book_factor, "minBooks": s.long_book_min_books }),
        started,
        last.finished_on,
    )
}

/// The smallest spread (percentage points) a baseline is given, so that a run of near-identical
/// grades cannot turn a few points' dip into a flag.
pub const SD_FLOOR: f64 = 5.0;

/// One course's scored items in date order (mastery levels mapped to percent are for plotting only).
fn course_items<'a>(items: &'a [GradedItem], course_id: &str) -> Vec<&'a GradedItem> {
    let mut v: Vec<&GradedItem> = items.iter().filter(|i| i.course_id == course_id && !i.mapped).collect();
    v.sort_by(|a, b| (a.on, &a.assignment_id).cmp(&(b.on, &b.assignment_id)));
    v
}

/// The baseline the grade rules judge against, and the C1 chart shades: the first
/// `baseline_items` scored items of the course among `items` (this term's), mean ± `drift_sigma`
/// × sd, the sd raised to `SD_FLOOR`. `None` with too few items.
pub fn grade_baseline(items: &[GradedItem], course_id: &str, s: &Settings) -> Option<Baseline> {
    baseline_of(&course_items(items, course_id), s)
}

fn baseline_of(items: &[&GradedItem], s: &Settings) -> Option<Baseline> {
    if items.len() < s.baseline_items {
        return None;
    }
    let base: Vec<f64> = items[..s.baseline_items].iter().map(|i| i.percent).collect();
    let (mean, sd) = (stats::mean(&base)?, stats::std_dev(&base)?.max(SD_FLOOR));
    Some(Baseline {
        mean,
        sd,
        low: (mean - s.drift_sigma * sd).max(0.0),
        high: (mean + s.drift_sigma * sd).min(100.0),
        items: s.baseline_items,
    })
}

/// z-scores against the baseline (`None` when there are too few items).
fn course_z(items: &[&GradedItem], s: &Settings) -> Option<Vec<f64>> {
    let b = baseline_of(items, s)?;
    Some(stats::z_scores(&items.iter().map(|i| i.percent).collect::<Vec<_>>(), b.mean, b.sd))
}

/// Grade drift (C1): the EWMA (λ = 0.3) of z-scored grades, starting at the baseline, is below
/// −2σ. Baseline and σ come from the first 8 graded items in the course this term.
pub fn grade_drift(items: &[GradedItem], course_id: &str, course: &str, s: &Settings) -> Outcome {
    let mine = course_items(items, course_id);
    let Some(z) = course_z(&mine, s) else {
        return Outcome::Insufficient {
            needed: format!("{} graded items in the course", s.baseline_items),
            have: mine.len(),
        };
    };
    let e = stats::ewma(&z, s.drift_lambda, Some(0.0));
    let last = *e.last().unwrap_or(&0.0);
    if mine.len() <= s.baseline_items || last >= -s.drift_sigma {
        return Outcome::Quiet;
    }
    let recent: Vec<f64> = mine[mine.len().saturating_sub(4)..].iter().map(|i| round1(i.percent)).collect();
    fires(
        "grade_drift",
        "C1",
        course_id,
        format!("Grades in {course} have drifted down"),
        format!(
            "The recent trend is well below the usual range set by the first {} grades. Latest: {}.",
            s.baseline_items,
            recent.iter().map(|p| format!("{p}%")).collect::<Vec<_>>().join(", ")
        ),
        format!("EWMA (λ = {}) of z-scored grades below −{}σ of the baseline", s.drift_lambda, s.drift_sigma),
        3,
        json!({ "ewmaZ": round1(last), "recent": recent }),
        json!({ "lambda": s.drift_lambda, "sigma": s.drift_sigma, "baselineItems": s.baseline_items }),
        mine[0].on,
        mine[mine.len() - 1].on,
    )
}

/// Slow slide (C1): one-sided CUSUM on z-scores exceeds h (k = 0.5). Needs 10 graded items.
pub fn slow_slide(items: &[GradedItem], course_id: &str, course: &str, s: &Settings) -> Outcome {
    let mine = course_items(items, course_id);
    if mine.len() < s.cusum_min_items {
        return Outcome::Insufficient {
            needed: format!("{} graded items in the course", s.cusum_min_items),
            have: mine.len(),
        };
    }
    let Some(z) = course_z(&mine, s) else { return Outcome::Quiet };
    let c = stats::cusum_down(&z, s.cusum_k);
    let last = *c.last().unwrap_or(&0.0);
    if last <= s.cusum_h {
        return Outcome::Quiet;
    }
    let recent: Vec<f64> = mine[mine.len().saturating_sub(4)..].iter().map(|i| round1(i.percent)).collect();
    fires(
        "slow_slide",
        "C1",
        course_id,
        format!("Grades in {course} are slowly sliding"),
        format!(
            "No single grade stands out, but small drops have kept adding up: the running total of drops is {}, past the limit of {}. Latest: {}.",
            round1(last),
            s.cusum_h,
            recent.iter().map(|p| format!("{p}%")).collect::<Vec<_>>().join(", ")
        ),
        format!("one-sided CUSUM on z-scores > {} (k = {}); {}+ items", s.cusum_h, s.cusum_k, s.cusum_min_items),
        3,
        json!({ "cusum": round1(last), "limit": s.cusum_h, "recent": recent }),
        json!({ "h": s.cusum_h, "k": s.cusum_k, "minItems": s.cusum_min_items }),
        mine[0].on,
        mine[mine.len() - 1].on,
    )
}

/// Consecutive declines (C1): the latest graded items of one kind each scored lower than the one
/// before, `declines_in_a_row` times. Needs that many plus one items of the kind.
pub fn consecutive_declines(items: &[GradedItem], course_id: &str, course: &str, s: &Settings) -> Outcome {
    let mine = course_items(items, course_id);
    let need = s.declines_in_a_row + 1;
    let mut most = 0;
    for kind in [Kind::Test, Kind::Practice, Kind::Project] {
        let k: Vec<&&GradedItem> = mine.iter().filter(|i| i.kind == kind).collect();
        most = most.max(k.len());
        if k.len() < need {
            continue;
        }
        let tail = &k[k.len() - need..];
        if tail.windows(2).all(|w| w[1].percent < w[0].percent) {
            let kind_word = match kind {
                Kind::Test => "Test",
                Kind::Practice => "Practice",
                Kind::Project => "Project",
            };
            let pcts: Vec<f64> = tail.iter().map(|i| round1(i.percent)).collect();
            return fires(
                "consecutive_declines",
                "C1",
                course_id,
                format!("{kind_word} grades in {course} dropped {} times in a row", s.declines_in_a_row),
                format!("{} in that order.", pcts.iter().map(|p| format!("{p}%")).collect::<Vec<_>>().join(", ")),
                format!("{} graded items in a row each lower, same category", s.declines_in_a_row),
                2,
                json!({ "kind": kind_word, "percents": pcts }),
                json!({ "inARow": s.declines_in_a_row }),
                tail[0].on,
                tail[need - 1].on,
            );
        }
    }
    if most < need {
        return Outcome::Insufficient { needed: format!("{need} graded items of one kind"), have: most };
    }
    Outcome::Quiet
}

/// Practice/test gap (C2): practice accuracy − test accuracy ≥ 20 points over the last 4 weeks.
/// Needs 3 tests and 6 practice items in that time.
pub fn practice_test_gap(
    items: &[GradedItem],
    course_id: &str,
    course: &str,
    today: NaiveDate,
    s: &Settings,
) -> Outcome {
    let from = today - Duration::weeks(s.gap_weeks) + Duration::days(1);
    let recent: Vec<&GradedItem> =
        items.iter().filter(|i| i.course_id == course_id && !i.mapped && i.on >= from && i.on <= today).collect();
    let pct = |k: Kind| recent.iter().filter(|i| i.kind == k).map(|i| i.percent).collect::<Vec<_>>();
    let (practice, tests) = (pct(Kind::Practice), pct(Kind::Test));
    if tests.len() < s.gap_min_tests || practice.len() < s.gap_min_practice {
        return Outcome::Insufficient {
            needed: format!(
                "{} tests and {} practice items in {} weeks",
                s.gap_min_tests, s.gap_min_practice, s.gap_weeks
            ),
            have: tests.len().min(practice.len()),
        };
    }
    let (p, t) = (stats::mean(&practice).unwrap_or(0.0), stats::mean(&tests).unwrap_or(0.0));
    if p - t < s.gap_points {
        return Outcome::Quiet;
    }
    fires(
        "practice_test_gap",
        "C2",
        course_id,
        format!("Tests in {course} lag behind practice"),
        format!(
            "Practice averages {}% but tests average {}% over the last {} weeks.",
            p.round(),
            t.round(),
            s.gap_weeks
        ),
        format!("practice − tests ≥ {} points over {} weeks", s.gap_points, s.gap_weeks),
        2,
        json!({ "practice": round1(p), "tests": round1(t), "gap": round1(p - t) }),
        json!({ "points": s.gap_points, "weeks": s.gap_weeks, "minTests": s.gap_min_tests, "minPractice": s.gap_min_practice }),
        from,
        today,
    )
}

/// Crutch pattern (C3): assisted first-try accuracy − unassisted ≥ 25 points in a course. Needs 10
/// of each.
pub fn crutch_pattern(
    tries: &[FirstTry],
    course_id: &str,
    course: &str,
    from: NaiveDate,
    to: NaiveDate,
    s: &Settings,
) -> Outcome {
    let a = super::grades::assisted(&tries.iter().filter(|t| t.course_id == course_id).cloned().collect::<Vec<_>>());
    let Some(c) = a.first() else {
        return Outcome::Insufficient {
            needed: format!("{} assisted and {} unassisted problems", s.crutch_min_each, s.crutch_min_each),
            have: 0,
        };
    };
    if c.assisted_n < s.crutch_min_each || c.unassisted_n < s.crutch_min_each {
        return Outcome::Insufficient {
            needed: format!("{} assisted and {} unassisted problems", s.crutch_min_each, s.crutch_min_each),
            have: c.assisted_n.min(c.unassisted_n),
        };
    }
    let (ap, up) = (c.assisted_pct.unwrap_or(0.0), c.unassisted_pct.unwrap_or(0.0));
    if ap - up < s.crutch_points {
        return Outcome::Quiet;
    }
    fires(
        "crutch_pattern",
        "C3",
        course_id,
        format!("In {course}, most right answers come with hints"),
        format!("{}% right on the first try with the hint tutor, {}% without.", ap.round(), up.round()),
        format!("assisted − unassisted ≥ {} points; {}+ of each", s.crutch_points, s.crutch_min_each),
        2,
        json!({ "assisted": round1(ap), "unassisted": round1(up), "assistedN": c.assisted_n, "unassistedN": c.unassisted_n }),
        json!({ "points": s.crutch_points, "minEach": s.crutch_min_each }),
        from,
        to,
    )
}

/// Carry-over build-up (D1): a subject's carry-overs rose every week for the last 3 whole weeks.
pub fn carry_over_buildup(adherence: &[Adherence], today: NaiveDate, s: &Settings) -> Vec<Outcome> {
    let this_week = week_start(today);
    adherence
        .iter()
        .map(|a| {
            let whole: Vec<(NaiveDate, i64)> =
                a.weeks.iter().filter(|w| w.week_start < this_week).map(|w| (w.week_start, w.carry_overs)).collect();
            if whole.len() < s.carry_weeks {
                return Outcome::Insufficient {
                    needed: format!("{} whole weeks of schedule", s.carry_weeks),
                    have: whole.len(),
                };
            }
            let tail = &whole[whole.len() - s.carry_weeks..];
            if !tail.windows(2).all(|w| w[1].1 > w[0].1) {
                return Outcome::Quiet;
            }
            let counts: Vec<i64> = tail.iter().map(|(_, c)| *c).collect();
            fires(
                "carry_over_buildup",
                "D1",
                &a.subject,
                format!("Unfinished {} is piling up", a.subject),
                format!(
                    "Blocks left undone rose {} weeks running: {}.",
                    s.carry_weeks,
                    counts.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(", ")
                ),
                format!("carry-overs rise {} weeks in a row", s.carry_weeks),
                1,
                json!({ "subject": a.subject, "counts": counts }),
                json!({ "weeks": s.carry_weeks }),
                tail[0].0,
                tail[tail.len() - 1].0 + Duration::days(6),
            )
        })
        .collect()
}

/// Rank flags: most severe first, then newest.
pub fn rank(mut flags: Vec<Flag>) -> Vec<Flag> {
    flags.sort_by(|a, b| b.severity.cmp(&a.severity).then(b.to.cmp(&a.to)).then(a.rule.cmp(&b.rule)));
    flags
}

/// Group a student's flags by rule (for the settings screen and tests).
pub fn by_rule(flags: &[Flag]) -> BTreeMap<&str, usize> {
    let mut m = BTreeMap::new();
    for f in flags {
        *m.entry(f.rule.as_str()).or_insert(0) += 1;
    }
    m
}

#[cfg(test)]
mod tests {
    use super::super::habits::AdherenceWeek;
    use super::super::textbooks::Section;
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }
    fn s() -> Settings {
        Settings::default()
    }
    fn fired(o: &Outcome) -> bool {
        matches!(o, Outcome::Fires(_))
    }
    fn insufficient(o: &Outcome) -> bool {
        matches!(o, Outcome::Insufficient { .. })
    }

    // ---- section slowdown
    fn tb(minutes: &[f64]) -> Textbook {
        Textbook {
            textbook_id: "tb".into(),
            title: "Prealgebra".into(),
            started_on: Some(d("2026-09-01")),
            pace_per_week: 3,
            unit_kind: "section".into(),
            sections: minutes
                .iter()
                .enumerate()
                .map(|(i, m)| Section {
                    node_id: format!("s{i}"),
                    label: format!("4.{}", i + 1),
                    done: true,
                    done_on: Some(d("2026-09-01") + Duration::days(i as i64 * 2)),
                    active_minutes: Some(*m),
                    first_opened: None,
                    last_submitted: None,
                    first_try_correct: 0,
                    first_try_total: 0,
                })
                .collect(),
            breaks: vec![],
        }
    }

    #[test]
    fn section_slowdown_fires_quiet_and_insufficient() {
        // Median of 40, 42, 38, 41, 96 is 41; 96 > 2 × 41.
        let f = section_slowdown(&tb(&[40.0, 42.0, 38.0, 41.0, 96.0]), "Eli", &s(), d("2026-11-12")).flag().unwrap();
        assert_eq!(f.title, "Section 4.5 took about 2.3 times as long as usual");
        assert!(f.detail.contains("Eli's typical section in Prealgebra takes 41 minutes"), "{}", f.detail);
        assert_eq!(f.numbers["median"], 41.0);
        assert_eq!(f.thresholds["factor"], 2.0);
        // The latest three above the 75th percentile (but none twice the median).
        let usual = [30.0, 31.0, 29.0, 30.0, 30.0, 32.0, 31.0, 29.0, 30.0, 50.0, 52.0, 54.0];
        let f = section_slowdown(&tb(&usual), "Eli", &s(), d("2026-11-12")).flag().unwrap();
        assert_eq!(f.title, "Sections are taking longer in Prealgebra");
        assert!(!fired(&section_slowdown(&tb(&[40.0, 42.0, 38.0, 41.0, 45.0]), "Eli", &s(), d("2026-11-12"))));
        assert!(insufficient(&section_slowdown(&tb(&[40.0, 42.0, 38.0, 90.0]), "Eli", &s(), d("2026-11-12"))));
    }

    // ---- behind plan
    fn burn(behind_by: i64, behind_weeks: f64, finished: bool) -> BurnUp {
        BurnUp {
            textbook_id: "tb".into(),
            unit_kind: "section".into(),
            total: 30,
            weeks: vec![d("2026-10-05"), d("2026-10-12")],
            planned: vec![3, 6],
            done: vec![2, 6 - behind_by],
            planned_now: 3,
            done_now: 3 - behind_by,
            behind_by,
            behind_weeks,
            projection: None,
            finished,
        }
    }

    #[test]
    fn behind_plan_fires_quiet_and_insufficient() {
        let f = behind_plan(&burn(3, 1.0, false), "Prealgebra", &s(), d("2026-10-14")).flag().unwrap();
        assert_eq!(f.title, "3 sections behind plan in Prealgebra");
        assert_eq!(f.severity, 2);
        assert!(fired(&behind_plan(&burn(2, 1.0, false), "P", &s(), d("2026-10-14"))), "a week of pace");
        assert!(!fired(&behind_plan(&burn(2, 0.7, false), "P", &s(), d("2026-10-14"))));
        assert!(!fired(&behind_plan(&burn(5, 2.0, true), "P", &s(), d("2026-10-14"))), "finished books are not behind");
        let empty = BurnUp { weeks: vec![], total: 0, ..burn(0, 0.0, false) };
        assert!(insufficient(&behind_plan(&empty, "P", &s(), d("2026-10-14"))));
    }

    // ---- reading pace drop
    fn weekly(chapters: &[i64], today: NaiveDate) -> Vec<Session> {
        // One session per whole week before this one, oldest first.
        let last = week_start(today) - Duration::weeks(1);
        let n = chapters.len() as i64;
        chapters
            .iter()
            .enumerate()
            .map(|(i, c)| Session {
                on: last - Duration::weeks(n - 1 - i as i64) + Duration::days(1),
                minutes: Some(20),
                pages: None,
                chapters: Some(*c),
                read_together: false,
            })
            .collect()
    }

    #[test]
    fn reading_pace_drop_fires_quiet_and_insufficient() {
        let today = d("2026-11-12");
        let f = reading_pace_drop(&weekly(&[5, 5, 6, 5, 4, 5, 6, 5, 2, 2, 3, 2], today), today, &s()).flag().unwrap();
        assert_eq!(f.title, "Reading has slowed down");
        assert_eq!((f.numbers["recent"].as_f64(), f.numbers["baseline"].as_f64()), (Some(2.3), Some(5.0)));
        assert!(!fired(&reading_pace_drop(&weekly(&[5, 5, 6, 5, 4, 5, 6, 5, 4, 5, 4, 5], today), today, &s())));
        assert!(insufficient(&reading_pace_drop(&weekly(&[5, 5, 5, 1, 1], today), today, &s())));
    }

    // ---- long book
    fn rb(id: &str, start: &str, finish: &str, harder: bool) -> ReadingBook {
        ReadingBook {
            entry_id: id.into(),
            title: format!("Book {id}"),
            started_on: d(start),
            finished_on: Some(d(finish)),
            status: "finished".into(),
            read_together: false,
            harder,
        }
    }

    #[test]
    fn long_book_fires_quiet_insufficient_and_respects_harder() {
        let mut books = vec![
            rb("a", "2026-08-01", "2026-08-10", false),
            rb("b", "2026-08-11", "2026-08-20", false),
            rb("c", "2026-08-21", "2026-08-30", false),
            rb("d", "2026-09-01", "2026-09-10", false),
            rb("e", "2026-09-11", "2026-10-20", false), // 40 days vs 10
        ];
        let f = long_book(&books, "Eli", &s()).flag().unwrap();
        assert_eq!((f.title.as_str(), f.numbers["median"].as_f64()), ("Book e took 40 days", Some(10.0)));
        books[4].harder = true;
        assert!(!fired(&long_book(&books, "Eli", &s())), "marked harder");
        books[4] = rb("e", "2026-09-11", "2026-09-25", false); // 15 days
        assert!(!fired(&long_book(&books, "Eli", &s())));
        assert!(insufficient(&long_book(&books[..4], "Eli", &s())));
    }

    // ---- grades
    fn g(n: usize, percent: f64, kind: Kind) -> GradedItem {
        GradedItem {
            assignment_id: format!("a{n:02}"),
            course_id: "math".into(),
            title: format!("Item {n}"),
            kind,
            percent,
            mapped: false,
            on: d("2026-09-01") + Duration::days(n as i64),
        }
    }
    fn series(ps: &[f64]) -> Vec<GradedItem> {
        ps.iter().enumerate().map(|(i, p)| g(i, *p, Kind::Practice)).collect()
    }
    const BASE: [f64; 8] = [85.0, 88.0, 90.0, 86.0, 84.0, 89.0, 87.0, 91.0];

    #[test]
    fn grade_drift_fires_quiet_and_insufficient() {
        let mut drop = BASE.to_vec();
        drop.extend([60.0, 58.0, 55.0, 57.0]);
        let f = grade_drift(&series(&drop), "math", "Math 5", &s()).flag().unwrap();
        assert_eq!(f.title, "Grades in Math 5 have drifted down");
        assert!(f.numbers["ewmaZ"].as_f64().unwrap() < -2.0);
        let mut steady = BASE.to_vec();
        steady.extend([86.0, 88.0, 87.0]);
        assert!(!fired(&grade_drift(&series(&steady), "math", "Math 5", &s())));
        assert!(insufficient(&grade_drift(&series(&BASE[..7]), "math", "Math 5", &s())));
    }

    #[test]
    fn slow_slide_fires_quiet_and_insufficient() {
        // Baseline mean 87.5; its sd (≈ 2.4) is raised to the 5-point floor. 78 is z = −1.9, so the
        // CUSUM grows by 1.4 a step and passes 4 on the third.
        let mut slide = BASE.to_vec();
        slide.extend([78.0, 78.0, 78.0, 78.0, 78.0]);
        let f = slow_slide(&series(&slide), "math", "Math 5", &s()).flag().unwrap();
        assert!(f.detail.contains("past the limit of 4") && f.detail.contains("Latest: 78%"), "{}", f.detail);
        assert_eq!(f.numbers["limit"], 4.0);
        let mut steady = BASE.to_vec();
        steady.extend([87.0, 88.0]);
        assert!(!fired(&slow_slide(&series(&steady), "math", "Math 5", &s())));
        let mut nine = BASE.to_vec();
        nine.push(87.0);
        assert!(insufficient(&slow_slide(&series(&nine), "math", "Math 5", &s())));
    }

    #[test]
    fn the_chart_band_is_the_baseline_the_rules_use() {
        // 80, 90 alternating: mean 85, sample sd = sqrt(200/7) ≈ 5.35 (above the floor); ±2σ.
        let mut items: Vec<GradedItem> =
            (0..8).map(|n| g(n, if n % 2 == 0 { 80.0 } else { 90.0 }, Kind::Practice)).collect();
        items.push(GradedItem { mapped: true, ..g(8, 25.0, Kind::Practice) });
        let b = grade_baseline(&items, "math", &s()).unwrap();
        let sd = (200.0_f64 / 7.0).sqrt();
        assert!((b.mean - 85.0).abs() < 1e-9 && (b.sd - sd).abs() < 1e-9);
        assert!((b.low - (85.0 - 2.0 * sd)).abs() < 1e-9 && (b.high - (85.0 + 2.0 * sd)).abs() < 1e-9);
        assert_eq!(b.items, 8);
        // No spread: the floor.
        let flat: Vec<GradedItem> = (0..8).map(|n| g(n, 100.0, Kind::Practice)).collect();
        let b = grade_baseline(&flat, "math", &s()).unwrap();
        assert_eq!((b.sd, b.low, b.high), (SD_FLOOR, 90.0, 100.0));
        assert_eq!(grade_baseline(&items[..7], "math", &s()), None, "8 scored items needed");
    }

    #[test]
    fn settings_refuse_thresholds_a_rule_cannot_use() {
        assert!(Settings::default().validate().is_ok());
        let bad = [
            Settings { carry_weeks: 0, ..Settings::default() },
            Settings { carry_weeks: 1, ..Settings::default() },
            Settings { slowdown_min_sections: 2, ..Settings::default() },
            Settings { slowdown_percentile: 150.0, ..Settings::default() },
            Settings { drift_sigma: f64::NAN, ..Settings::default() },
            Settings { baseline_items: 0, ..Settings::default() },
            Settings { pace_min_weeks: 13, ..Settings::default() },
            Settings { gap_weeks: 0, ..Settings::default() },
            Settings { pace_drop_ratio: 0.0, ..Settings::default() },
        ];
        for s in bad {
            assert!(s.validate().is_err(), "{s:?}");
        }
    }

    #[test]
    fn a_few_points_off_a_perfect_run_stays_quiet() {
        // Eight 100s have no spread; the 5-point floor keeps two 95s from looking like a slide.
        let mut perfect = vec![100.0; 8];
        perfect.extend([95.0, 95.0]);
        assert!(!fired(&grade_drift(&series(&perfect), "math", "Math 5", &s())));
        assert!(!fired(&slow_slide(&series(&perfect), "math", "Math 5", &s())));
    }

    #[test]
    fn mastery_levels_are_not_scored() {
        // Mapped mastery levels (25/50/75/100) are for plotting; they never count toward a flag.
        let mut drop = BASE.to_vec();
        drop.extend([60.0, 58.0, 55.0, 57.0]);
        let items: Vec<GradedItem> = series(&drop).into_iter().map(|i| GradedItem { mapped: true, ..i }).collect();
        assert!(insufficient(&grade_drift(&items, "math", "Math 5", &s())));
        let mut gap: Vec<GradedItem> =
            (0..6).map(|n| GradedItem { mapped: true, ..g(n, 100.0, Kind::Practice) }).collect();
        gap.extend((6..9).map(|n| g(n, 70.0, Kind::Test)));
        assert!(insufficient(&practice_test_gap(&gap, "math", "Math 5", d("2026-09-20"), &s())));
    }

    #[test]
    fn consecutive_declines_fires_quiet_and_insufficient() {
        let items = [
            g(1, 95.0, Kind::Test),
            g(2, 90.0, Kind::Practice),
            g(3, 88.0, Kind::Test),
            g(4, 81.0, Kind::Test),
            g(5, 70.0, Kind::Test),
        ];
        let f = consecutive_declines(&items, "math", "Math 5", &s()).flag().unwrap();
        assert_eq!(f.title, "Test grades in Math 5 dropped 3 times in a row");
        let up = [g(1, 70.0, Kind::Test), g(2, 80.0, Kind::Test), g(3, 75.0, Kind::Test), g(4, 85.0, Kind::Test)];
        assert!(!fired(&consecutive_declines(&up, "math", "Math 5", &s())));
        assert!(insufficient(&consecutive_declines(&up[..3], "math", "Math 5", &s())));
    }

    #[test]
    fn practice_test_gap_fires_quiet_and_insufficient() {
        let today = d("2026-09-20");
        let mut items: Vec<GradedItem> = (0..6).map(|n| g(n, 95.0, Kind::Practice)).collect();
        items.extend((6..9).map(|n| g(n, 70.0, Kind::Test)));
        let f = practice_test_gap(&items, "math", "Math 5", today, &s()).flag().unwrap();
        assert_eq!((f.numbers["practice"].as_f64(), f.numbers["tests"].as_f64()), (Some(95.0), Some(70.0)));
        let close: Vec<GradedItem> = items
            .iter()
            .map(|i| GradedItem { percent: if i.kind == Kind::Test { 85.0 } else { 95.0 }, ..i.clone() })
            .collect();
        assert!(!fired(&practice_test_gap(&close, "math", "Math 5", today, &s())));
        assert!(insufficient(&practice_test_gap(&items[..8], "math", "Math 5", today, &s())));
    }

    #[test]
    fn crutch_pattern_fires_quiet_and_insufficient() {
        let t = |correct: bool, assisted: bool| FirstTry { course_id: "math".into(), correct, assisted };
        let mut tries: Vec<FirstTry> = (0..10).map(|i| t(i < 9, true)).collect(); // 90% with help
        tries.extend((0..10).map(|i| t(i < 5, false))); // 50% without
        let (a, b) = (d("2026-09-01"), d("2026-09-30"));
        assert!(fired(&crutch_pattern(&tries, "math", "Math 5", a, b, &s())));
        let even: Vec<FirstTry> = tries.iter().map(|x| FirstTry { correct: true, ..x.clone() }).collect();
        assert!(!fired(&crutch_pattern(&even, "math", "Math 5", a, b, &s())));
        assert!(insufficient(&crutch_pattern(&tries[..15], "math", "Math 5", a, b, &s())));
    }

    #[test]
    fn carry_over_buildup_fires_quiet_and_insufficient() {
        let a = |counts: &[i64]| Adherence {
            subject: "Math".into(),
            weeks: counts
                .iter()
                .enumerate()
                .map(|(i, c)| AdherenceWeek {
                    week_start: d("2026-10-12") + Duration::weeks(i as i64),
                    planned_hours: 5.0,
                    done_hours: 4.0,
                    carry_overs: *c,
                })
                .collect(),
        };
        let today = d("2026-11-12"); // week of Nov 9; whole weeks end with Nov 2
        // Weeks Oct 12, 19, 26, Nov 2, Nov 9 (current, ignored).
        let o = carry_over_buildup(&[a(&[0, 1, 2, 4, 0])], today, &s());
        let f = o[0].clone().flag().unwrap();
        assert_eq!(f.title, "Unfinished Math is piling up");
        assert_eq!(f.numbers["counts"], json!([1, 2, 4]));
        assert!(!fired(&carry_over_buildup(&[a(&[0, 3, 2, 4, 9])], today, &s())[0]));
        assert!(insufficient(&carry_over_buildup(&[a(&[3, 4])], d("2026-10-22"), &s())[0]));
    }

    #[test]
    fn ranking_and_settings() {
        let f = |rule: &str, severity: u8, to: &str| Flag {
            rule: rule.into(),
            metric: "X".into(),
            subject: "s".into(),
            title: rule.into(),
            detail: String::new(),
            rule_text: String::new(),
            severity,
            numbers: json!({}),
            thresholds: json!({}),
            from: d(to),
            to: d(to),
        };
        let r = rank(vec![
            f("long_book", 1, "2026-11-01"),
            f("grade_drift", 3, "2026-10-01"),
            f("behind_plan", 2, "2026-11-10"),
        ]);
        assert_eq!(r.iter().map(|x| x.rule.as_str()).collect::<Vec<_>>(), ["grade_drift", "behind_plan", "long_book"]);
        // Partial settings fill in from the defaults.
        let s: Settings = serde_json::from_value(json!({ "gapPoints": 15.0 })).unwrap();
        assert_eq!((s.gap_points, s.crutch_points), (15.0, 25.0));
        assert_eq!(RULES.len(), 10);
    }

    #[tokio::test]
    async fn settings_are_per_household_with_defaults() {
        let pool = crate::db::open_in_memory().await.unwrap();
        assert_eq!(load_settings(&pool, "h1").await.unwrap(), Settings::default());
        save_settings(&pool, "h1", &Settings { gap_points: 30.0, ..Default::default() }).await.unwrap();
        assert_eq!(load_settings(&pool, "h1").await.unwrap().gap_points, 30.0);
        assert_eq!(load_settings(&pool, "h2").await.unwrap().gap_points, 20.0);
    }
}
