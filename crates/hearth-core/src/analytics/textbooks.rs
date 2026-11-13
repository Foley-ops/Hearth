//! Textbook metrics B1–B3 (PROGRESS_ANALYTICS §3).
//!
//! - B1 time per section in book order: about how many active minutes (from the portal heartbeat)
//!   and how many calendar days (first opened to last submitted), with the middle half of the
//!   student's section times in this book as a band;
//! - B2 plan vs actual: planned and done sections per week, cumulative, and a projected finish
//!   from the recent median pace with an early/late interval from its spread;
//! - B3 mastery map: first-try accuracy per section, in bands, gray when there is no data.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Duration, NaiveDate};
use chrono_tz::Tz;
use serde::Serialize;

use super::{stats, week_start};
use crate::CoreResult;
use crate::auth::Actor;
use crate::books::projection::units;
use crate::books::structure::{Node, nodes};
use crate::db::Pool;

/// One work unit of a book (its sections, else lesson steps, page ranges or chapters).
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub node_id: String,
    pub label: String,
    pub done: bool,
    /// When it was (last) marked done, if known.
    pub done_on: Option<NaiveDate>,
    /// Active minutes on its assignments (`None` when none were recorded).
    pub active_minutes: Option<f64>,
    pub first_opened: Option<NaiveDate>,
    pub last_submitted: Option<NaiveDate>,
    /// First-try results on its auto-checked problems.
    pub first_try_correct: i64,
    pub first_try_total: i64,
}

/// A student's textbook, sections in book order.
#[derive(Debug, Clone, PartialEq)]
pub struct Book {
    pub textbook_id: String,
    pub title: String,
    pub started_on: Option<NaiveDate>,
    pub pace_per_week: i64,
    pub unit_kind: String,
    pub sections: Vec<Section>,
    /// The household's term breaks: a week whose school days all fall in one plans nothing.
    pub breaks: Vec<(NaiveDate, NaiveDate)>,
}

/// Monday to Friday of the week starting `w` are all in a break.
pub fn no_school_week(w: NaiveDate, breaks: &[(NaiveDate, NaiveDate)]) -> bool {
    (0..5).all(|i| {
        let d = w + Duration::days(i);
        breaks.iter().any(|(a, b)| *a <= d && d <= *b)
    })
}

/// B1: one section's time.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SectionTime {
    pub node_id: String,
    pub label: String,
    pub done: bool,
    pub active_minutes: Option<f64>,
    pub calendar_days: Option<i64>,
}

/// B1: time per section, with the student's usual range for this book.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SectionTimes {
    pub textbook_id: String,
    pub title: String,
    pub sections: Vec<SectionTime>,
    /// Over done sections with recorded time.
    pub median: Option<f64>,
    pub p25: Option<f64>,
    pub p75: Option<f64>,
    /// How many done sections the band is based on.
    pub sample: usize,
}

/// Active minutes of the done sections that have them, in book order.
pub fn done_minutes(book: &Book) -> Vec<f64> {
    book.sections.iter().filter(|s| s.done).filter_map(|s| s.active_minutes).collect()
}

pub fn section_times(book: &Book) -> SectionTimes {
    let sections = book
        .sections
        .iter()
        .map(|s| SectionTime {
            node_id: s.node_id.clone(),
            label: s.label.clone(),
            done: s.done,
            active_minutes: s.active_minutes,
            calendar_days: match (s.first_opened, s.last_submitted) {
                (Some(a), Some(b)) if b >= a => Some((b - a).num_days() + 1),
                _ => None,
            },
        })
        .collect();
    let m = done_minutes(book);
    SectionTimes {
        textbook_id: book.textbook_id.clone(),
        title: book.title.clone(),
        sections,
        median: stats::median(&m),
        p25: stats::percentile(&m, 25.0),
        p75: stats::percentile(&m, 75.0),
        sample: m.len(),
    }
}

