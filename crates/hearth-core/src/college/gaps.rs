//! The gap view (COLLEGE_PREP §4.4): for one target, one cell per requirement row the guardian
//! entered, with a state, the text the grid shows, and the evidence behind it. Pure: it reads only
//! what it is given, modelled on `compliance::coverage`.
//!
//! The engine counts **transcript lines only**, and only lines ticked "Counts for high school". A
//! line counts toward a row when its area matches the row's area (lab row: `is_lab` lines only),
//! when the guardian linked the line to the row, or when the guardian linked the line's course to
//! the row; a line is counted once however many of these hold. A course row counts only linked
//! lines: Hearth never matches course titles. Results are read as id, test name and date: there is
//! no score field here at all. Nothing in these types says whether anything can or can't fit, and
//! there is no count of years left.

use std::collections::HashSet;

use chrono::{Months, NaiveDate};
use serde::Serialize;

use super::{Requirement, ResultRef, TargetRecord};
use crate::courses::areas::area_label;
use crate::time::parse_date;

/// One of the child's transcript lines, as the gap view reads it.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct LineFact {
    pub id: String,
    pub title: String,
    pub school_year: String,
    pub area: Option<String>,
    pub credits: f64,
    pub completed: bool,
    pub is_lab: bool,
    pub course_id: Option<String>,
    pub counts_for_hs: bool,
}

/// A "counts toward" link, with the linked course's title (for "Linked course, no transcript line
/// yet"). Exactly one of the three ids is set.
#[derive(Debug, Clone, Default, PartialEq, sqlx::FromRow)]
pub struct LinkFact {
    pub requirement_id: String,
    pub course_id: Option<String>,
    pub course_title: Option<String>,
    pub transcript_entry_id: Option<String>,
    pub external_result_id: Option<String>,
}

/// A cell's state; the palette of COLLEGE_PREP §4.4 is keyed on it (and on `required` for
/// `not_linked` and `none_recorded`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Met,
    InProgress,
    Short,
    Recommended,
    NotLinked,
    Recorded,
    NoneRecorded,
    Policy,
    Ready,
    NotYet,
    CheckByHand,
}

/// Why a line counts toward a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Via {
    /// The row's own rule: the line's area (or, for the total, every high-school line).
    Matched,
    /// "linked by you".
    Line,
    /// "linked by you, through the course".
    Course,
}

/// A line counted in a cell.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Counted {
    pub line_id: String,
    pub title: String,
    pub school_year: String,
    pub credits: f64,
    pub completed: bool,
    pub via: Via,
}

/// A line or linked course that is not counted, and why.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotCounted {
    pub line_id: Option<String>,
    pub course_id: Option<String>,
    pub title: String,
    pub school_year: Option<String>,
    pub reason: String,
}

/// What the evidence drawer shows for a cell.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Evidence {
    /// The row's own source, or the target's ("Same source").
    pub source_url: String,
    pub checked_on: String,
    pub counted: Vec<Counted>,
    pub not_counted: Vec<NotCounted>,
    /// Test rows: the linked results, by test name and date.
    pub results: Vec<ResultRef>,
    /// The sentence of computation.
    pub sentence: String,
}

/// One requirement row of one target.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cell {
    /// None for the target's notes.
    pub requirement_id: Option<String>,
    /// `area`, `total`, `course`, `test`, `document` or `notes`.
    pub kind: String,
    /// The row's name: the area's label, "Lab science", "Total academic units", or the course,
    /// test or document as entered.
    pub label: String,
    /// The guardian entered the row as required (only then can a cell be amber).
    pub required: bool,
    pub state: State,
    /// The cell's text.
    pub text: String,
    /// The grey recommended line under a required area's state.
    pub recommended: Option<String>,
    pub evidence: Evidence,
}

/// A short required area, after in-progress courses.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StillToGo {
    pub requirement_id: String,
    pub label: String,
    pub amount: f64,
}

/// The gap view of one target.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetGaps {
    pub target_id: String,
    pub name: String,
    pub checked_on: String,
    /// The date checked is more than 12 months before today.
    pub stale: bool,
    /// One per requirement row, in the target's order.
    pub cells: Vec<Cell>,
    /// The target's notes, when it has any.
    pub notes: Option<Cell>,
    pub still_to_go: Vec<StillToGo>,
    /// "Still to go after in-progress courses, for <target>: English 1." when an area is short.
    pub still_to_go_sentence: Option<String>,
}

