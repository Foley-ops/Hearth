//! S321 · Syllabus / scope and sequence (`syllabus`, D1, adult): "Draft a syllabus (AI)" on a
//! textbook card. From the book's **structure** (never its text), a term and a pace, code works
//! out the term's weeks (school days, breaks) and how many units fit each week, at the same per-day
//! rate as the Books screen's "Projected finish". The model only writes an overview, a line of
//! focus per chapter, and picks chapters after which a review week would help (at most the spare
//! weeks code found).
//!
//! The answer becomes one group of pending drafts: a `documents` draft (the syllabus, its body and
//! weeks rendered by code) and, when the guardian asked for weekly blocks, one `schedule`/`batch`
//! draft of repeating blocks, one per stretch of the term between breaks, so no lesson falls in a
//! break. Accepting the batch creates every block through `schedule.createBlock`, or none
//! (ADR-119). Nothing changes until the guardian accepts. The model is told to write no numbers;
//! any number in its overview or focus lines marks the syllabus "Check numbers".
//!
//! The model sees the course and book titles, the term's weeks (dates, school-day counts, whether a
//! week is a break), the chapters still to do (number, title, units left, page span) and the plan's
//! numbers. Never the student's name, grade or age (Settings → AI says "Textbook structure and
//! calendar only"), a break's name, the answer key, companion titles, or any id.

use std::sync::LazyLock;

use async_trait::async_trait;
use chrono::{Datelike, Duration, NaiveDate, Utc, Weekday};
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::books::projection;
use hearth_core::books::structure::{self, Node, Tree};
use hearth_core::books::textbooks;
use hearth_core::scheduler::blocks::NewBlock;
use hearth_core::terms::{self, SchoolCalendar};
use hearth_core::{CoreError, CoreResult, categories, household, students, time};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::common::{cut, short_range};
use super::plan;
use super::{AiFeature, Context, Refs, evidence};
use crate::Ctx;
use crate::commands::proposals::{Proposal, required_text};
use crate::registry::parse;

pub struct Syllabus;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("syllabus").expect("syllabus is in FEATURES"));

/// The longest term a syllabus covers, in weeks (the input schema's `maxItems`).
const MAX_WEEKS: usize = 53;
/// The most chapters still to do that one syllabus sends (the input schema's `maxItems`).
const MAX_CHAPTERS: usize = 60;
/// What the doc says when the guardian asked for blocks but no stretch of the term has a meeting day.
const NO_BLOCK_DAYS: &str = "No school days left for weekly blocks";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    textbook_id: String,
    /// Absent: the term containing today, else the next one (a co-teacher can't list terms).
    #[serde(default)]
    term_id: Option<String>,
    /// Units a week; absent: the textbook's own pace.
    #[serde(default)]
    pace: Option<i64>,
    /// Present: also draft weekly blocks at this time and length.
    #[serde(default)]
    block: Option<BlockReq>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BlockReq {
    start_time: String,
    duration_min: i64,
}

/// One work unit still to do, in reading order (structure only).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Unit {
    number: Option<String>,
    title: Option<String>,
    page_from: Option<i64>,
    page_to: Option<i64>,
    /// Index into `Keep::chapters`.
    chapter: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Chapter {
    id: String,
    number: Option<String>,
    title: Option<String>,
}

/// One calendar week of the term (Monday to Sunday, cut to the plan's first and last day).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Week {
    first: NaiveDate,
    last: NaiveDate,
    school_days: u32,
    /// The guardian's name for a break in this week (kept locally; the model is told only `true`).
    brk: Option<String>,
}

/// A stretch of the term between breaks: one repeating block, from its first meeting day.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Segment {
    first: NaiveDate,
    end: NaiveDate,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BlockPlan {
    start_time: String,
    duration_min: i64,
    /// BYDAY codes, "MO,TU,WE,TH".
    byday: String,
    /// "Mon–Thu".
    days: String,
    segments: Vec<Segment>,
}

/// What the mapper re-allocates and renders with (never sent).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Keep {
    student_id: String,
    first_name: String,
    course_id: Option<String>,
    term_id: String,
    term_name: String,
    term_end: NaiveDate,
    textbook_id: String,
    book: String,
    /// The blocks' title: the course's, else the book's.
    block_title: String,
    unit_kind: String,
    pace: i64,
    units: Vec<Unit>,
    chapters: Vec<Chapter>,
    weeks: Vec<Week>,
    block: Option<BlockPlan>,
}

/// One week of an allocation: the units it covers (indexes in reading order), or a review week
/// for a chapter.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WeekPlan {
    pub units: Vec<usize>,
    pub review_of: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Allocation {
    pub weeks: Vec<WeekPlan>,
    /// Units that don't fit before the term ends.
    pub left_over: usize,
    /// Weeks up to and including the last one with a unit.
    pub weeks_needed: usize,
    /// School weeks left after the book is done (0 when it doesn't fit).
    pub spare_weeks: usize,
}

fn run_allocation(days: &[u32], chapters: &[usize], pace: i64, review_after: &[usize], reviews: usize) -> Allocation {
    let n = chapters.len();
    let rate = pace as f64 / 5.0;
    let (mut acc, mut next, mut left) = (0.0_f64, 0usize, reviews);
    let mut pending: Option<usize> = None;
    let mut weeks = Vec::with_capacity(days.len());
    for &d in days {
        let mut w = WeekPlan::default();
        if d == 0 {
            weeks.push(w);
            continue;
        }
        if let Some(ch) = pending.take() {
            w.review_of = Some(ch);
            weeks.push(w);
            continue;
        }
        acc += rate * d as f64;
        let take = (acc + 1e-9).floor();
        acc -= take;
        for _ in 0..take as usize {
            if next >= n {
                break;
            }
            w.units.push(next);
            let ch = chapters[next];
            let ends_chapter = next + 1 == n || chapters[next + 1] != ch;
            next += 1;
            if ends_chapter && left > 0 && pending.is_none() && review_after.contains(&ch) {
                pending = Some(ch);
                left -= 1;
            }
        }
        weeks.push(w);
    }
    let last = weeks.iter().rposition(|w| !w.units.is_empty() || w.review_of.is_some());
    let left_over = n - next;
    let weeks_needed = last.map_or(0, |i| i + 1);
    let spare_weeks = if left_over > 0 { 0 } else { days.iter().skip(weeks_needed).filter(|d| **d > 0).count() };
    Allocation { weeks, left_over, weeks_needed, spare_weeks }
}

/// Spread the units (each tagged with its chapter, in reading order) over the weeks (school days
/// in each) at `pace` units a week, at the Books screen's per-school-day rate (`pace / 5`, as
/// `books::projection::finish_date`). A week with no school days takes nothing. After the last unit
/// of a chapter in `review_after`, the next school week is a review week, but only while spare
/// weeks remain (counted without reviews); otherwise the review is dropped and the units go on.
/// A review never pushes a unit past the term: when weeks differ in length, fewer reviews are kept
/// (the first ones in reading order) until every unit still fits.
pub fn allocate(days: &[u32], chapters: &[usize], pace: i64, review_after: &[usize]) -> Allocation {
    let plain = run_allocation(days, chapters, pace, &[], 0);
    if review_after.is_empty() || plain.spare_weeks == 0 {
        return plain;
    }
    for reviews in (1..=plain.spare_weeks).rev() {
        let mut a = run_allocation(days, chapters, pace, review_after, reviews);
        if a.left_over == 0 {
            a.spare_weeks = plain.spare_weeks;
            return a;
        }
    }
    plain
}