/// B2: a projected finish.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Projection {
    /// At the recent median pace.
    pub likely: NaiveDate,
    /// At the faster end of recent weeks (75th percentile pace).
    pub early: NaiveDate,
    /// At the slower end (25th percentile); `None` when that pace is zero.
    pub late: Option<NaiveDate>,
    /// Sections per week used for `likely`.
    pub pace: f64,
}

/// B2: plan vs actual.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BurnUp {
    pub textbook_id: String,
    pub unit_kind: String,
    pub total: i64,
    pub weeks: Vec<NaiveDate>,
    /// Cumulative planned units at the end of each week.
    pub planned: Vec<i64>,
    /// Cumulative done units at the end of each week.
    pub done: Vec<i64>,
    /// Planned through the last whole week (the current week is not over yet).
    pub planned_now: i64,
    /// Done so far, this week included.
    pub done_now: i64,
    /// `planned_now` minus `done_now` (positive means behind).
    pub behind_by: i64,
    /// Weeks of planned pace the student is behind (behind_by / pace).
    pub behind_weeks: f64,
    pub projection: Option<Projection>,
    pub finished: bool,
}

/// Recent weeks the projected pace is taken from.
pub const RECENT_WEEKS: usize = 6;

fn after_weeks(today: NaiveDate, remaining: i64, per_week: f64) -> NaiveDate {
    today + Duration::days((remaining as f64 / per_week * 7.0).ceil() as i64)
}

pub fn burn_up(book: &Book, today: NaiveDate) -> BurnUp {
    let total = book.sections.len() as i64;
    let first_done = book.sections.iter().filter_map(|s| s.done_on).min();
    let start = week_start(book.started_on.or(first_done).unwrap_or(today).min(today));
    let mut weeks = Vec::new();
    let mut w = start;
    while w <= today {
        weeks.push(w);
        w += Duration::weeks(1);
    }
    let pace = book.pace_per_week.max(1);
    // The plan adds `pace` units for every school week; break weeks add nothing.
    let mut planned = Vec::with_capacity(weeks.len());
    let mut school_weeks = 0;
    for w in &weeks {
        if !no_school_week(*w, &book.breaks) {
            school_weeks += 1;
        }
        planned.push((pace * school_weeks).min(total));
    }
    // A unit marked done before events were kept has no date: it counts from the first week.
    let done: Vec<i64> = weeks
        .iter()
        .map(|w| {
            let end = *w + Duration::days(6);
            book.sections.iter().filter(|s| s.done && s.done_on.is_none_or(|d| d <= end)).count() as i64
        })
        .collect();
    let done_now = book.sections.iter().filter(|s| s.done).count() as i64;
    // The current week is not over: hold the student to the plan through last week, and count
    // everything done so far (working ahead counts).
    let planned_now = planned.len().checked_sub(2).map_or(0, |i| planned[i]);
    let behind_by = planned_now - done_now;
    // Units done in each of the recent full-or-current weeks (dated ones only).
    let recent: Vec<f64> = weeks
        .iter()
        .rev()
        .filter(|w| !no_school_week(**w, &book.breaks))
        .take(RECENT_WEEKS)
        .map(|w| {
            let end = *w + Duration::days(6);
            book.sections.iter().filter(|s| s.done_on.is_some_and(|d| d >= *w && d <= end)).count() as f64
        })
        .collect();
    let remaining = total - done_now;
    let projection = if remaining <= 0 {
        None
    } else {
        stats::median(&recent).filter(|m| *m > 0.0).map(|m| {
            let fast = stats::percentile(&recent, 75.0).unwrap_or(m).max(m);
            let slow = stats::percentile(&recent, 25.0).unwrap_or(0.0).min(m);
            Projection {
                likely: after_weeks(today, remaining, m),
                early: after_weeks(today, remaining, fast),
                late: (slow > 0.0).then(|| after_weeks(today, remaining, slow)),
                pace: m,
            }
        })
    };
    BurnUp {
        textbook_id: book.textbook_id.clone(),
        unit_kind: book.unit_kind.clone(),
        total,
        weeks,
        planned,
        done,
        planned_now,
        done_now,
        behind_by,
        behind_weeks: behind_by as f64 / pace as f64,
        projection,
        finished: total > 0 && remaining <= 0,
    }
}