/// The grey line on a stale column head (UI_SPEC_ADDENDUM_2 §4).
pub const STALE_NOTE: &str = "Checked over a year ago. Colleges change requirements; check the source again.";
const NOT_HS: &str = "not marked as high school";
const NO_LINE: &str = "Linked course, no transcript line yet";
const TITLES: &str = "Hearth counts only courses you link to this row; it doesn’t match course titles.";
const SCORES: &str = "Hearth never reads or judges scores.";

/// Units and credits as people write them: "1", "0.5", "11.5".
pub fn units(x: f64) -> String {
    let r = (x * 100.0).round() / 100.0;
    if r == 0.0 { "0".into() } else { format!("{r}") }
}

fn round(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

fn long_date(d: &str) -> String {
    parse_date(d).map(|d| d.format("%b %-d, %Y").to_string()).unwrap_or_else(|_| d.to_string())
}

/// The links on one row, split by kind.
struct RowLinks<'a> {
    lines: HashSet<&'a str>,
    courses: Vec<(&'a str, &'a str)>,
    results: HashSet<&'a str>,
}

fn row_links<'a>(links: &'a [LinkFact], requirement_id: &str) -> RowLinks<'a> {
    let mut out = RowLinks { lines: HashSet::new(), courses: vec![], results: HashSet::new() };
    for l in links.iter().filter(|l| l.requirement_id == requirement_id) {
        if let Some(t) = &l.transcript_entry_id {
            out.lines.insert(t);
        }
        if let Some(c) = &l.course_id {
            out.courses.push((c, l.course_title.as_deref().unwrap_or_default()));
        }
        if let Some(r) = &l.external_result_id {
            out.results.insert(r);
        }
    }
    out
}

/// The lines a row counts and those it lists as not counted. `matches` is the row's own rule.
fn sort_lines(
    lines: &[LineFact],
    links: &RowLinks,
    matches: impl Fn(&LineFact) -> bool,
) -> (Vec<Counted>, Vec<NotCounted>) {
    let (mut counted, mut not_counted) = (vec![], vec![]);
    for l in lines {
        let via = if links.lines.contains(l.id.as_str()) {
            Via::Line
        } else if l.course_id.as_deref().is_some_and(|c| links.courses.iter().any(|(id, _)| *id == c)) {
            Via::Course
        } else if matches(l) {
            Via::Matched
        } else {
            continue;
        };
        if l.counts_for_hs {
            counted.push(Counted {
                line_id: l.id.clone(),
                title: l.title.clone(),
                school_year: l.school_year.clone(),
                credits: l.credits,
                completed: l.completed,
                via,
            });
        } else {
            not_counted.push(NotCounted {
                line_id: Some(l.id.clone()),
                course_id: None,
                title: l.title.clone(),
                school_year: Some(l.school_year.clone()),
                reason: NOT_HS.into(),
            });
        }
    }
    for (course, title) in &links.courses {
        if !lines.iter().any(|l| l.counts_for_hs && l.course_id.as_deref() == Some(*course)) {
            not_counted.push(NotCounted {
                line_id: None,
                course_id: Some((*course).to_string()),
                title: (*title).to_string(),
                school_year: None,
                reason: NO_LINE.into(),
            });
        }
    }
    (counted, not_counted)
}

/// Credits of the completed and of the in-progress lines counted.
fn sums(counted: &[Counted]) -> (f64, f64) {
    let earned = counted.iter().filter(|c| c.completed).map(|c| c.credits).sum::<f64>();
    let in_progress = counted.iter().filter(|c| !c.completed).map(|c| c.credits).sum::<f64>();
    (round(earned), round(in_progress))
}

fn so_far(earned: f64, in_progress: f64, of: f64) -> String {
    if in_progress > 0.0 {
        format!("{} + {} in progress of {}", units(earned), units(in_progress), units(of))
    } else {
        format!("{} of {}", units(earned), units(of))
    }
}

fn row_label(r: &Requirement) -> String {
    label_of(&r.kind, r.area.as_deref(), r.lab, &r.label)
}