/// The units of `kind` in reading order (depth first through the tree), each with its chapter
/// (the nearest chapter above it, else the unit itself).
fn reading_order(trees: &[Tree], kind: &str, chapter: Option<&Node>, out: &mut Vec<(Node, Node)>) {
    for t in trees {
        let ch = if t.node.kind == "chapter" { Some(&t.node) } else { chapter };
        if t.node.kind == kind {
            out.push((t.node.clone(), ch.unwrap_or(&t.node).clone()));
        } else {
            reading_order(&t.children, kind, ch, out);
        }
    }
}

/// (one, many) for a unit kind.
fn words(kind: &str) -> (&'static str, &'static str) {
    match kind {
        "lesson_step" => ("lesson", "lessons"),
        "page_range" => ("reading", "readings"),
        "chapter" => ("chapter", "chapters"),
        _ => ("section", "sections"),
    }
}

fn count(n: usize, kind: &str) -> String {
    let (one, many) = words(kind);
    format!("{n} {}", if n == 1 { one } else { many })
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

fn days_word(n: u32) -> String {
    format!("{n} school {}", if n == 1 { "day" } else { "days" })
}

fn unit_label(u: &Unit, i: usize) -> String {
    u.number.clone().or_else(|| u.title.clone()).unwrap_or_else(|| format!("#{}", i + 1))
}

fn chapter_label(c: &Chapter) -> String {
    match (&c.number, &c.title) {
        (Some(n), Some(t)) => format!("Chapter {n}: {t}"),
        (Some(n), None) => format!("Chapter {n}"),
        (None, Some(t)) => t.clone(),
        (None, None) => "the chapter".into(),
    }
}

/// "45–70" over the units' pages, when any are known.
fn pages(units: &[&Unit]) -> Option<String> {
    let from = units.iter().filter_map(|u| u.page_from).min();
    let to = units.iter().filter_map(|u| u.page_to.or(u.page_from)).max();
    match (from, to) {
        (Some(a), Some(b)) if a < b => Some(format!("{a}–{b}")),
        (Some(a), _) => Some(a.to_string()),
        (None, Some(b)) => Some(b.to_string()),
        _ => None,
    }
}

/// "Sections 1.4–2.3 (pp. 18–40)".
fn units_line(k: &Keep, idx: &[usize]) -> String {
    let (one, many) = words(&k.unit_kind);
    let us: Vec<&Unit> = idx.iter().map(|i| &k.units[*i]).collect();
    let first = unit_label(us[0], idx[0]);
    let mut s = if idx.len() == 1 {
        format!("{} {first}", capital(one))
    } else {
        format!("{} {first}–{}", capital(many), unit_label(us[us.len() - 1], idx[idx.len() - 1]))
    };
    if let Some(p) = pages(&us) {
        s.push_str(&if p.contains('–') { format!(" (pp. {p})") } else { format!(" (p. {p})") });
    }
    s
}

impl Syllabus {
    async fn build(&self, ctx: &Ctx, req: Req) -> CoreResult<Context> {
        let actor = ctx.actor()?;
        let pool = ctx.pool();
        // Household- and student-scoped: another household's textbook is NotFound.
        let tb = textbooks::get(pool, actor, &req.textbook_id).await?;
        if tb.row.status == "finished" {
            return Err(CoreError::invalid("textbookId", "That book is finished"));
        }
        let h = household::get(pool, &actor.household_id).await?;
        let today = time::local_date(Utc::now(), h.tz());
        let list = terms::list(pool, &actor.household_id).await?;
        let term_id = match &req.term_id {
            Some(id) => terms::get_in(pool, actor, id).await?.id,
            None => list
                .iter()
                .find(|t| time::parse_date(&t.term.end_date).is_ok_and(|e| e > today))
                .map(|t| t.term.id.clone())
                .ok_or_else(|| CoreError::invalid("termId", "Add a term first"))?,
        };
        let term = list.iter().find(|t| t.term.id == term_id).ok_or_else(|| CoreError::not_found("term"))?;
        let (start, end) = (time::parse_date(&term.term.start_date)?, time::parse_date(&term.term.end_date)?);
        // Counted from tomorrow, as "Projected finish" counts.
        let from = start.max(today + Duration::days(1));
        if from > end {
            return Err(CoreError::invalid("termId", "That term has ended"));
        }
        let pace = req.pace.unwrap_or(tb.row.pace_units_per_week);
        if !(1..=14).contains(&pace) {
            return Err(CoreError::invalid("pace", "Pace is 1 to 14 units a week"));
        }

        // The units still to do, in reading order (structure only: numbers, titles, pages).
        let all = structure::nodes(pool, &tb.row.id).await?;
        let (unit_kind, _) = projection::units(&all);
        let mut order = vec![];
        reading_order(&structure::build_tree(&all), &unit_kind, None, &mut order);
        if order.is_empty() {
            return Err(CoreError::invalid("textbookId", "Enter the book's structure first"));
        }
        let mut chapters: Vec<Chapter> = vec![];
        let mut units: Vec<Unit> = vec![];
        for (u, ch) in order.into_iter().filter(|(u, _)| u.status != "done") {
            let ci = match chapters.iter().position(|c| c.id == ch.id) {
                Some(i) => i,
                None => {
                    chapters.push(Chapter {
                        id: ch.id.clone(),
                        number: ch.number.as_deref().map(|s| cut(s.trim(), 20)).filter(|s| !s.is_empty()),
                        title: ch.title.as_deref().map(|s| cut(s.trim(), 120)).filter(|s| !s.is_empty()),
                    });
                    chapters.len() - 1
                }
            };
            units.push(Unit {
                number: u.number.as_deref().map(|s| cut(s.trim(), 20)).filter(|s| !s.is_empty()),
                title: u.title.as_deref().map(|s| cut(s.trim(), 120)).filter(|s| !s.is_empty()),
                page_from: u.page_from,
                page_to: u.page_to,
                chapter: ci,
            });
        }
        if units.is_empty() {
            return Err(CoreError::invalid(
                "textbookId",
                format!("Every {} in this book is done", words(&unit_kind).0),
            ));
        }
        if chapters.len() > MAX_CHAPTERS {
            return Err(CoreError::invalid(
                "textbookId",
                format!("This book has more than {MAX_CHAPTERS} chapters left; finish some first"),
            ));
        }

        // The term's weeks: school days in each, and any break (by the household's calendar).
        let cal = SchoolCalendar::from_terms(&list)?;
        let mut weeks: Vec<Week> = vec![];
        let mut monday = time::week_start(from);
        while monday <= end {
            let (lo, hi) = (monday.max(from), (monday + Duration::days(6)).min(end));
            let days: Vec<NaiveDate> = lo.iter_days().take_while(|d| *d <= hi).collect();
            let school: Vec<NaiveDate> = days.iter().copied().filter(|d| cal.is_school_day(*d)).collect();
            let brk = days.iter().find_map(|d| cal.break_on(*d)).map(|b| cut(b.trim(), 60));
            if !school.is_empty() || brk.is_some() {
                let (first, last) = match (school.first(), school.last()) {
                    (Some(a), Some(b)) => (*a, *b),
                    _ => (lo, (monday + Duration::days(4)).min(hi).max(lo)),
                };
                weeks.push(Week { first, last, school_days: school.len() as u32, brk });
            }
            monday += Duration::days(7);
        }
        if weeks.len() > MAX_WEEKS {
            return Err(CoreError::invalid("termId", "Terms longer than a year aren't supported"));
        }
        let days: Vec<u32> = weeks.iter().map(|w| w.school_days).collect();
        let unit_chapters: Vec<usize> = units.iter().map(|u| u.chapter).collect();
        let base = allocate(&days, &unit_chapters, pace, &[]);

        // Optional weekly blocks: the term's first `pace` school days a week (all of them at a pace
        // of five or more), one repeating block per stretch between breaks.
        let block = match &req.block {
            None => None,
            Some(b) => {
                if !(5..=240).contains(&b.duration_min) {
                    return Err(CoreError::invalid("block.durationMin", "Minutes are 5 to 240"));
                }
                let at = plan::school_time(&h, "block.startTime", &b.start_time, b.duration_min)?;
                let mut term_days: Vec<Weekday> =
                    term.term.school_days.split(',').filter_map(|d| time::parse_weekday_code(d.trim()).ok()).collect();
                term_days.sort_by_key(|w| w.num_days_from_monday());
                term_days.dedup();
                let meet: Vec<Weekday> = term_days.into_iter().take(pace as usize).collect();
                let mut segments = vec![];
                let mut run: Option<(NaiveDate, NaiveDate)> = None;
                let mut close = |run: &mut Option<(NaiveDate, NaiveDate)>| {
                    if let Some((a, z)) = run.take()
                        && let Some(first) = a
                            .iter_days()
                            .take_while(|d| *d <= z)
                            .find(|d| meet.contains(&d.weekday()) && cal.is_school_day(*d))
                    {
                        segments.push(Segment { first, end: z });
                    }
                };
                for d in from.iter_days().take_while(|d| *d <= end) {
                    if cal.break_on(d).is_some() {
                        close(&mut run);
                    } else {
                        run = Some((run.map_or(d, |r| r.0), d));
                    }
                }
                close(&mut run);
                let byday = meet.iter().map(|w| time::weekday_code(*w)).collect::<Vec<_>>().join(",");
                Some(BlockPlan {
                    start_time: at,
                    duration_min: b.duration_min,
                    byday,
                    days: plan::day_span(&meet),
                    segments,
                })
            }
        };

        let mut refs = Refs::default();
        let week_refs: Vec<Value> = weeks
            .iter()
            .map(|w| {
                json!({
                    "ref": refs.add("w", &time::format_date(w.first)),
                    "dates": short_range(w.first, w.last),
                    "schoolDays": w.school_days,
                    // A whole week off; a part-week break just has fewer school days.
                    "break": w.brk.is_some() && w.school_days == 0,
                })
            })
            .collect();
        let chapter_refs: Vec<Value> = chapters
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let mine: Vec<&Unit> = units.iter().filter(|u| u.chapter == i).collect();
                let mut o = Map::new();
                o.insert("ref".into(), json!(refs.add("n", &c.id)));
                if let Some(n) = &c.number {
                    o.insert("number".into(), json!(n));
                }
                if let Some(t) = &c.title {
                    o.insert("title".into(), json!(t));
                }
                o.insert("units".into(), json!(mine.len()));
                if let Some(p) = pages(&mine) {
                    o.insert("pages".into(), json!(p));
                }
                Value::Object(o)
            })
            .collect();
        let breaks = term
            .breaks
            .iter()
            .filter(|b| {
                let (a, z) = (time::parse_date(&b.start_date), time::parse_date(&b.end_date));
                matches!((a, z), (Ok(a), Ok(z)) if a <= end && z >= from)
            })
            .count();
        let book = cut(tb.book.title.trim(), 200);
        let course = tb.course_title.as_deref().map(|c| cut(c.trim(), 200)).filter(|c| !c.is_empty());
        let blocks = match &block {
            None => "none".to_string(),
            Some(b) => format!("{} at {}, {} minutes", b.days, b.start_time, b.duration_min),
        };
        let prompt = json!({
            "course": course.clone().unwrap_or_else(|| book.clone()),
            "book": book,
            "term": { "name": cut(term.term.name.trim(), 60), "weeks": weeks.len(), "breaks": breaks },
            "plan": {
                "unitKind": unit_kind,
                "pace": pace,
                "weeksNeeded": base.weeks_needed,
                "spareWeeks": base.spare_weeks,
                "leftOver": base.left_over,
                // Whether (and how) blocks were asked for changes the drafts, so it is part of what
                // the cache keys on (planning C1).
                "blocks": blocks,
            },
            "weeks": week_refs,
            "chapters": chapter_refs,
        });
        let s = students::get_in(pool, actor, &tb.row.student_id).await?;
        let keep = Keep {
            student_id: s.id.clone(),
            first_name: s.display_name.split_whitespace().next().unwrap_or_default().to_string(),
            course_id: tb.row.course_id.clone(),
            term_id: term.term.id.clone(),
            term_name: term.term.name.trim().to_string(),
            term_end: end,
            textbook_id: tb.row.id.clone(),
            block_title: course.unwrap_or_else(|| book.clone()),
            book,
            unit_kind,
            pace,
            units,
            chapters,
            weeks,
            block,
        };
        let keep = serde_json::to_value(keep).map_err(CoreError::internal)?;
        Ok(Context::new(prompt, DataClass::D1, vec![s.id], refs).with_keep(keep))
    }
}