/// B3: one cell.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MasteryCell {
    pub node_id: String,
    pub label: String,
    /// Share of problems right on the first try (0–100), `None` without auto-checked problems.
    pub first_try_pct: Option<f64>,
    /// `strong` (≥ 90), `solid` (≥ 75), `shaky` (≥ 50), `weak`, or `none` (gray).
    pub band: String,
    pub problems: i64,
}

pub fn band(pct: Option<f64>) -> &'static str {
    match pct {
        None => "none",
        Some(p) if p >= 90.0 => "strong",
        Some(p) if p >= 75.0 => "solid",
        Some(p) if p >= 50.0 => "shaky",
        Some(_) => "weak",
    }
}

pub fn mastery_map(book: &Book) -> Vec<MasteryCell> {
    book.sections
        .iter()
        .map(|s| {
            let pct = (s.first_try_total > 0).then(|| s.first_try_correct as f64 * 100.0 / s.first_try_total as f64);
            MasteryCell {
                node_id: s.node_id.clone(),
                label: s.label.clone(),
                first_try_pct: pct,
                band: band(pct).into(),
                problems: s.first_try_total,
            }
        })
        .collect()
}

/// Nodes in book order: depth first, children by position.
pub fn book_order(all: &[Node]) -> Vec<Node> {
    let mut children: HashMap<Option<String>, Vec<&Node>> = HashMap::new();
    for n in all {
        children.entry(n.parent_id.clone()).or_default().push(n);
    }
    for v in children.values_mut() {
        v.sort_by_key(|n| (n.position, n.id.clone()));
    }
    let mut out = Vec::with_capacity(all.len());
    fn walk(parent: Option<String>, children: &HashMap<Option<String>, Vec<&Node>>, out: &mut Vec<Node>) {
        for n in children.get(&parent).cloned().unwrap_or_default() {
            out.push(n.clone());
            walk(Some(n.id.clone()), children, out);
        }
    }
    walk(None, &children, &mut out);
    out
}

fn local_day(ts: &str, tz: Tz) -> Option<NaiveDate> {
    DateTime::parse_from_rfc3339(ts).ok().map(|t| t.with_timezone(&tz).date_naive())
}