/// A requirement row's name as the grid and the "Counts toward" chips show it: the area's label,
/// "Lab science", "Total academic units", or the course, test or document name as typed.
pub(crate) fn label_of(kind: &str, area: Option<&str>, lab: bool, label: &str) -> String {
    match kind {
        "area" if lab => "Lab science".into(),
        "area" => area_label(area.unwrap_or_default()).unwrap_or("Other").into(),
        "total" => "Total academic units".into(),
        _ => label.to_string(),
    }
}

/// The gap view of one target. `lines` are the target's child's transcript lines, `links` the
/// links on the target's rows, `results` the child's results (id, test name and date).
pub fn gaps(
    lines: &[LineFact],
    links: &[LinkFact],
    results: &[ResultRef],
    target: &TargetRecord,
    today: NaiveDate,
) -> TargetGaps {
    let t = &target.target;
    let source = |r: &Requirement| {
        let url = r.source_url.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| t.source_url.clone());
        let on = r.checked_on.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| t.checked_on.clone());
        (url, on)
    };
    let mut cells = vec![];
    let mut still_to_go = vec![];
    for r in &target.requirements {
        let (source_url, checked_on) = source(r);
        let ev = |counted, not_counted, results, sentence| Evidence {
            source_url: source_url.clone(),
            checked_on: checked_on.clone(),
            counted,
            not_counted,
            results,
            sentence,
        };
        let rl = row_links(links, &r.id);
        let label = row_label(r);
        let cell = |required: bool, state: State, text: String, recommended: Option<String>, evidence| Cell {
            requirement_id: Some(r.id.clone()),
            kind: r.kind.clone(),
            label: label.clone(),
            required,
            state,
            text,
            recommended,
            evidence,
        };
        let c = match r.kind.as_str() {
            "area" => {
                let area = r.area.as_deref();
                let (counted, not_counted) =
                    sort_lines(lines, &rl, |l| l.area.as_deref() == area && (!r.lab || l.is_lab));
                let (earned, in_progress) = sums(&counted);
                let have = round(earned + in_progress);
                match (r.required_units, r.recommended_units) {
                    (Some(req), rec) => {
                        let (state, text, tail) = if earned + 1e-9 >= req {
                            (State::Met, format!("Met · {} of {}", units(earned), units(req)), "Met.".to_string())
                        } else if have + 1e-9 >= req {
                            (
                                State::InProgress,
                                format!("{} of {} with {} in progress", units(have), units(req), units(in_progress)),
                                "In progress.".to_string(),
                            )
                        } else {
                            let short = round(req - have);
                            still_to_go.push(StillToGo {
                                requirement_id: r.id.clone(),
                                label: label.clone(),
                                amount: short,
                            });
                            (
                                State::Short,
                                format!("Short {} · {}", units(short), so_far(earned, in_progress, req)),
                                format!("Short {}.", units(short)),
                            )
                        };
                        let recommended = rec.map(|rec| {
                            if in_progress > 0.0 {
                                format!("Recommended {} · {} with in progress", units(rec), units(have))
                            } else {
                                format!("Recommended {} · {} so far", units(rec), units(earned))
                            }
                        });
                        let sentence = format!(
                            "{} earned + {} in progress = {} of {} required. {tail}",
                            units(earned),
                            units(in_progress),
                            units(have),
                            units(req)
                        );
                        cell(true, state, text, recommended, ev(counted, not_counted, vec![], sentence))
                    }
                    (None, Some(rec)) => {
                        let sentence = format!(
                            "{} earned + {} in progress = {} of {} recommended.",
                            units(earned),
                            units(in_progress),
                            units(have),
                            units(rec)
                        );
                        let text = format!("Recommended · {}", so_far(earned, in_progress, rec));
                        cell(false, State::Recommended, text, None, ev(counted, not_counted, vec![], sentence))
                    }
                    (None, None) => {
                        let sentence = format!("{} earned + {} in progress.", units(earned), units(in_progress));
                        cell(
                            false,
                            State::CheckByHand,
                            "Check by hand".into(),
                            None,
                            ev(counted, not_counted, vec![], sentence),
                        )
                    }
                }
            }
            "total" => {
                let (counted, not_counted) = sort_lines(lines, &rl, |_| true);
                let (earned, in_progress) = sums(&counted);
                let text = format!("Check by hand · {} earned + {} in progress", units(earned), units(in_progress));
                let sentence =
                    format!("All high-school credits: {} earned, {} in progress.", units(earned), units(in_progress));
                cell(
                    r.required_units.is_some(),
                    State::CheckByHand,
                    text,
                    None,
                    ev(counted, not_counted, vec![], sentence),
                )
            }
            "course" => {
                let required = r.policy.as_deref() == Some("required");
                let (counted, not_counted) = sort_lines(lines, &rl, |_| false);
                let done = counted.iter().find(|c| c.completed);
                let going = counted.iter().find(|c| !c.completed);
                let (state, text, lead) = match (done, going) {
                    (Some(c), _) => (
                        State::Met,
                        format!("Met · {} ({})", c.title, c.school_year),
                        "A course you linked is completed.",
                    ),
                    (None, Some(c)) => (
                        State::InProgress,
                        format!("In progress · {} ({})", c.title, c.school_year),
                        "A course you linked is in progress.",
                    ),
                    (None, None) => (
                        State::NotLinked,
                        if required { "Not linked yet".into() } else { "Recommended · not linked".into() },
                        if rl.lines.is_empty() && rl.courses.is_empty() {
                            "No course is linked to this row yet."
                        } else {
                            "Nothing linked to this row is a high-school transcript line yet."
                        },
                    ),
                };
                cell(required, state, text, None, ev(counted, not_counted, vec![], format!("{lead} {TITLES}")))
            }
            "test" => {
                let linked: Vec<ResultRef> =
                    results.iter().filter(|x| rl.results.contains(x.id.as_str())).cloned().collect();
                let named = linked
                    .iter()
                    .map(|x| format!("{} {}", x.test_name, long_date(&x.taken_on)))
                    .collect::<Vec<_>>()
                    .join(", ");
                let policy = r.policy.as_deref().unwrap_or_default();
                let required = policy == "required";
                let (state, text) = match (required, linked.is_empty()) {
                    (true, false) => (State::Recorded, format!("Recorded · {named}")),
                    (true, true) => (State::NoneRecorded, "Required · none recorded".into()),
                    (false, _) if policy == "not_considered" => (State::Policy, "Not considered".into()),
                    (false, _) => (State::Policy, "Optional".into()),
                };
                let lead = if linked.is_empty() {
                    "No test result is linked to this row yet. Pick one under “Link a result”.".to_string()
                } else {
                    format!("Linked: {named}.")
                };
                cell(required, state, text, None, ev(vec![], vec![], linked, format!("{lead} {SCORES}")))
            }
            _ => {
                let (state, text, sentence) = if r.ready {
                    (State::Ready, "Ready", "You ticked Ready.")
                } else {
                    (State::NotYet, "Not yet", "You haven’t ticked Ready yet.")
                };
                cell(false, state, text.into(), None, ev(vec![], vec![], vec![], sentence.into()))
            }
        };
        cells.push(c);
    }
    let notes = (!t.notes.trim().is_empty()).then(|| Cell {
        requirement_id: None,
        kind: "notes".into(),
        label: "Notes".into(),
        required: false,
        state: State::CheckByHand,
        text: "Check by hand".into(),
        recommended: None,
        evidence: Evidence {
            source_url: t.source_url.clone(),
            checked_on: t.checked_on.clone(),
            counted: vec![],
            not_counted: vec![],
            results: vec![],
            sentence: "Check by hand: Hearth doesn’t read your notes.".into(),
        },
    });
    let still_to_go_sentence = (!still_to_go.is_empty()).then(|| {
        let parts: Vec<String> = still_to_go.iter().map(|s| format!("{} {}", s.label, units(s.amount))).collect();
        format!("Still to go after in-progress courses, for {}: {}.", t.name, parts.join(", "))
    });
    let stale = parse_date(&t.checked_on)
        .ok()
        .zip(today.checked_sub_months(Months::new(12)))
        .is_some_and(|(checked, year_ago)| checked < year_ago);
    TargetGaps {
        target_id: t.id.clone(),
        name: t.name.clone(),
        checked_on: t.checked_on.clone(),
        stale,
        cells,
        notes,
        still_to_go,
        still_to_go_sentence,
    }
}

#[cfg(test)]
mod tests;