#[async_trait]
impl AiFeature for Syllabus {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        self.build(ctx, req).await
    }

    /// The syllabus document (and, when asked, the weekly blocks as one batch). Review weeks come
    /// from the model's `reviewAfter` (chapters Hearth sent, at most the spare weeks); everything
    /// else, from the weeks and units to every date, count and page, comes from code.
    async fn drafts(&self, ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let k: Keep = serde_json::from_value(c.keep.clone()).map_err(CoreError::internal)?;
        let overview = required_text("overview", out["overview"].as_str().unwrap_or(""))?;
        let chapter_of = |r: &str, field: &str| -> CoreResult<usize> {
            let id = c.refs.id("n", r, field)?;
            k.chapters.iter().position(|ch| ch.id == id).ok_or_else(|| CoreError::internal("unknown chapter"))
        };
        let mut review: Vec<usize> = vec![];
        for (i, r) in out["reviewAfter"].as_array().into_iter().flatten().enumerate() {
            let ch = chapter_of(r.as_str().unwrap_or(""), &format!("reviewAfter[{i}]"))?;
            if !review.contains(&ch) {
                review.push(ch);
            }
        }
        let mut focus: Vec<Option<String>> = vec![None; k.chapters.len()];
        for (i, f) in out["chapterFocus"].as_array().into_iter().flatten().enumerate() {
            let ch = chapter_of(f["chapter"].as_str().unwrap_or(""), &format!("chapterFocus[{i}].chapter"))?;
            if focus[ch].is_some() {
                return Err(CoreError::invalid(format!("chapterFocus[{i}].chapter"), "One line per chapter"));
            }
            focus[ch] = Some(required_text(&format!("chapterFocus[{i}].text"), f["text"].as_str().unwrap_or(""))?);
        }
        // The model's words sit in the body beside code's numbers, and the prompt tells it to write
        // none: any number in the overview or a focus line is the model's own, so the inbox says
        // "Check numbers" (IDEA_ADDENDUM 15). Every number, not only ones missing from the prompt:
        // the prompt's dates, page spans and counts would let a made-up "11 weeks" through.
        let mut stray: Vec<String> = vec![];
        for text in std::iter::once(&overview).chain(focus.iter().flatten()) {
            for n in evidence::unsourced_numbers(text, "") {
                if !stray.contains(&n) {
                    stray.push(n);
                }
            }
        }

        let days: Vec<u32> = k.weeks.iter().map(|w| w.school_days).collect();
        let unit_chapters: Vec<usize> = k.units.iter().map(|u| u.chapter).collect();
        let a = allocate(&days, &unit_chapters, k.pace, &review);

        // The body: code's numbers and dates around the model's words.
        let kind = k.unit_kind.as_str();
        let mut head = format!("Pace: {} a week · {} left", count(k.pace as usize, kind), count(k.units.len(), kind));
        let last_unit = a.weeks.iter().rposition(|w| !w.units.is_empty());
        match last_unit {
            _ if a.left_over > 0 => head.push_str(&format!(" · {} won't fit in this term", count(a.left_over, kind))),
            Some(i) => head
                .push_str(&format!(" · finishes the week of {}", time::week_start(k.weeks[i].first).format("%b %-d"))),
            None => {}
        }
        let mut lines = vec![head, String::new(), overview];
        let shown = a.weeks.iter().rposition(|w| !w.units.is_empty() || w.review_of.is_some());
        let mut out_weeks = vec![];
        for (i, (w, p)) in k.weeks.iter().zip(&a.weeks).enumerate() {
            let mut heading = format!("Week {} · {}", i + 1, short_range(w.first, w.last));
            if w.school_days > 0 {
                heading.push_str(&format!(" · {}", days_word(w.school_days)));
                if let Some(b) = &w.brk {
                    heading.push_str(&format!(" · {b}"));
                }
            }
            let touched: Vec<usize> = {
                let mut v: Vec<usize> = p.units.iter().map(|u| k.units[*u].chapter).collect();
                v.dedup();
                v
            };
            let focus_text: Vec<String> = touched.iter().filter_map(|ch| focus[*ch].clone()).collect();
            if shown.is_some_and(|s| i <= s) {
                lines.push(String::new());
                lines.push(heading);
                if let Some(ch) = p.review_of {
                    lines.push(format!("Review week · Focus: review {}", chapter_label(&k.chapters[ch])));
                } else if !p.units.is_empty() {
                    lines.push(units_line(&k, &p.units));
                    if !focus_text.is_empty() {
                        lines.push(format!("Focus: {}", focus_text.join(" · ")));
                    }
                } else if w.school_days == 0 {
                    lines.push(format!("{}, no lessons", w.brk.as_deref().unwrap_or("Break")));
                } else {
                    lines.push(format!("No new {}", words(kind).1));
                }
            }
            let mut o = Map::new();
            o.insert("n".into(), json!(i + 1));
            o.insert("start".into(), json!(time::format_date(w.first)));
            o.insert("end".into(), json!(time::format_date(w.last)));
            o.insert("schoolDays".into(), json!(w.school_days));
            if let Some(b) = &w.brk {
                o.insert("break".into(), json!(b));
            }
            o.insert("review".into(), json!(p.review_of.is_some()));
            let us: Vec<Value> = p
                .units
                .iter()
                .map(|u| {
                    let u = &k.units[*u];
                    let mut m = Map::new();
                    for (key, v) in [
                        ("number", u.number.clone().map(Value::from)),
                        ("title", u.title.clone().map(Value::from)),
                        ("pageFrom", u.page_from.map(Value::from)),
                        ("pageTo", u.page_to.map(Value::from)),
                    ] {
                        if let Some(v) = v {
                            m.insert(key.into(), v);
                        }
                    }
                    Value::Object(m)
                })
                .collect();
            o.insert("units".into(), json!(us));
            if !focus_text.is_empty() {
                o.insert("focus".into(), json!(focus_text));
            }
            out_weeks.push(Value::Object(o));
        }
        let spare = shown.map_or(k.weeks.len(), |s| k.weeks.len() - s - 1);
        let spare_school = k.weeks.iter().rev().take(spare).filter(|w| w.school_days > 0).count();
        if spare_school > 0 {
            lines.push(String::new());
            lines.push(format!(
                "Then {spare_school} spare school {} to the end of the term.",
                if spare_school == 1 { "week" } else { "weeks" }
            ));
        }
        if a.left_over > 0 {
            let rest: Vec<usize> = (k.units.len() - a.left_over..k.units.len()).collect();
            let (first, last) = (rest[0], rest[rest.len() - 1]);
            let span = if first == last {
                unit_label(&k.units[first], first)
            } else {
                format!("{}–{}", unit_label(&k.units[first], first), unit_label(&k.units[last], last))
            };
            lines.push(String::new());
            lines.push(format!("Carried into the next term: {} ({span})", count(a.left_over, kind)));
        }
        // Blocks were asked for but no stretch of the term has a meeting day: say so where the
        // guardian reads it (the inbox shows the body, not `meta`).
        if k.block.as_ref().is_some_and(|b| b.segments.is_empty()) {
            lines.push(String::new());
            lines.push(format!("{NO_BLOCK_DAYS}."));
        }

        let title = format!("Syllabus: {} · {} ({})", k.book, k.term_name, k.first_name);
        let mut extra = json!({
            "studentIds": [k.student_id],
            "termId": k.term_id,
            "textbookId": k.textbook_id,
            "pace": k.pace,
            "unitKind": k.unit_kind,
            "weeks": out_weeks,
        });
        if let Some(cid) = &k.course_id {
            extra["courseId"] = json!(cid);
        }
        let mut doc = Proposal::document("syllabus", &title, &lines.join("\n"), extra);

        // The weekly blocks, one repeating block per stretch between breaks, as one batch.
        let mut all = vec![];
        if let Some(b) = &k.block {
            if b.segments.is_empty() {
                doc.meta = json!({ "note": NO_BLOCK_DAYS });
            } else {
                let h = household::get(ctx.pool(), &ctx.actor()?.household_id).await?;
                let cat = categories::by_key(ctx.pool(), &h.id, &categories::student_key(&k.student_id)).await?.id;
                let mut parts = vec![];
                for seg in &b.segments {
                    let nb = NewBlock {
                        title: k.block_title.clone(),
                        category_id: cat.clone(),
                        start_at: plan::utc_start(seg.first, &b.start_time, &h)?,
                        duration_min: b.duration_min,
                        rrule: Some(format!("FREQ=WEEKLY;BYDAY={};UNTIL={}", b.byday, plan::until(seg.end, &h))),
                        student_ids: vec![k.student_id.clone()],
                        ..Default::default()
                    };
                    let repeats =
                        format!("{} at {}, {}", b.days, plan::clock(&b.start_time), short_range(seg.first, seg.end));
                    parts.push(plan::recurring_create(ctx, nb, &h, &repeats).await?);
                }
                let summary = format!(
                    "Weekly {} blocks, {} {}, {} min, through {}",
                    k.block_title,
                    b.days,
                    plan::clock(&b.start_time),
                    b.duration_min,
                    k.term_end.format("%b %-d")
                );
                all.push(plan::batch(&summary, parts, json!({ "termId": k.term_id })));
            }
        }
        if !stray.is_empty() {
            if !doc.meta.is_object() {
                doc.meta = json!({});
            }
            doc.meta["warnings"] = json!(["number_not_in_evidence"]);
            doc.meta["unsourced"] = json!(stray);
        }
        all.insert(0, doc);
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;
    use hearth_core::books::{self, structure::NodeInput};

    use super::*;
    use crate::ai_features::testing::{AiKit, local_today, seed_answer_key};

    struct Setup {
        textbook: String,
        term: String,
        /// The term's first day: next Monday.
        monday: NaiveDate,
    }

    fn day(d: NaiveDate) -> String {
        time::format_date(d)
    }

    /// Eli's "Ratios and Rates" (three chapters of four sections, all to do; pages on 1.1 and 1.4;
    /// a companion and an answer key that must never be sent), and the "Winter" term: eight weeks
    /// from next Monday with "Family visit" (a break) in its fourth week.
    async fn setup(a: &AiKit) -> Setup {
        let (k, pool) = (&a.k, &a.k.app.pool);
        let monday = time::week_start(local_today(k).await) + Duration::days(7);
        let tb = books::textbooks::add(
            pool,
            &k.guardian,
            books::textbooks::TextbookInput {
                book: Some(books::BookInput {
                    title: "Ratios and Rates".into(),
                    kind: "textbook".into(),
                    ..Default::default()
                }),
                student_id: k.eli.clone(),
                course_id: Some(k.course.clone()),
                pace_units_per_week: Some(3),
                companions: vec!["Solutions Manual (owned)".into()],
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .row
        .id;
        let tree = structure::quick_entry(
            pool,
            &k.guardian,
            structure::QuickEntry {
                textbook_id: tb.clone(),
                chapters: 3,
                chapter_titles: vec!["Ratios".into()],
                sections_per_chapter: vec![4],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        for (i, (from, to)) in [(0, (1, 6)), (3, (19, 24))] {
            let n = &tree[0].children[i].node;
            structure::upsert(
                pool,
                &k.guardian,
                NodeInput {
                    id: Some(n.id.clone()),
                    textbook_id: tb.clone(),
                    parent_id: n.parent_id.clone(),
                    kind: n.kind.clone(),
                    number: n.number.clone(),
                    page_from: Some(from),
                    page_to: Some(to),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        }
        seed_answer_key(k, &tb, &[("1.1.1", "S3cr3t-42")]).await;
        let term = terms::create(
            pool,
            &k.guardian,
            terms::NewTerm {
                name: "Winter".into(),
                start_date: day(monday),
                end_date: day(monday + Duration::days(53)),
                school_days: None,
            },
        )
        .await
        .unwrap()
        .id;
        terms::add_break(
            pool,
            &k.guardian,
            &term,
            "Family visit",
            &day(monday + Duration::days(21)),
            &day(monday + Duration::days(25)),
        )
        .await
        .unwrap();
        Setup { textbook: tb, term, monday }
    }

    async fn hh(a: &AiKit) -> hearth_core::household::Household {
        household::get(&a.k.app.pool, &a.k.guardian.household_id).await.unwrap()
    }

    fn input(s: &Setup) -> Value {
        json!({ "textbookId": s.textbook, "termId": s.term, "pace": 4,
                "block": { "startTime": "09:00", "durationMin": 45 } })
    }

    fn numbers(w: &Value) -> Vec<String> {
        w["units"].as_array().unwrap().iter().map(|u| u["number"].as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn allocate_follows_the_pace_breaks_and_reviews() {
        let ch: Vec<usize> = (0..12).map(|i| i / 4).collect();
        let five = [5, 5, 5, 0, 5, 5, 5, 5];
        // Pace 4 over 5-day weeks, a review after chapter 1, a break in week 4.
        let a = allocate(&five, &ch, 4, &[0]);
        let sizes: Vec<usize> = a.weeks.iter().map(|w| w.units.len()).collect();
        assert_eq!(sizes, [4, 0, 4, 0, 4, 0, 0, 0]);
        assert_eq!(a.weeks[1].review_of, Some(0));
        assert_eq!(a.weeks[3], WeekPlan::default(), "the break week");
        assert_eq!((a.left_over, a.spare_weeks), (0, 4));
        let all: Vec<usize> = a.weeks.iter().flat_map(|w| w.units.clone()).collect();
        assert_eq!(all, (0..12).collect::<Vec<_>>(), "every unit once, in order");
        // Without reviews: three weeks, four spare.
        let plain = allocate(&five, &ch, 4, &[]);
        assert_eq!((plain.weeks_needed, plain.spare_weeks), (3, 4));
        // Pace 3: three a week.
        let three = allocate(&five, &ch, 3, &[]);
        assert!(three.weeks.iter().filter(|w| !w.units.is_empty()).all(|w| w.units.len() == 3));
        // A 3-day week at pace 4 takes floor(2.4) = 2 and carries the rest: 2, then 4.4 → 4, …
        let short = allocate(&[3, 5, 5], &ch, 4, &[]);
        assert_eq!(short.weeks.iter().map(|w| w.units.len()).collect::<Vec<_>>(), [2, 4, 4]);
        assert_eq!(short.left_over, 2, "the term is too short");
        assert_eq!(short.spare_weeks, 0);
        // No spare weeks: the review is dropped and the units go on.
        let tight = allocate(&[5, 5, 5], &ch, 4, &[0, 1]);
        assert!(tight.weeks.iter().all(|w| w.review_of.is_none()));
        assert_eq!(tight.weeks.iter().map(|w| w.units.len()).sum::<usize>(), 12);
        // Only as many reviews as spare weeks: one spare week, two chapters asking.
        let one = allocate(&[5, 5, 5, 5], &ch, 4, &[0, 1]);
        assert_eq!(one.weeks.iter().filter(|w| w.review_of.is_some()).count(), 1);
        assert_eq!(one.left_over, 0);
        // A review never pushes units past the term: the spare week here is a short one (2 days),
        // so a review in a full week would leave 3 units over; the review is dropped instead.
        let two: Vec<usize> = (0..10).map(|i| i / 5).collect();
        let short_spare = allocate(&[5, 5, 2], &two, 5, &[0]);
        assert_eq!(short_spare.left_over, 0);
        assert!(short_spare.weeks.iter().all(|w| w.review_of.is_none()));
        assert_eq!(short_spare.weeks.iter().map(|w| w.units.len()).collect::<Vec<_>>(), [5, 5, 0]);
    }

    /// The syllabus's weeks agree with the Books screen's "Projected finish" (planning C9).
    #[tokio::test]
    async fn the_syllabus_finishes_when_the_books_screen_says() {
        let a = AiKit::new("syllabus").await;
        let s = setup(&a).await;
        let ctx = Ctx::new(a.k.app.clone(), Some(a.k.guardian.clone()), None);
        let list = terms::list(&a.k.app.pool, &a.k.guardian.household_id).await.unwrap();
        let cal = SchoolCalendar::from_terms(&list).unwrap();
        let today = local_today(&a.k).await;
        for pace in [1, 2, 3, 4, 7] {
            let req =
                Req { textbook_id: s.textbook.clone(), term_id: Some(s.term.clone()), pace: Some(pace), block: None };
            let c = Syllabus.build(&ctx, req).await.unwrap();
            let k: Keep = serde_json::from_value(c.keep.clone()).unwrap();
            let days: Vec<u32> = k.weeks.iter().map(|w| w.school_days).collect();
            let chapters: Vec<usize> = k.units.iter().map(|u| u.chapter).collect();
            let alloc = allocate(&days, &chapters, pace, &[]);
            let finish = projection::finish_date(&cal, today, 12, pace, Some(k.term_end));
            match alloc.weeks.iter().rposition(|w| !w.units.is_empty()) {
                Some(i) if alloc.left_over == 0 => {
                    let f = finish.unwrap();
                    assert!(k.weeks[i].first <= f && f <= k.weeks[i].last, "pace {pace}: {f} in week {}", i + 1);
                }
                _ => assert!(
                    finish.is_none_or(|f| f > k.term_end),
                    "pace {pace}: {} left over, finish {finish:?}",
                    alloc.left_over
                ),
            }
        }
    }

    /// The S321 Check: from the textbook's structure, a term and a pace, one group of pending
    /// drafts lands in the inbox (the syllabus and the weekly blocks as one batch); the calendar,
    /// weeks and pages come from code; nothing changes until the guardian accepts.
    #[tokio::test]
    async fn syllabus_lands_in_the_drafts_inbox() {
        let a = AiKit::new("syllabus").await;
        let s = setup(&a).await;
        let h = hh(&a).await;
        let before = (a.live_counts().await, a.count("structure_node").await, a.count("term").await);

        let out = a.run(&a.k.guardian, "syllabus", input(&s)).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"], "the one model call is in the AI log");
        let drafts = a.pending("syllabus").await;
        assert_eq!(drafts.len(), 2, "{drafts:#?}");
        let ids: Vec<Value> = drafts.iter().map(|d| d["id"].clone()).collect();
        assert_eq!(out["draftIds"], json!(ids));
        assert!(drafts.iter().all(|d| d["source"] == "ai" && d["promptVersion"] == "syllabus@1"));
        let group = &drafts[0]["payload"]["meta"]["groupId"];
        assert!(group.is_string() && drafts.iter().all(|d| &d["payload"]["meta"]["groupId"] == group));
        let shape: Vec<(&str, &str)> =
            drafts.iter().map(|d| (d["targetType"].as_str().unwrap(), d["payload"]["op"].as_str().unwrap())).collect();
        assert_eq!(shape, [("documents", "create"), ("schedule", "batch")]);
        assert!(drafts.iter().all(|d| d["payload"]["meta"]["warnings"].is_null()), "{drafts:#?}");

        // The syllabus: weeks, units, review and break from code.
        let doc = &drafts[0]["payload"]["data"];
        assert_eq!(doc["kind"], "syllabus");
        assert_eq!(doc["title"], "Syllabus: Ratios and Rates · Winter (Eli)");
        assert_eq!(out["summary"], doc["title"]);
        assert_eq!((doc["textbookId"].clone(), doc["termId"].clone()), (json!(s.textbook), json!(s.term)));
        assert_eq!((doc["studentIds"].clone(), doc["courseId"].clone()), (json!([a.k.eli]), json!(a.k.course)));
        let weeks = doc["weeks"].as_array().unwrap();
        assert_eq!(weeks.len(), 8);
        assert_eq!(numbers(&weeks[0]), ["1.1", "1.2", "1.3", "1.4"], "reading order");
        assert_eq!(weeks[0]["start"], day(s.monday));
        assert_eq!(weeks[1]["review"], true, "the fixture's review after n1");
        assert_eq!(numbers(&weeks[2]), ["2.1", "2.2", "2.3", "2.4"]);
        assert_eq!((weeks[3]["break"].as_str(), weeks[3]["schoolDays"].as_i64()), (Some("Family visit"), Some(0)));
        assert!(numbers(&weeks[3]).is_empty());
        assert_eq!(numbers(&weeks[4]), ["3.1", "3.2", "3.3", "3.4"]);
        let all: Vec<String> = weeks.iter().flat_map(numbers).collect();
        assert_eq!(all.len(), 12, "every unit once: {all:?}");
        assert_eq!(weeks[0]["focus"], json!(["Build ratio tables and compare quantities."]));
        let body = doc["body"].as_str().unwrap();
        for want in [
            "Pace: 4 sections a week · 12 sections left · finishes the week of",
            "This term works through ratios",
            "Week 1 · ",
            "Sections 1.1–1.4 (pp. 1–24)",
            "Focus: Build ratio tables and compare quantities.",
            "Review week · Focus: review Chapter 1: Ratios",
            "Family visit, no lessons",
            "Then 3 spare school weeks to the end of the term.",
        ] {
            assert!(body.contains(want), "{want:?} not in {body}");
        }

        // The blocks: one repeating block per stretch between breaks, Mon–Thu at 9:00 (pace 4).
        let batch = &drafts[1]["payload"];
        let changes = batch["data"]["changes"].as_array().unwrap();
        assert_eq!(changes.len(), 2);
        for (c, (first, end)) in changes.iter().zip([(0, 20), (28, 53)]) {
            let d = &c["data"];
            assert_eq!(c["op"], "create");
            assert_eq!(d["title"], "Math 5");
            assert_eq!(d["studentIds"], json!([a.k.eli]));
            assert_eq!(d["durationMin"], 45);
            assert_eq!(d["startAt"], json!(plan::utc_start(s.monday + Duration::days(first), "09:00", &h).unwrap()));
            let rule = d["rrule"].as_str().unwrap();
            assert!(rule.contains("BYDAY=MO,TU,WE,TH"), "{rule}");
            assert!(rule.ends_with(&format!("UNTIL={}", plan::until(s.monday + Duration::days(end), &h))), "{rule}");
        }
        let end = (s.monday + Duration::days(53)).format("%b %-d");
        assert_eq!(batch["meta"]["summary"], format!("Weekly Math 5 blocks, Mon–Thu 9:00, 45 min, through {end}"));
        assert_eq!(batch["meta"]["changes"].as_array().unwrap().len(), 2);
        assert!(batch["meta"]["changes"][0]["after"]["repeats"].as_str().unwrap().starts_with("Mon–Thu at 9:00, "));

        // A pending draft changes nothing.
        assert_eq!((a.live_counts().await, a.count("structure_node").await, a.count("term").await), before);

        // The model saw structure and the calendar only: refs, no names, ids, key, companion or
        // break name.
        let sent = a.sent();
        for never in [
            "Eli",
            "Student A",
            a.k.eli.as_str(),
            s.textbook.as_str(),
            s.term.as_str(),
            a.k.course.as_str(),
            "S3cr3t-42",
            "Solutions Manual",
            "Family visit",
        ] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        // (The gateway folds typographic dashes to ASCII before sending.)
        for want in ["Ratios and Rates", "Math 5", "\\\"ref\\\": \\\"n1\\\"", "Mon-Thu at 09:00, 45 minutes"] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }
        // Dates and numbers come from code, never from the model.
        let fixture =
            std::fs::read_to_string(crate::ai_features::testing::fixtures("syllabus").join("syllabus_1.json")).unwrap();
        assert!(!regex::Regex::new(r"\d{4}-\d{2}-\d{2}").unwrap().is_match(&fixture), "no dates");
        let words = regex::Regex::new(r#""n[0-9]+""#).unwrap().replace_all(&fixture, "");
        assert!(!words.chars().any(|c| c.is_ascii_digit()), "no numbers outside chapter refs: {words}");
    }

    /// Accepting the batch creates both repeating blocks through `schedule.createBlock`: four
    /// lessons a week, none in the break; accepting the syllabus itself writes nothing.
    #[tokio::test]
    async fn accepting_syllabus_blocks_applies_the_batch() {
        let a = AiKit::new("syllabus").await;
        let s = setup(&a).await;
        let h = hh(&a).await;
        a.run(&a.k.guardian, "syllabus", input(&s)).await.unwrap();
        let drafts = a.pending("syllabus").await;
        let blocks = a.count("schedule_block").await;
        a.k.guardian("draft.accept", json!({ "id": drafts[0]["id"] })).await.unwrap();
        assert_eq!(a.count("schedule_block").await, blocks, "the document writes nothing");
        let r = a.k.guardian("draft.accept", json!({ "id": drafts[1]["id"] })).await.unwrap();
        assert_eq!(a.count("schedule_block").await, blocks + 2);
        let made: Vec<String> =
            r["result"]["results"].as_array().unwrap().iter().map(|b| b["id"].as_str().unwrap().to_string()).collect();
        for (week, want) in [(0, 4), (1, 4), (2, 4), (3, 0), (4, 4), (7, 4)] {
            let from = plan::utc_start(s.monday + Duration::days(7 * week), "00:00", &h).unwrap();
            let to = plan::utc_start(s.monday + Duration::days(7 * week + 7), "00:00", &h).unwrap();
            let occ = a.k.guardian("schedule.listRange", json!({ "from": from, "to": to })).await.unwrap();
            let mine = occ
                .as_array()
                .unwrap()
                .iter()
                .filter(|o| made.iter().any(|m| o["blockId"].as_str() == Some(m.as_str())))
                .count();
            assert_eq!(mine, want, "week {}", week + 1);
        }
        assert!(a.pending("syllabus").await.is_empty());
    }

    /// Without `block`, the syllabus is one document; whether (and how) blocks are asked for is in
    /// the prompt, so a cached answer is never served for other block options (planning C1).
    #[tokio::test]
    async fn syllabus_block_options_are_not_served_from_another_run() {
        let a = AiKit::new("syllabus").await;
        let s = setup(&a).await;
        let h = hh(&a).await;
        let first = a.run(&a.k.guardian, "syllabus", input(&s)).await.unwrap();
        assert_eq!(first["draftIds"].as_array().unwrap().len(), 2);
        let plain = json!({ "textbookId": s.textbook, "termId": s.term, "pace": 4 });
        let second = a.run(&a.k.guardian, "syllabus", plain.clone()).await.unwrap();
        let ids = second["draftIds"].as_array().unwrap().clone();
        assert_eq!(ids.len(), 1, "one document, not the first run's two drafts");
        let doc = a.k.guardian("draft.get", json!({ "id": ids[0] })).await.unwrap();
        assert_eq!(doc["targetType"], "documents");
        assert!(doc["payload"]["meta"]["groupId"].is_null());
        let mut later = input(&s);
        later["block"]["startTime"] = json!("10:00");
        let third = a.run(&a.k.guardian, "syllabus", later).await.unwrap();
        let batch = a.k.guardian("draft.get", json!({ "id": third["draftIds"][1] })).await.unwrap();
        assert_eq!(
            batch["payload"]["data"]["changes"][0]["data"]["startAt"],
            json!(plan::utc_start(s.monday, "10:00", &h).unwrap())
        );
        assert_eq!(a.requests().len(), 3, "three different prompts");
        // The same request again is served from the cache and returns the same pending drafts.
        let again = a.run(&a.k.guardian, "syllabus", plain).await.unwrap();
        assert_eq!(again["draftIds"], second["draftIds"]);
        assert_eq!(a.requests().len(), 3);
    }

    /// Blocks asked for, but the only stretch of the term has no meeting day (pace 1 meets on
    /// Mondays; the one Monday is a break): the syllabus is stored alone and says why (planning C12).
    #[tokio::test]
    async fn no_meeting_day_left_stores_the_syllabus_alone() {
        let a = AiKit::new("syllabus").await;
        let s = setup(&a).await;
        let pool = &a.k.app.pool;
        let monday = s.monday + Duration::days(56);
        let term = terms::create(
            pool,
            &a.k.guardian,
            terms::NewTerm {
                name: "Short".into(),
                start_date: day(monday),
                end_date: day(monday + Duration::days(4)),
                school_days: None,
            },
        )
        .await
        .unwrap()
        .id;
        terms::add_break(pool, &a.k.guardian, &term, "Day off", &day(monday), &day(monday)).await.unwrap();
        let input = json!({ "textbookId": s.textbook, "termId": term, "pace": 1,
                            "block": { "startTime": "09:00", "durationMin": 45 } });
        let out = a.run(&a.k.guardian, "syllabus", input).await.unwrap();
        assert_eq!(out["draftIds"].as_array().unwrap().len(), 1);
        let drafts = a.pending("syllabus").await;
        assert_eq!(drafts.len(), 1);
        assert_eq!(drafts[0]["targetType"], "documents");
        assert_eq!(drafts[0]["payload"]["meta"]["note"], NO_BLOCK_DAYS);
        let body = drafts[0]["payload"]["data"]["body"].as_str().unwrap();
        assert!(body.contains("No school days left for weekly blocks."), "{body}");
    }

    /// No term, an ended term, a pace or block out of range, a book without structure and a
    /// finished book are refused before the model is called.
    #[tokio::test]
    async fn syllabus_refuses_a_finished_book_or_ended_term() {
        let a = AiKit::new("syllabus").await;
        let pool = &a.k.app.pool;
        // No term yet, and none named: "Add a term first".
        let e = a.run(&a.k.guardian, "syllabus", json!({ "textbookId": a.k.eli_textbook })).await.unwrap_err();
        assert!(
            matches!(&e, CoreError::Invalid { field, message } if field == "termId" && message == "Add a term first"),
            "{e:?}"
        );
        let s = setup(&a).await;
        let today = local_today(&a.k).await;
        let old = terms::create(
            pool,
            &a.k.guardian,
            terms::NewTerm {
                name: "Fall".into(),
                start_date: day(today - Duration::days(90)),
                end_date: day(today - Duration::days(10)),
                school_days: None,
            },
        )
        .await
        .unwrap()
        .id;
        let bare = books::textbooks::add(
            pool,
            &a.k.guardian,
            books::textbooks::TextbookInput {
                book: Some(books::BookInput {
                    title: "Empty Book".into(),
                    kind: "textbook".into(),
                    ..Default::default()
                }),
                student_id: a.k.eli.clone(),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .row
        .id;
        let cases = [
            (json!({ "textbookId": s.textbook, "termId": old }), "termId", "That term has ended"),
            (json!({ "textbookId": s.textbook, "termId": s.term, "pace": 15 }), "pace", "Pace is 1 to 14 units a week"),
            (
                json!({ "textbookId": s.textbook, "termId": s.term,
                        "block": { "startTime": "16:00", "durationMin": 45 } }),
                "block.startTime",
                "Outside the school day (8:00–15:00)",
            ),
            (
                json!({ "textbookId": s.textbook, "termId": s.term,
                        "block": { "startTime": "09:00", "durationMin": 300 } }),
                "block.durationMin",
                "Minutes are 5 to 240",
            ),
            (json!({ "textbookId": bare, "termId": s.term }), "textbookId", "Enter the book's structure first"),
        ];
        for (input, f, m) in cases {
            let e = a.run(&a.k.guardian, "syllabus", input).await.unwrap_err();
            assert!(matches!(&e, CoreError::Invalid { field, message } if field == f && message == m), "{e:?}");
        }
        books::textbooks::set_status(pool, &a.k.guardian, &s.textbook, "finished", &day(today)).await.unwrap();
        let e = a.run(&a.k.guardian, "syllabus", input(&s)).await.unwrap_err();
        assert!(
            matches!(&e, CoreError::Invalid { field, message } if field == "textbookId" && message == "That book is finished"),
            "{e:?}"
        );
        assert!(a.requests().is_empty(), "the model is never called");
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// A chapter Hearth didn't send, or two focus lines for one chapter, are refused after the
    /// model answers; nothing is stored.
    /// The prompt says "Do not write numbers": a count in the model's overview or a focus line is
    /// its own, even one that also appears somewhere in the prompt (a date, a page, a week count),
    /// so the syllabus is marked "Check numbers". The blocks batch carries no model words.
    #[tokio::test]
    async fn a_number_in_the_syllabus_prose_says_check_numbers() {
        let mut a = AiKit::new("syllabus").await;
        let s = setup(&a).await;
        let answer = json!({
            "overview": "At this pace you will finish all 9 chapters in 11 weeks, with 4 review weeks to spare.",
            "reviewAfter": [],
            "chapterFocus": [{ "chapter": "n1", "text": "Master 3 kinds of ratio table." }],
        });
        a.mock_with(|m| m.on("syllabus@1", [MockReply::Json(answer)]));
        a.run(&a.k.guardian, "syllabus", input(&s)).await.unwrap();
        let drafts = a.pending("syllabus").await;
        assert_eq!(drafts.len(), 2, "{drafts:#?}");
        let meta = &drafts[0]["payload"]["meta"];
        assert_eq!(meta["warnings"], json!(["number_not_in_evidence"]), "{meta:#?}");
        assert_eq!(meta["unsourced"], json!(["9", "11", "4", "3"]));
        assert!(drafts[1]["payload"]["meta"]["warnings"].is_null(), "the batch is code's");

        // Words alone (and chapter refs) add no warning: the fixture's answer is checked above.
        let mut a = AiKit::new("syllabus").await;
        let s = setup(&a).await;
        let answer = json!({ "overview": "A steady term of ratios, then rates.", "reviewAfter": ["n1"],
                             "chapterFocus": [{ "chapter": "n2", "text": "Unit rates." }] });
        a.mock_with(|m| m.on("syllabus@1", [MockReply::Json(answer)]));
        a.run(&a.k.guardian, "syllabus", input(&s)).await.unwrap();
        let drafts = a.pending("syllabus").await;
        assert!(drafts.iter().all(|d| d["payload"]["meta"]["warnings"].is_null()), "{drafts:#?}");
    }

    #[tokio::test]
    async fn syllabus_refuses_chapters_it_was_not_given() {
        let mut a = AiKit::new("syllabus").await;
        let s = setup(&a).await;
        for (answer, want) in [
            (json!({ "overview": "A plan.", "reviewAfter": ["n9"], "chapterFocus": [] }), "output.reviewAfter[0]"),
            (
                json!({ "overview": "A plan.", "reviewAfter": [],
                        "chapterFocus": [{ "chapter": "n1", "text": "One." }, { "chapter": "n1", "text": "Two." }] }),
                "output.chapterFocus[1].chapter",
            ),
        ] {
            a.mock_with(|m| m.on("syllabus@1", [MockReply::Json(answer)]));
            let e = a.run(&a.k.guardian, "syllabus", input(&s)).await.unwrap_err();
            assert!(e.to_string().contains(want), "{e:?}");
        }
        assert_eq!(a.count("ai_draft").await, 0, "all or nothing");
    }

    /// A co-teacher (adult feature) can ask without naming a term (they can't list terms): code
    /// picks the current or next term, the drafts go to the guardian's inbox, and the co-teacher
    /// learns only that they are waiting (planning C8, C17).
    #[tokio::test]
    async fn a_coteacher_syllabus_goes_to_the_guardian() {
        let a = AiKit::new("syllabus").await;
        let s = setup(&a).await;
        let out = a.run(&a.k.coteacher, "syllabus", json!({ "textbookId": s.textbook })).await.unwrap();
        assert_eq!((out["status"].as_str(), out["count"].as_i64()), (Some("pending"), Some(1)));
        assert!(out.get("summary").is_none() && out.get("draftIds").is_none(), "{out}");
        let drafts = a.pending("syllabus").await;
        assert_eq!(drafts.len(), 1);
        assert_eq!(drafts[0]["payload"]["data"]["termId"], json!(s.term));
        assert_eq!(drafts[0]["payload"]["data"]["pace"], 3, "the textbook's own pace");
    }

    /// Another household's textbook or term is NotFound before anything is sent.
    #[tokio::test]
    async fn syllabus_refuses_another_households_ids() {
        let mut a = AiKit::new("syllabus").await;
        let s = setup(&a).await;
        let b = a.other_household("syllabus").await;
        let e = a.run(&b, "syllabus", json!({ "textbookId": s.textbook, "termId": s.term })).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        // B's own textbook with A's term.
        let kids = students::list(&a.k.app.pool, &b.household_id, false).await.unwrap();
        let mine = books::textbooks::add(
            &a.k.app.pool,
            &b,
            books::textbooks::TextbookInput {
                book: Some(books::BookInput {
                    title: "Household B Book".into(),
                    kind: "textbook".into(),
                    ..Default::default()
                }),
                student_id: kids[0].id.clone(),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .row
        .id;
        let e = a.run(&b, "syllabus", json!({ "textbookId": mine, "termId": s.term })).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);
    }
}