/// Load a textbook's sections with their time, dates and first-try results. `tz` is the household's.
pub async fn load(pool: &Pool, textbook_id: &str, tz: Tz) -> CoreResult<Book> {
    let (title, started, pace): (String, Option<String>, i64) = sqlx::query_as(
        "SELECT b.title, t.started_on, t.pace_units_per_week FROM textbook t JOIN book b ON b.id = t.book_id WHERE t.id = ?",
    )
    .bind(textbook_id)
    .fetch_one(pool)
    .await?;
    let ordered = book_order(&nodes(pool, textbook_id).await?);
    let (unit_kind, unit_nodes) = units(&ordered);
    // Per-node aggregates for the units' assignments.
    let minutes: HashMap<String, i64> = sqlx::query_as::<_, (String, i64)>(
        "SELECT a.structure_node_id, SUM(w.active_seconds) FROM work_time w JOIN assignment a ON a.id = w.assignment_id
         JOIN structure_node n ON n.id = a.structure_node_id WHERE n.textbook_id = ? GROUP BY a.structure_node_id",
    )
    .bind(textbook_id)
    .fetch_all(pool)
    .await?
    .into_iter()
    .collect();
    let spans: HashMap<String, (Option<String>, Option<String>)> =
        sqlx::query_as::<_, (String, Option<String>, Option<String>)>(
            "SELECT a.structure_node_id,
                MIN(CASE WHEN e.kind='opened' THEN e.at END), MAX(CASE WHEN e.kind='submitted' THEN e.at END)
         FROM assignment_event e JOIN assignment a ON a.id = e.assignment_id
         JOIN structure_node n ON n.id = a.structure_node_id WHERE n.textbook_id = ? GROUP BY a.structure_node_id",
        )
        .bind(textbook_id)
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|(n, a, b)| (n, (a, b)))
        .collect();
    let done_at: HashMap<String, String> = sqlx::query_as::<_, (String, String)>(
        "SELECT e.node_id, MAX(e.at) FROM structure_event e JOIN structure_node n ON n.id = e.node_id
         WHERE n.textbook_id = ? AND e.kind = 'done' GROUP BY e.node_id",
    )
    .bind(textbook_id)
    .fetch_all(pool)
    .await?
    .into_iter()
    .collect();
    let first_try: HashMap<String, (i64, i64)> = sqlx::query_as::<_, (String, i64, i64)>(
        "SELECT a.structure_node_id, SUM(CASE WHEN ia.result='correct' THEN 1 ELSE 0 END), COUNT(*)
         FROM item_attempt ia JOIN assignment_item i ON i.id = ia.assignment_item_id JOIN assignment a ON a.id = i.assignment_id
         JOIN structure_node n ON n.id = a.structure_node_id
         WHERE n.textbook_id = ? AND ia.attempt_no = 1 AND ia.result IN ('correct','incorrect') GROUP BY a.structure_node_id",
    )
    .bind(textbook_id)
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|(n, c, t)| (n, (c, t)))
    .collect();
    let sections = unit_nodes
        .iter()
        .map(|n| {
            let (opened, submitted) = spans.get(&n.id).cloned().unwrap_or_default();
            let (c, t) = first_try.get(&n.id).copied().unwrap_or((0, 0));
            Section {
                node_id: n.id.clone(),
                label: [n.number.clone(), n.title.clone()].into_iter().flatten().collect::<Vec<_>>().join(" "),
                done: n.status == "done",
                done_on: if n.status == "done" { done_at.get(&n.id).and_then(|a| local_day(a, tz)) } else { None },
                active_minutes: minutes.get(&n.id).map(|s| *s as f64 / 60.0),
                first_opened: opened.as_deref().and_then(|a| local_day(a, tz)),
                last_submitted: submitted.as_deref().and_then(|a| local_day(a, tz)),
                first_try_correct: c,
                first_try_total: t,
            }
        })
        .collect();
    let started_on = started.as_deref().and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());
    let breaks: Vec<(String, String)> = sqlx::query_as(
        "SELECT tb.start_date, tb.end_date FROM term_break tb JOIN term t ON t.id = tb.term_id
         JOIN student s ON s.household_id = t.household_id JOIN textbook x ON x.student_id = s.id WHERE x.id = ?",
    )
    .bind(textbook_id)
    .fetch_all(pool)
    .await?;
    let day = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok();
    let breaks = breaks.iter().filter_map(|(a, b)| Some((day(a)?, day(b)?))).collect();
    Ok(Book { textbook_id: textbook_id.into(), title, started_on, pace_per_week: pace, unit_kind, sections, breaks })
}

/// The problems the textbook's student got wrong on the first try, per section (structure node):
/// item **labels** only (structure, never a problem's text, the student's answer or the key), in
/// the order they were assigned, each label once. The same attempts B3 counts (`item_attempt`
/// attempt 1 on assignments made from the book's sections). Household- and student-scoped through
/// `books::textbooks::get`.
pub async fn first_try_misses(
    pool: &Pool,
    actor: &Actor,
    textbook_id: &str,
) -> CoreResult<BTreeMap<String, Vec<String>>> {
    let tb = crate::books::textbooks::get(pool, actor, textbook_id).await?;
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT a.structure_node_id, i.label FROM item_attempt ia
         JOIN assignment_item i ON i.id = ia.assignment_item_id JOIN assignment a ON a.id = i.assignment_id
         JOIN structure_node n ON n.id = a.structure_node_id
         WHERE n.textbook_id = ? AND ia.student_id = ? AND ia.attempt_no = 1 AND ia.result = 'incorrect'
         ORDER BY a.structure_node_id, a.created_at, a.id, i.position",
    )
    .bind(textbook_id)
    .bind(&tb.row.student_id)
    .fetch_all(pool)
    .await?;
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (node, label) in rows {
        let labels = out.entry(node).or_default();
        if !labels.contains(&label) {
            labels.push(label);
        }
    }
    Ok(out)
}

/// Units done per Monday-start week (dated ones only); used by the flags.
pub fn by_week_done(book: &Book) -> BTreeMap<NaiveDate, i64> {
    let mut m = BTreeMap::new();
    for s in &book.sections {
        if let Some(d) = s.done_on {
            *m.entry(week_start(d)).or_insert(0) += 1;
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn section(n: usize, done_on: Option<&str>, minutes: Option<f64>) -> Section {
        Section {
            node_id: format!("s{n}"),
            label: format!("4.{n}"),
            done: done_on.is_some(),
            done_on: done_on.map(d),
            active_minutes: minutes,
            first_opened: None,
            last_submitted: None,
            first_try_correct: 0,
            first_try_total: 0,
        }
    }

    fn book(sections: Vec<Section>) -> Book {
        Book {
            textbook_id: "tb".into(),
            title: "Prealgebra".into(),
            started_on: Some(d("2026-10-05")),
            pace_per_week: 2,
            unit_kind: "section".into(),
            sections,
            breaks: vec![],
        }
    }

    #[test]
    fn b1_section_times_with_the_middle_half() {
        let mut s = vec![
            section(1, Some("2026-10-06"), Some(40.0)),
            section(2, Some("2026-10-08"), Some(30.0)),
            section(3, Some("2026-10-13"), Some(50.0)),
            section(4, Some("2026-10-15"), Some(20.0)),
            section(5, None, Some(90.0)), // in progress: shown, not in the band
            section(6, None, None),
        ];
        s[0].first_opened = Some(d("2026-10-05"));
        s[0].last_submitted = Some(d("2026-10-07"));
        let t = section_times(&book(s));
        assert_eq!(t.sections.len(), 6);
        assert_eq!(t.sections[0].calendar_days, Some(3));
        assert_eq!(t.sections[1].calendar_days, None);
        // Done minutes 40, 30, 50, 20 → sorted 20, 30, 40, 50: median 35, p25 27.5, p75 42.5.
        assert_eq!((t.median, t.p25, t.p75, t.sample), (Some(35.0), Some(27.5), Some(42.5), 4));
    }

    #[test]
    fn b2_burn_up_and_projection() {
        // Started Mon Oct 5 at 2 a week; 10 sections. Today Thu Nov 12 (week 6, starting Nov 9).
        let mut s: Vec<Section> = (1..=10).map(|n| section(n, None, None)).collect();
        // Done per week: Oct 5: 2, Oct 12: 2, Oct 19: 1, Oct 26: 0, Nov 2: 1, Nov 9: 1 → 7 done.
        for (i, day) in
            ["2026-10-06", "2026-10-08", "2026-10-13", "2026-10-15", "2026-10-20", "2026-11-03", "2026-11-10"]
                .iter()
                .enumerate()
        {
            s[i].done = true;
            s[i].done_on = Some(d(day));
        }
        let b = burn_up(&book(s), d("2026-11-12"));
        assert_eq!(b.weeks.len(), 6);
        assert_eq!(b.planned, [2, 4, 6, 8, 10, 10]);
        assert_eq!(b.done, [2, 4, 5, 5, 6, 7]);
        assert_eq!((b.behind_by, b.behind_weeks), (3, 1.5));
        // Recent weekly counts 2, 2, 1, 0, 1, 1 → median 1, p75 1.75, p25 1. Remaining 3.
        let p = b.projection.unwrap();
        assert_eq!(p.pace, 1.0);
        assert_eq!(p.likely, d("2026-12-03")); // 3 weeks
        assert_eq!(p.early, d("2026-11-24")); // 3 / 1.75 weeks = 12 days
        assert_eq!(p.late, Some(d("2026-12-03")));
        assert!(!b.finished);
    }

    /// Two done in each of five weeks at 2 a week (`skip` weeks excepted), nothing yet this week.
    fn on_pace(skip: &[&str]) -> Book {
        let mut s: Vec<Section> = (1..=20).map(|n| section(n, None, None)).collect();
        let mut i = 0;
        for w in ["2026-10-06", "2026-10-13", "2026-10-20", "2026-10-27", "2026-11-03"] {
            if skip.contains(&w) {
                continue;
            }
            for _ in 0..2 {
                s[i].done = true;
                s[i].done_on = Some(d(w));
                i += 1;
            }
        }
        book(s)
    }

    #[test]
    fn b2_an_on_pace_student_is_not_behind_on_monday() {
        let b = burn_up(&on_pace(&[]), d("2026-11-09"));
        assert_eq!(b.planned, [2, 4, 6, 8, 10, 12]);
        assert_eq!(b.behind_by, 0);
    }

    #[test]
    fn b2_a_break_week_plans_nothing() {
        // Fall break Mon Oct 26 – Fri Oct 30: no work that week, and the plan pauses with it.
        let mut bk = on_pace(&["2026-10-27"]);
        bk.breaks = vec![(d("2026-10-26"), d("2026-10-30"))];
        let b = burn_up(&bk, d("2026-11-09"));
        assert_eq!(b.planned, [2, 4, 6, 6, 8, 10]);
        assert_eq!(b.behind_by, 0);
        // A partial break (Thu–Fri only) still plans the week.
        bk.breaks = vec![(d("2026-10-29"), d("2026-10-30"))];
        assert_eq!(burn_up(&bk, d("2026-11-09")).behind_by, 2);
    }

    #[test]
    fn b2_handles_no_pace_and_undated_done_units() {
        let mut s: Vec<Section> = (1..=4).map(|n| section(n, None, None)).collect();
        s[0].done = true; // done before events were kept: counts from the first week
        let b = burn_up(&book(s), d("2026-10-14"));
        assert_eq!(b.done, [1, 1]);
        assert_eq!(b.projection, None, "no dated progress yet, so no projection");
        let all: Vec<Section> = (1..=2).map(|n| section(n, Some("2026-10-06"), None)).collect();
        assert!(burn_up(&book(all), d("2026-10-14")).finished);
    }

    #[test]
    fn b3_mastery_bands() {
        let mut s: Vec<Section> = (1..=5).map(|n| section(n, None, None)).collect();
        for (i, (c, t)) in [(9, 10), (8, 10), (5, 10), (2, 10), (0, 0)].iter().enumerate() {
            s[i].first_try_correct = *c;
            s[i].first_try_total = *t;
        }
        let bands: Vec<String> = mastery_map(&book(s)).into_iter().map(|c| c.band).collect();
        assert_eq!(bands, ["strong", "solid", "shaky", "weak", "none"]);
    }

    #[tokio::test]
    async fn the_loader_puts_sections_in_book_order_with_their_data() {
        let pool = crate::db::open_in_memory().await.unwrap();
        let fx = crate::submissions::tests::fixture(&pool, "auto").await;
        let tz = crate::household::get(&pool, &fx.w.actor.household_id).await.unwrap().tz();
        let b = load(&pool, &fx.textbook, tz).await.unwrap();
        // The fixture book: 4 chapters × 3 sections, in order 1.1 … 4.3.
        assert_eq!(b.unit_kind, "section");
        assert_eq!(b.sections.len(), 12);
        assert!(b.sections[0].label.starts_with("1.1"), "{}", b.sections[0].label);
        assert!(b.sections[11].label.starts_with("4.3"), "{}", b.sections[11].label);
        let node = fx.assignment.row.structure_node_id.clone().unwrap();
        crate::assignments::work_time::heartbeat(
            &pool,
            &fx.eli,
            &fx.assignment.row.id,
            DateTime::parse_from_rfc3339("2026-11-10T21:00:00Z").unwrap().to_utc(),
        )
        .await
        .unwrap();
        crate::books::structure::set_status(&pool, &fx.w.actor, &node, "done").await.unwrap();
        let b = load(&pool, &fx.textbook, tz).await.unwrap();
        let s = b.sections.iter().find(|s| s.node_id == node).unwrap();
        assert_eq!((s.done, s.active_minutes), (true, Some(0.5)));
        assert!(s.done_on.is_some());
    }

    #[tokio::test]
    async fn first_try_misses_are_the_labels_b3_counts_wrong() {
        use crate::answers::keys::{KeyEntry, set};
        use crate::submissions::{AnswerInput, DraftInput, get_or_create_draft, save_draft, submit};
        let pool = crate::db::open_in_memory().await.unwrap();
        let fx = crate::submissions::tests::fixture(&pool, "auto").await;
        let node = fx.assignment.row.structure_node_id.clone().unwrap();
        assert!(first_try_misses(&pool, &fx.w.actor, &fx.textbook).await.unwrap().is_empty());
        let e = |l: &str, a: &str| KeyEntry { problem_label: l.into(), answer: a.into(), require_lowest_terms: false };
        set(&pool, &fx.w.actor, &fx.textbook, &[e("4.3.1", "1/2"), e("4.3.2", "12"), e("4.3.3", "3")]).await.unwrap();
        let d = get_or_create_draft(&pool, &fx.eli, &fx.assignment.row.id).await.unwrap();
        let answers = fx
            .assignment
            .items
            .iter()
            .zip(["0.5", "13", "4"])
            .map(|(i, v)| AnswerInput { item_id: i.id.clone(), value: Some(v.into()) })
            .collect();
        save_draft(&pool, &fx.eli, DraftInput { id: d.submission.id.clone(), answers, ..Default::default() })
            .await
            .unwrap();
        submit(&pool, &fx.eli, &d.submission.id).await.unwrap();

        let misses = first_try_misses(&pool, &fx.w.actor, &fx.textbook).await.unwrap();
        assert_eq!(misses.len(), 1);
        assert_eq!(misses[&node], ["4.3.2", "4.3.3"]);
        // The same attempts as B3: 1 of 3 right on the first try.
        let tz = crate::household::get(&pool, &fx.w.actor.household_id).await.unwrap().tz();
        let cell = mastery_map(&load(&pool, &fx.textbook, tz).await.unwrap()).into_iter().find(|c| c.node_id == node);
        assert_eq!(cell.map(|c| (c.problems, c.band)), Some((3, "weak".to_string())));
        // The student may read their own; a sibling may not.
        assert_eq!(first_try_misses(&pool, &fx.eli, &fx.textbook).await.unwrap(), misses);
        let june = Actor { student_id: Some(fx.w.june.clone()), ..fx.eli.clone() };
        assert!(matches!(first_try_misses(&pool, &june, &fx.textbook).await, Err(crate::CoreError::Forbidden(_))));
        let other = Actor { household_id: "elsewhere".into(), ..fx.w.actor.clone() };
        assert!(matches!(first_try_misses(&pool, &other, &fx.textbook).await, Err(crate::CoreError::NotFound(_))));
    }
}
