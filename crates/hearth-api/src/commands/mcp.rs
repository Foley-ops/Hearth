//! The commands connected AI apps call over MCP (AI_INTEGRATION §3.4). Each is a guardian-only
//! wrapper with an MCP annotation and an allow-listed output, so existing UI commands are never
//! exposed as they are. Only connected apps reach these (see the gate in `Registry::call`).
//! Read tools (S305), resources (S306) and draft tools (S307, which only write pending drafts).
//! The guardian manages connections with plain UI commands (`mcp.connection.*`, S308), which no
//! connected app can reach.
//! Resources are the same kind of command as tools (ADR-105): the MCP layer maps a resource URI to
//! its command and payload.
//!
//! Every read handler returns a JSON object built from an allow-list (ADR-104): never birthdates
//! (ages only), free-text or sensitive notes, external calendar events, answer keys, book text or
//! grade feedback. Input was already checked against the tool's schema by the MCP layer; the
//! handlers parse it again, strictly, because a command must never trust its caller.

use std::collections::BTreeMap;

use chrono::{Duration, NaiveDate, NaiveTime, Utc};
use hearth_core::ai::DataClass::{self, D0, D1, D2};
use hearth_core::drafts::{self, NewDraft, Source};
use hearth_core::grading::math::Average;
use hearth_core::mcp::connections::{self, NewConnection};
use hearth_core::mcp::{Caller, Scope};
use hearth_core::scheduler::blocks::{self, Block, NewBlock};
use hearth_core::scheduler::conflicts::all_occurrences;
use hearth_core::scheduler::ops::Scope as MoveScope;
use hearth_core::templates::generate::{PreviewRequest, Range as GenRange};
use hearth_core::time::{format_iso, local_to_utc, parse_date, parse_iso, today};
use hearth_core::{CoreError, CoreResult, assignments, books, courses, household, students};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::registry::{Ctx, Mcp, McpKind, MinRole, Registry, ok, parse};

fn date(field: &str, s: &str) -> CoreResult<NaiveDate> {
    parse_date(s).map_err(|_| CoreError::invalid(field, "Use a date like 2026-11-09"))
}

async fn household_today(ctx: &Ctx) -> CoreResult<NaiveDate> {
    Ok(today(household::get(ctx.pool(), &ctx.actor()?.household_id).await?.tz()))
}

// ---- hearth_list_students ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CourseRef {
    id: String,
    title: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StudentOut {
    id: String,
    name: String,
    /// Whole years today, in the household's time zone. Never the birthdate.
    age: i32,
    grade_label: Option<String>,
    courses: Vec<CourseRef>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

async fn list_students(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let _: NoArgs = parse(v)?;
    let hid = ctx.actor()?.household_id.clone();
    let tz = household::get(ctx.pool(), &hid).await?.tz();
    let mut out = Vec::new();
    for s in students::list(ctx.pool(), &hid, false).await? {
        let courses = courses::list(ctx.pool(), &hid, Some(&s.id))
            .await?
            .into_iter()
            .map(|c| CourseRef { id: c.row.id, title: c.row.title })
            .collect();
        out.push(StudentOut {
            age: s.age_today(tz),
            id: s.id,
            name: s.display_name,
            grade_label: s.grade_label,
            courses,
        });
    }
    ok(serde_json::json!({ "students": out }))
}

// ---- hearth_get_schedule ----

/// The longest range one call may ask for, in days.
const MAX_SCHEDULE_DAYS: i64 = 62;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ScheduleReq {
    from: String,
    to: String,
    student_id: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OccurrenceOut {
    block_id: String,
    occurrence_start: String,
    start: String,
    end: String,
    duration_min: i64,
    title: String,
    category_id: Option<String>,
    student_ids: Vec<String>,
    together: bool,
    status: String,
    pinned: bool,
    recurring: bool,
    lesson_id: Option<String>,
    assignment_id: Option<String>,
}

async fn get_schedule(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: ScheduleReq = parse(v)?;
    let actor = ctx.actor()?.clone();
    let (from, to) = (date("from", &r.from)?, date("to", &r.to)?);
    if to < from {
        return Err(CoreError::invalid("to", "The last day is before the first day"));
    }
    if (to - from).num_days() + 1 > MAX_SCHEDULE_DAYS {
        return Err(CoreError::invalid("to", format!("Ask for at most {MAX_SCHEDULE_DAYS} days at a time")));
    }
    if let Some(sid) = &r.student_id {
        students::get_in(ctx.pool(), &actor, sid).await?;
    }
    let hh = household::get(ctx.pool(), &actor.household_id).await?;
    let tz = hh.tz();
    let a = local_to_utc(from.and_time(NaiveTime::MIN), tz);
    let b = local_to_utc((to + Duration::days(1)).and_time(NaiveTime::MIN), tz);
    let occ = hearth_core::scheduler::conflicts::all_occurrences(ctx.pool(), &actor.household_id, a, b).await?;
    let occurrences: Vec<OccurrenceOut> = occ
        .into_iter()
        // External calendar events are the family's own life, not school: never shared.
        .filter(|o| o.source != "external")
        .filter(|o| r.student_id.as_ref().is_none_or(|sid| o.together || o.student_ids.contains(sid)))
        .map(|o| OccurrenceOut {
            block_id: o.block_id,
            occurrence_start: o.occurrence_start,
            start: o.start,
            end: o.end,
            duration_min: o.duration_min,
            title: o.title,
            category_id: o.category_id,
            student_ids: o.student_ids,
            together: o.together,
            status: o.status,
            pinned: o.pinned,
            recurring: o.recurring,
            lesson_id: o.lesson_id,
            assignment_id: o.assignment_id,
        })
        .collect();
    ok(serde_json::json!({ "timezone": hh.timezone, "occurrences": occurrences }))
}

// ---- hearth_get_textbook_structure ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TextbookReq {
    textbook_id: String,
}

async fn get_textbook_structure(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: TextbookReq = parse(v)?;
    books::pack::outline(ctx.pool(), ctx.actor()?, &r.textbook_id).await
}

// ---- hearth_list_assignments ----

/// The most assignments one call returns; `truncated` says when there were more.
const MAX_ASSIGNMENTS: usize = 200;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AssignmentsReq {
    student_id: Option<String>,
    course_id: Option<String>,
    due_from: Option<String>,
    due_to: Option<String>,
    status: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AssignmentOut {
    id: String,
    title: String,
    student_id: String,
    course_id: String,
    course_title: String,
    due_date: Option<String>,
    status: String,
    category: Option<String>,
    points_possible: Option<f64>,
    item_count: usize,
    structure_node_id: Option<String>,
}

async fn list_assignments(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: AssignmentsReq = parse(v)?;
    let actor = ctx.actor()?.clone();
    for (field, d) in [("dueFrom", &r.due_from), ("dueTo", &r.due_to)] {
        if let Some(d) = d {
            date(field, d)?;
        }
    }
    if let Some(s) = &r.status
        && !assignments::STATUSES.contains(&s.as_str())
    {
        return Err(CoreError::invalid("status", format!("Use one of {}", assignments::STATUSES.join(", "))));
    }
    let filter = assignments::ListFilter {
        student_id: r.student_id,
        course_id: r.course_id,
        due_from: r.due_from,
        due_to: r.due_to,
    };
    let mut list: Vec<AssignmentOut> = assignments::list(ctx.pool(), &actor.household_id, &filter)
        .await?
        .into_iter()
        .filter(|a| r.status.as_ref().is_none_or(|s| &a.row.status == s))
        .map(|a| AssignmentOut {
            item_count: a.items.len(),
            id: a.row.id,
            title: a.row.title,
            student_id: a.row.student_id,
            course_id: a.row.course_id,
            course_title: a.course_title,
            due_date: a.row.due_date,
            status: a.row.status,
            category: a.row.category,
            points_possible: a.row.points_possible,
            structure_node_id: a.row.structure_node_id,
        })
        .collect();
    let truncated = list.len() > MAX_ASSIGNMENTS;
    list.truncate(MAX_ASSIGNMENTS);
    ok(serde_json::json!({ "assignments": list, "truncated": truncated }))
}

// ---- hearth_get_gradebook ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct GradebookReq {
    student_id: String,
    course_id: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GradeItemOut {
    assignment_id: String,
    title: String,
    category: Option<String>,
    due_date: Option<String>,
    chip: String,
    score: Option<f64>,
    max_score: Option<f64>,
    mastery_level: Option<i64>,
    complete: Option<bool>,
    graded_at: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CourseGradesOut {
    course_id: String,
    title: String,
    grading_scheme: String,
    weights: BTreeMap<String, f64>,
    average: Average,
    items: Vec<GradeItemOut>,
}

async fn get_gradebook(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: GradebookReq = parse(v)?;
    let actor = ctx.actor()?.clone();
    students::get_in(ctx.pool(), &actor, &r.student_id).await?;
    let course_ids: Vec<String> = match r.course_id {
        Some(c) => vec![c],
        None => courses::list(ctx.pool(), &actor.household_id, Some(&r.student_id))
            .await?
            .into_iter()
            .map(|c| c.row.id)
            .collect(),
    };
    let mut out = Vec::new();
    for cid in course_ids {
        let gb = hearth_core::grading::store::gradebook(ctx.pool(), &actor.household_id, &cid, &r.student_id).await?;
        // Feedback is the guardian's words to the student, and who graded is not the app's business.
        let items = gb
            .rows
            .into_iter()
            .map(|row| {
                let g = row.grade;
                GradeItemOut {
                    assignment_id: row.assignment.row.id,
                    title: row.assignment.row.title,
                    category: row.assignment.row.category,
                    due_date: row.assignment.row.due_date,
                    chip: row.chip,
                    score: g.as_ref().and_then(|g| g.score),
                    max_score: g.as_ref().and_then(|g| g.max_score),
                    mastery_level: g.as_ref().and_then(|g| g.mastery_level),
                    complete: g.as_ref().and_then(|g| g.complete),
                    graded_at: g.and_then(|g| g.graded_at),
                }
            })
            .collect();
        out.push(CourseGradesOut {
            course_id: gb.course.row.id,
            title: gb.course.row.title,
            grading_scheme: gb.course.row.grading_scheme,
            weights: gb.course.weights,
            average: gb.average,
            items,
        });
    }
    ok(serde_json::json!({ "courses": out }))
}

// ---- hearth_get_reading_log ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReadingReq {
    student_id: String,
    from: Option<String>,
    to: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionOut {
    on_date: String,
    minutes: Option<i64>,
    pages: Option<i64>,
    chapters: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReadingOut {
    id: String,
    book_id: String,
    title: String,
    authors: Option<String>,
    status: String,
    started_on: String,
    finished_on: Option<String>,
    rating: Option<i64>,
    read_together: bool,
    minutes: i64,
    pages_read: i64,
    chapters_read: i64,
    days_to_finish: Option<i64>,
    sessions: Vec<SessionOut>,
}

/// The days a reading log covers: those asked for. Without `from`, the current term's first day, or
/// 120 days before `to` when no term is running (as on the Reading page); without `to`, today.
async fn reading_range(
    ctx: &Ctx,
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
) -> CoreResult<(NaiveDate, NaiveDate)> {
    let now = household_today(ctx).await?;
    let t = to.unwrap_or(now);
    let f = match from {
        Some(f) => f,
        None => {
            let terms = hearth_core::terms::list(ctx.pool(), &ctx.actor()?.household_id).await?;
            terms
                .iter()
                .find_map(|x| {
                    let (s, e) = (parse_date(&x.term.start_date).ok()?, parse_date(&x.term.end_date).ok()?);
                    (s <= now && e >= now && s <= t).then_some(s)
                })
                .unwrap_or(t - Duration::days(120))
        }
    };
    if t < f {
        return Err(CoreError::invalid("to", "The last day is before the first day"));
    }
    Ok((f, t))
}

async fn get_reading_log(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: ReadingReq = parse(v)?;
    let actor = ctx.actor()?.clone();
    let from = r.from.as_deref().map(|d| date("from", d)).transpose()?;
    let to = r.to.as_deref().map(|d| date("to", d)).transpose()?;
    let log = books::reading::list(ctx.pool(), &actor, &r.student_id).await?;
    let (f, t) = reading_range(&ctx, from, to).await?;
    let stats = books::reading::stats(ctx.pool(), &actor, &r.student_id, f, t).await?;
    let (fs, ts) = (hearth_core::time::format_date(f), hearth_core::time::format_date(t));
    // A book is in the range when it was being read on any day of it. Notes and comprehension
    // checks stay in Hearth.
    let entries: Vec<ReadingOut> = log
        .into_iter()
        .filter(|e| e.entry.started_on <= ts && e.entry.finished_on.as_ref().is_none_or(|d| *d >= fs))
        .map(|e| ReadingOut {
            sessions: e
                .sessions
                .into_iter()
                .filter(|s| s.on_date >= fs && s.on_date <= ts)
                .map(|s| SessionOut { on_date: s.on_date, minutes: s.minutes, pages: s.pages, chapters: s.chapters })
                .collect(),
            id: e.entry.id,
            book_id: e.entry.book_id,
            title: e.book.title,
            authors: e.book.authors,
            status: e.entry.status,
            started_on: e.entry.started_on,
            finished_on: e.entry.finished_on,
            rating: e.entry.rating,
            read_together: e.entry.read_together,
            minutes: e.minutes,
            pages_read: e.pages_read,
            chapters_read: e.chapters_read,
            days_to_finish: e.days_to_finish,
        })
        .collect();
    ok(serde_json::json!({ "from": fs, "to": ts, "entries": entries, "stats": stats }))
}

// ---- hearth_get_progress ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProgressReq {
    student_id: String,
    range: Option<String>,
}

async fn get_progress(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: ProgressReq = parse(v)?;
    let range = hearth_core::analytics::Range::parse(r.range.as_deref().unwrap_or("term"))
        .ok_or_else(|| CoreError::invalid("range", "weeks4, term or year"))?;
    // Refreshes the student's flags first, as opening the Progress page does (ADR-104).
    let summary =
        hearth_core::analytics::summary::summary(ctx.pool(), ctx.actor()?, &r.student_id, range, Utc::now()).await?;
    ok(serde_json::json!({ "summary": summary }))
}

// ---- hearth_get_compliance ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TaskOut {
    id: String,
    student_id: Option<String>,
    due_on: Option<String>,
    status: String,
    completed_at: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RequirementOut {
    key: String,
    title: String,
    body: String,
    level: String,
    kind: String,
    sources: Vec<String>,
    last_verified: Option<String>,
    state: String,
    tasks: Vec<TaskOut>,
    subjects: Vec<String>,
    window_feed: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WindowSourceOut {
    url: String,
    name: String,
    kind: String,
    checked_at: String,
}

/// A program window, with dates only as the signed program feed gives them.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WindowOut {
    id: String,
    program: String,
    cycle: String,
    status: String,
    headline: String,
    sub: String,
    countdown: Option<String>,
    official: bool,
    opens_at: Option<String>,
    closes_at: Option<String>,
    timezone: String,
    sources: Vec<WindowSourceOut>,
    feed_version: String,
    last_checked_at: String,
}

async fn get_compliance(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let _: NoArgs = parse(v)?;
    compliance_out(&ctx).await
}

/// The household's compliance status for an app: requirements, tasks and program windows.
async fn compliance_out(ctx: &Ctx) -> CoreResult<Value> {
    let hid = ctx.actor()?.household_id.clone();
    // Creates any task that is now due to exist, as opening the Compliance page does (ADR-104).
    let s = hearth_core::compliance::evaluate::evaluate(ctx.pool(), &hid).await?;
    let requirements: Vec<RequirementOut> = s
        .requirements
        .into_iter()
        .map(|e| RequirementOut {
            key: e.key,
            title: e.title,
            body: e.body,
            level: e.level,
            kind: e.kind,
            sources: e.sources,
            last_verified: e.last_verified,
            state: e.state,
            // Evidence can name the guardian's files; it stays in Hearth.
            tasks: e
                .tasks
                .into_iter()
                .map(|t| TaskOut {
                    id: t.id,
                    student_id: t.student_id,
                    due_on: t.due_on,
                    status: t.status,
                    completed_at: t.completed_at,
                })
                .collect(),
            subjects: e.subjects,
            window_feed: e.window_feed,
        })
        .collect();
    let windows: Vec<WindowOut> = hearth_core::programs::window::list(ctx.pool(), &s.jurisdiction.id, Utc::now())
        .await?
        .into_iter()
        .map(|w| WindowOut {
            id: w.id,
            program: w.program,
            cycle: w.cycle,
            status: w.status,
            headline: w.headline,
            sub: w.sub,
            countdown: w.countdown,
            official: w.official,
            opens_at: w.opens_at,
            closes_at: w.closes_at,
            timezone: w.timezone,
            sources: w
                .sources
                .into_iter()
                .map(|s| WindowSourceOut { url: s.url, name: s.name, kind: s.kind, checked_at: s.checked_at })
                .collect(),
            feed_version: w.feed_version,
            last_checked_at: w.last_checked_at,
        })
        .collect();
    let j = s.jurisdiction;
    ok(serde_json::json!({
        "jurisdiction": {
            "id": j.id, "name": j.name, "verified": j.verified, "lastVerified": j.last_verified,
            "summary": j.summary, "sources": j.sources,
        },
        "compliant": s.compliant,
        "requirements": requirements,
        "windows": windows,
    }))
}

// ---- hearth_search_library ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LibraryReq {
    query: Option<String>,
    kind: Option<String>,
    subject: Option<String>,
    grade: Option<String>,
    max_results: Option<usize>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ResourceOut {
    id: String,
    name: String,
    url: String,
    description: String,
    cost: String,
    grades: Option<String>,
    subjects: Vec<String>,
    approaches: Vec<String>,
    license: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StudyOut {
    id: String,
    title: String,
    authors: String,
    venue: Option<String>,
    year: Option<i64>,
    evidence_label: String,
    design: Option<String>,
    categories: Vec<String>,
    summary: String,
    url: Option<String>,
    doi: Option<String>,
}

fn json_list(s: &str) -> Vec<String> {
    serde_json::from_str(s).unwrap_or_default()
}

/// Case-insensitive: `needle` (already lower-case) in any of `hay`.
fn any_contains<'a>(needle: &str, hay: impl IntoIterator<Item = &'a str>) -> bool {
    hay.into_iter().any(|h| h.to_lowercase().contains(needle))
}

/// A grade level as a number: "K" or "kindergarten" is 0, "5", "5th" or "grade 5" is 5 (up to 12).
fn grade_number(s: &str) -> Option<u8> {
    let s = s.trim().to_lowercase();
    let s = s.strip_prefix("grades").or_else(|| s.strip_prefix("grade")).unwrap_or(&s).trim();
    if s == "k" || s == "kindergarten" {
        return Some(0);
    }
    let digits = s.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    digits.parse::<u8>().ok().filter(|g| *g <= 12)
}

/// Whether a resource's grade label ("K–12", "3-8", "5", "All ages", "Elementary") covers grade `g`.
fn grade_covers(label: &str, g: u8) -> bool {
    let l = label.trim().to_lowercase();
    match l.as_str() {
        "all ages" | "multi-grade" => return true,
        "elementary" => return g <= 5,
        "middle school" => return (6..=8).contains(&g),
        "high school" => return (9..=12).contains(&g),
        _ => {}
    }
    if let Some((a, b)) = l.split_once(['–', '-'])
        && let (Some(a), Some(b)) = (grade_number(a), grade_number(b))
    {
        return a <= g && g <= b;
    }
    grade_number(&l) == Some(g)
}

/// A resource matches a grade filter when one of its grade labels covers that grade; a filter that
/// is not a grade level ("preschool") is matched as text.
fn grade_matches<'a>(filter: &str, labels: impl IntoIterator<Item = &'a str>) -> bool {
    match grade_number(filter) {
        Some(g) => labels.into_iter().any(|l| grade_covers(l, g)),
        None => any_contains(filter, labels),
    }
}

async fn search_library(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: LibraryReq = parse(v)?;
    let kind = r.kind.as_deref().unwrap_or("all");
    if !["resources", "studies", "all"].contains(&kind) {
        return Err(CoreError::invalid("kind", "resources, studies or all"));
    }
    let max = r.max_results.unwrap_or(20).clamp(1, 50);
    let lower = |s: &Option<String>| s.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_lowercase);
    let (query, subject, grade) = (lower(&r.query), lower(&r.subject), lower(&r.grade));
    // Shared catalogs only: nothing here is household data.
    let mut resources = Vec::new();
    if kind != "studies" {
        for x in hearth_core::library::resources(ctx.pool()).await? {
            let (subjects, approaches, formats) =
                (json_list(&x.subjects_json), json_list(&x.approaches_json), json_list(&x.formats_json));
            let text = [x.name.as_str(), x.description.as_str()]
                .into_iter()
                .chain(subjects.iter().map(String::as_str))
                .chain(approaches.iter().map(String::as_str));
            if query.as_deref().is_some_and(|q| !any_contains(q, text))
                || subject.as_deref().is_some_and(|s| !any_contains(s, subjects.iter().map(String::as_str)))
                || grade.as_deref().is_some_and(|g| {
                    !grade_matches(g, x.grades.as_deref().into_iter().chain(formats.iter().map(String::as_str)))
                })
            {
                continue;
            }
            resources.push(ResourceOut {
                id: x.id,
                name: x.name,
                url: x.url,
                description: x.description,
                cost: x.cost,
                grades: x.grades,
                subjects,
                approaches,
                license: x.license,
            });
        }
        resources.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        resources.truncate(max);
    }
    let mut studies = Vec::new();
    // Research entries have no grade level, so a grade filter leaves them out.
    if kind != "resources" && grade.is_none() {
        let (_, list) = hearth_core::library::research::studies(ctx.pool()).await?;
        for s in list {
            let categories = json_list(&s.categories_json);
            let text = [s.title.as_str(), s.summary.as_str()].into_iter().chain(categories.iter().map(String::as_str));
            if query.as_deref().is_some_and(|q| !any_contains(q, text))
                || subject.as_deref().is_some_and(|x| !any_contains(x, categories.iter().map(String::as_str)))
            {
                continue;
            }
            studies.push(StudyOut {
                id: s.id,
                title: s.title,
                authors: s.authors,
                venue: s.venue,
                year: s.year,
                evidence_label: s.evidence_label,
                design: s.design,
                categories,
                summary: s.summary,
                url: s.url,
                doi: s.doi,
            });
        }
        studies.sort_by(|a, b| b.year.cmp(&a.year).then_with(|| (&a.title, &a.id).cmp(&(&b.title, &b.id))));
        studies.truncate(max);
    }
    ok(serde_json::json!({ "resources": resources, "studies": studies }))
}

// ---- Resources (S306, ADR-105) ----

/// The statuses of an assignment the student still has to do.
const OPEN_ASSIGNMENT: [&str; 3] = ["todo", "in_progress", "returned"];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdReq {
    id: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TextbookRefOut {
    id: String,
    title: String,
    status: String,
    course_id: Option<String>,
    course_title: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReadingRefOut {
    id: String,
    title: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AssignmentCountsOut {
    /// Open assignments due today or in the next six days.
    due7d: usize,
    /// Open assignments whose due date has passed.
    overdue: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StudentSummaryOut {
    id: String,
    name: String,
    /// Whole years today, in the household's time zone. Never the birthdate.
    age: i32,
    grade_label: Option<String>,
    courses: Vec<CourseRef>,
    textbooks: Vec<TextbookRefOut>,
    /// Books the student is reading now.
    reading: Vec<ReadingRefOut>,
    assignments: AssignmentCountsOut,
}

/// `hearth://students/{id}/summary`: planning data only (D1). No grades, flags or notes.
async fn student_summary(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: IdReq = parse(v)?;
    let actor = ctx.actor()?.clone();
    let s = students::get_in(ctx.pool(), &actor, &r.id).await?;
    let hh = household::get(ctx.pool(), &actor.household_id).await?;
    let now = today(hh.tz());
    let courses = courses::list(ctx.pool(), &actor.household_id, Some(&s.id))
        .await?
        .into_iter()
        .map(|c| CourseRef { id: c.row.id, title: c.row.title })
        .collect();
    let textbooks = books::textbooks::list(ctx.pool(), &actor, Some(&s.id))
        .await?
        .into_iter()
        .map(|t| TextbookRefOut {
            id: t.row.id,
            title: t.book.title,
            status: t.row.status,
            course_id: t.row.course_id,
            course_title: t.course_title,
        })
        .collect();
    let reading = books::reading::list(ctx.pool(), &actor, &s.id)
        .await?
        .into_iter()
        .filter(|e| e.entry.status == "reading")
        .map(|e| ReadingRefOut { id: e.entry.id, title: e.book.title })
        .collect();
    let filter = assignments::ListFilter { student_id: Some(s.id.clone()), ..Default::default() };
    let (mut due7d, mut overdue) = (0, 0);
    for a in assignments::list(ctx.pool(), &actor.household_id, &filter).await? {
        let Some(due) = a.row.due_date.as_deref().and_then(|d| parse_date(d).ok()) else { continue };
        if !OPEN_ASSIGNMENT.contains(&a.row.status.as_str()) {
            continue;
        }
        if due < now {
            overdue += 1;
        } else if due <= now + Duration::days(6) {
            due7d += 1;
        }
    }
    ok(StudentSummaryOut {
        age: s.age_today(hh.tz()),
        id: s.id,
        name: s.display_name,
        grade_label: s.grade_label,
        courses,
        textbooks,
        reading,
        assignments: AssignmentCountsOut { due7d, overdue },
    })
}

/// `hearth://textbooks/{id}/structure`: the same allow-listed outline as the tool.
async fn textbook_structure(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: IdReq = parse(v)?;
    books::pack::outline(ctx.pool(), ctx.actor()?, &r.id).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JurisdictionReq {
    jurisdiction: String,
}

/// `hearth://compliance/{jurisdiction}`: only the household's own jurisdiction, and only a verified
/// pack (unverified packs are hidden drafts and are never served). Anything else is not found.
async fn compliance_resource(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: JurisdictionReq = parse(v)?;
    let hh = household::get(ctx.pool(), &ctx.actor()?.household_id).await?;
    let verified = hearth_core::compliance::selectable_jurisdictions(ctx.pool()).await?;
    if r.jurisdiction != hh.jurisdiction_id || !verified.iter().any(|j| j.id == r.jurisdiction) {
        return Err(CoreError::NotFound("compliance".into()));
    }
    compliance_out(&ctx).await
}

// ---- Draft tools (S307, ADR-106) ----
//
// A draft tool only ever writes pending rows to the guardian's drafts inbox (`ai_draft`), from this
// app (`mcp_app_id`). It never runs another command: `draft.accept` applies a draft later, through
// the normal command for its target, with the guardian's own checks. Each tool checks its input
// against live data first, with the same rules the applying command uses, so a draft the inbox
// shows can be applied as shown. The `data` a draft applies is built here from validated input,
// never copied from the app, and names the same record as the draft's `target_id` (Critique A2).

/// Where the guardian finds an app's drafts.
const INBOX: &str = "Settings → AI → Drafts inbox";

/// One draft a tool writes: its target, the op and data `draft.accept` applies, and `meta`, which
/// only the inbox reads (a preview, the state before a change, a group id).
struct Proposal {
    target_type: &'static str,
    target_id: Option<String>,
    op: &'static str,
    data: Value,
    meta: Value,
}

/// The connected app making this call. Draft tools are for connected apps only (the registry gate
/// already says so; this is the handler not trusting its caller).
fn connected(ctx: &Ctx) -> CoreResult<&Caller> {
    ctx.mcp.as_ref().ok_or_else(|| CoreError::forbidden("Only connected AI apps use this"))
}

/// Drop the `null` fields of an object, so a draft's data holds only what was proposed.
fn compact(v: Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(m.into_iter().filter(|(_, v)| !v.is_null()).collect()),
        other => other,
    }
}

/// Text that must not be blank, trimmed.
fn required_text(field: &str, s: &str) -> CoreResult<String> {
    let t = s.trim();
    if t.is_empty() {
        return Err(CoreError::invalid(field, "This can't be blank"));
    }
    Ok(t.to_string())
}

/// Name an invalid field by its place in a list (`changes[2].categoryId`).
fn at(list: &str, i: usize, e: CoreError) -> CoreError {
    match e {
        CoreError::Invalid { field, message } => CoreError::invalid(format!("{list}[{i}].{field}"), message),
        other => other,
    }
}

/// Store the proposals as pending drafts from the calling app; nothing else is written. Every
/// draft is checked before any is stored, so a call stores all of its drafts or none.
async fn propose(ctx: &Ctx, tool: &str, list: Vec<Proposal>) -> CoreResult<Value> {
    let app = connected(ctx)?.connection_id.clone();
    let hid = ctx.actor()?.household_id.clone();
    let payloads: Vec<Value> =
        list.iter().map(|p| serde_json::json!({ "op": p.op, "data": p.data, "meta": p.meta })).collect();
    // The only check `drafts::create` makes.
    if payloads.iter().any(|p| p.to_string().len() > drafts::MAX_PAYLOAD) {
        return Err(CoreError::invalid("draft", "The draft is too large"));
    }
    let mut ids = Vec::with_capacity(list.len());
    for (p, payload) in list.into_iter().zip(payloads) {
        let d = NewDraft {
            source: Source::Ai,
            feature_key: format!("mcp:{tool}"),
            plugin_id: None,
            target_type: p.target_type.into(),
            target_id: p.target_id,
            payload,
            provenance: None,
            mcp_app_id: Some(app.clone()),
        };
        ids.push(drafts::create(ctx.pool(), &hid, d).await?);
    }
    ok(serde_json::json!({ "draftIds": ids, "status": "pending", "where": INBOX }))
}

// ---- hearth_draft_assignments ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DraftAssignmentsReq {
    textbook_id: String,
    node_ids: Vec<String>,
    template_key: String,
    days: Vec<String>,
    steps_enabled: Option<Vec<String>>,
    range: Option<GenRange>,
    answer_mode: Option<String>,
    grading_mode: Option<String>,
    start_date: Option<String>,
    category: Option<String>,
    note: Option<String>,
}

/// One `assignments` / `generate` draft: exactly the `assignment.generateCommit` request, checked
/// as that command checks it (the textbook, its course, the template preview, days and start date).
async fn draft_assignments(ctx: Ctx, v: Value) -> CoreResult<Value> {
    connected(&ctx)?;
    let r: DraftAssignmentsReq = parse(v)?;
    let actor = ctx.actor()?.clone();
    let tb = books::textbooks::get(ctx.pool(), &actor, &r.textbook_id).await?;
    if tb.row.course_id.is_none() {
        return Err(CoreError::invalid("textbookId", "Link this textbook to a course first"));
    }
    for d in &r.days {
        hearth_core::time::parse_weekday_code(d)?;
    }
    if let Some(d) = &r.start_date {
        date("startDate", d)?;
    }
    if let Some(c) = &r.category {
        required_text("category", c)?;
    }
    let req = PreviewRequest {
        textbook_id: tb.row.id.clone(),
        node_ids: r.node_ids.clone(),
        template_key: r.template_key.clone(),
        steps_enabled: r.steps_enabled.clone(),
        range: r.range,
        answer_mode: r.answer_mode.clone(),
        grading_mode: r.grading_mode.clone(),
    };
    let preview = hearth_core::templates::generate::preview(ctx.pool(), &actor, &req).await?;
    let data = compact(serde_json::json!({
        "textbookId": req.textbook_id,
        "nodeIds": req.node_ids,
        "templateKey": req.template_key,
        "stepsEnabled": req.steps_enabled,
        "range": req.range,
        "answerMode": req.answer_mode,
        "gradingMode": req.grading_mode,
        "days": r.days,
        "startDate": r.start_date,
        "category": r.category.as_deref().map(str::trim),
    }));
    let items: Vec<Value> = preview
        .iter()
        .map(|d| {
            serde_json::json!({ "structureNodeId": d.structure_node_id, "title": d.title, "itemCount": d.items.len() })
        })
        .collect();
    let meta = compact(serde_json::json!({ "preview": items, "note": r.note, "book": tb.book.title }));
    let p = Proposal { target_type: "assignments", target_id: None, op: "generate", data, meta };
    propose(&ctx, "hearth_draft_assignments", vec![p]).await
}

// ---- hearth_draft_schedule_change ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ScheduleChangeReq {
    changes: Vec<Change>,
    summary: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Change {
    Add(AddBlock),
    Move(MoveBlock),
    Update(UpdateBlock),
}

/// A new block. No repeat rule, source or rhythm key: an app can't add a program date or a series
/// (Critique A3).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AddBlock {
    title: String,
    category_id: String,
    start_at: String,
    duration_min: i64,
    #[serde(default)]
    student_ids: Vec<String>,
    #[serde(default)]
    together: bool,
    lesson_id: Option<String>,
    assignment_id: Option<String>,
    #[serde(default)]
    pinned: bool,
    notes: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MoveBlock {
    block_id: String,
    occurrence_start: String,
    new_start: String,
    new_duration_min: Option<i64>,
    scope: Option<MoveScope>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UpdateBlock {
    block_id: String,
    patch: BlockPatchIn,
}

/// The fields an app may change on a block: never its id, repeat rule or source.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BlockPatchIn {
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    category_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    start_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    duration_min: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    student_ids: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    together: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lesson_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    assignment_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pinned: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    notes: Option<String>,
}

/// A block an app may change: the household's own, not a program window's tentative date (those
/// come only from the signed program feed), an imported calendar event or a pack's overlay date.
async fn changeable_block(ctx: &Ctx, hid: &str, id: &str) -> CoreResult<Block> {
    let b = blocks::get(ctx.pool(), hid, id).await?;
    match b.row.source.as_str() {
        "program" => {
            Err(CoreError::invalid("blockId", "Program dates come from the program's feed and can't be changed"))
        }
        "external" => Err(CoreError::invalid("blockId", "Events from other calendars are read-only")),
        _ if b.row.source_pack_id.is_some() => {
            Err(CoreError::invalid("blockId", "This date comes from a pack and can't be changed"))
        }
        _ => Ok(b),
    }
}

/// The lesson and assignment a block is for must be the household's own.
async fn check_links(ctx: &Ctx, hid: &str, lesson: Option<&str>, assignment: Option<&str>) -> CoreResult<()> {
    if let Some(id) = lesson {
        hearth_core::lessons::get(ctx.pool(), hid, id)
            .await
            .map_err(|_| CoreError::invalid("lessonId", "Unknown lesson"))?;
    }
    if let Some(id) = assignment {
        assignments::get(ctx.pool(), hid, id)
            .await
            .map_err(|_| CoreError::invalid("assignmentId", "Unknown assignment"))?;
    }
    Ok(())
}

/// A UTC instant as the schema allows it: seconds are optional (`2026-11-10T15:00Z`).
fn instant(field: &str, s: &str) -> CoreResult<hearth_core::time::UtcTime> {
    let full = match s.strip_suffix('Z') {
        Some(hm) if hm.len() == 16 => format!("{hm}:00Z"),
        _ => s.to_string(),
    };
    parse_iso(&full).map_err(|_| CoreError::invalid(field, "Use a UTC time like 2026-11-10T15:00:00Z"))
}

/// What a block looked like before the change, for the inbox's before → after line.
fn before(title: &str, start: &str, duration_min: i64, student_ids: &[String], together: bool) -> Value {
    let end = parse_iso(start).map(|s| format_iso(s + Duration::minutes(duration_min))).ok();
    serde_json::json!({ "title": title, "start": start, "end": end, "studentIds": student_ids, "together": together })
}

/// Check one change against live data, as the command that applies it will, and build its draft.
async fn schedule_proposal(ctx: &Ctx, hid: &str, change: Change) -> CoreResult<Proposal> {
    match change {
        Change::Add(a) => {
            let nb = NewBlock {
                title: required_text("title", &a.title)?,
                category_id: a.category_id,
                start_at: format_iso(instant("startAt", &a.start_at)?),
                duration_min: a.duration_min,
                rrule: None,
                student_ids: a.student_ids,
                together: a.together,
                lesson_id: a.lesson_id,
                assignment_id: a.assignment_id,
                pinned: a.pinned,
                notes: a.notes,
                source: None,
                rhythm_apply_key: None,
            };
            blocks::validate(ctx.pool(), hid, &nb).await?;
            check_links(ctx, hid, nb.lesson_id.as_deref(), nb.assignment_id.as_deref()).await?;
            let data = compact(serde_json::json!({
                "title": nb.title,
                "categoryId": nb.category_id,
                "startAt": nb.start_at,
                "durationMin": nb.duration_min,
                "studentIds": nb.student_ids,
                "together": nb.together,
                "lessonId": nb.lesson_id,
                "assignmentId": nb.assignment_id,
                "pinned": nb.pinned,
                "notes": nb.notes,
            }));
            Ok(Proposal { target_type: "schedule", target_id: None, op: "create", data, meta: serde_json::json!({}) })
        }
        Change::Update(u) => {
            let cur = changeable_block(ctx, hid, &u.block_id).await?;
            let p = u.patch;
            if let Some(t) = &p.title {
                required_text("title", t)?;
            }
            let start_at = p.start_at.as_deref().map(|s| instant("startAt", s).map(format_iso)).transpose()?;
            // The block as it will be once the patch is applied (as `blocks::apply_patch` merges it).
            let mut nb = NewBlock {
                title: p.title.clone().unwrap_or_else(|| cur.row.title.clone()),
                category_id: p.category_id.clone().unwrap_or_else(|| cur.row.category_id.clone()),
                start_at: start_at.clone().unwrap_or_else(|| cur.row.start_at.clone()),
                duration_min: p.duration_min.unwrap_or(cur.row.duration_min),
                rrule: cur.row.rrule.clone(),
                student_ids: p.student_ids.clone().unwrap_or_else(|| cur.student_ids.clone()),
                together: p.together.unwrap_or(cur.together),
                lesson_id: p.lesson_id.clone().or_else(|| cur.row.lesson_id.clone()),
                assignment_id: p.assignment_id.clone().or_else(|| cur.row.assignment_id.clone()),
                pinned: p.pinned.unwrap_or(cur.row.pinned),
                notes: p.notes.clone().or_else(|| cur.row.notes.clone()),
                source: Some(cur.row.source.clone()),
                rhythm_apply_key: None,
            };
            if nb.together {
                nb.student_ids.clear();
            }
            blocks::validate(ctx.pool(), hid, &nb).await?;
            check_links(ctx, hid, p.lesson_id.as_deref(), p.assignment_id.as_deref()).await?;
            // The block to change is the validated one, never an id the app put in the patch.
            let mut data = serde_json::to_value(BlockPatchIn { start_at, ..p }).map_err(CoreError::internal)?;
            data["id"] = Value::String(cur.row.id.clone());
            let r = &cur.row;
            let meta = serde_json::json!({
                "before": before(&r.title, &r.start_at, r.duration_min, &cur.student_ids, cur.together),
                "recurring": r.rrule.is_some(),
            });
            Ok(Proposal { target_type: "schedule", target_id: Some(cur.row.id), op: "update", data, meta })
        }
        Change::Move(m) => {
            let cur = changeable_block(ctx, hid, &m.block_id).await?;
            let occ = instant("occurrenceStart", &m.occurrence_start)?;
            let to = instant("newStart", &m.new_start)?;
            if m.new_duration_min.is_some_and(|d| d <= 0) {
                return Err(CoreError::invalid("newDurationMin", "Duration must be more than zero"));
            }
            let near = all_occurrences(ctx.pool(), hid, occ - Duration::days(1), occ + Duration::days(1)).await?;
            let o = near
                .into_iter()
                .find(|o| o.block_id == cur.row.id && parse_iso(&o.occurrence_start).is_ok_and(|s| s == occ))
                .ok_or_else(|| CoreError::invalid("occurrenceStart", "That block doesn't happen at that time"))?;
            let scope = m.scope.unwrap_or(MoveScope::This);
            let data = compact(serde_json::json!({
                "blockId": cur.row.id,
                "occurrenceStart": format_iso(occ),
                "newStart": format_iso(to),
                "newDuration": m.new_duration_min,
                "scope": scope,
            }));
            let meta = serde_json::json!({
                "before": before(&o.title, &o.start, o.duration_min, &o.student_ids, o.together),
                "recurring": o.recurring,
            });
            Ok(Proposal { target_type: "schedule", target_id: Some(cur.row.id), op: "move", data, meta })
        }
    }
}

/// One draft per change, grouped. The whole call is checked before any draft is stored: if one
/// change is refused, none is stored.
async fn draft_schedule_change(ctx: Ctx, v: Value) -> CoreResult<Value> {
    connected(&ctx)?;
    let r: ScheduleChangeReq = parse(v)?;
    if r.changes.is_empty() {
        return Err(CoreError::invalid("changes", "Propose at least one change"));
    }
    let hid = ctx.actor()?.household_id.clone();
    let group = hearth_core::ids::new_id();
    let summary = r.summary.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let count = r.changes.len();
    let mut list = Vec::with_capacity(count);
    for (i, change) in r.changes.into_iter().enumerate() {
        let mut p = schedule_proposal(&ctx, &hid, change).await.map_err(|e| at("changes", i, e))?;
        p.meta["groupId"] = Value::String(group.clone());
        p.meta["part"] = serde_json::json!(i + 1);
        p.meta["of"] = serde_json::json!(count);
        if let Some(s) = summary {
            p.meta["summary"] = Value::String(s.to_string());
        }
        list.push(p);
    }
    propose(&ctx, "hearth_draft_schedule_change", list).await
}

// ---- hearth_draft_message ----

const MESSAGE_KINDS: [&str; 3] = ["email", "letter", "note"];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MessageReq {
    kind: String,
    body: String,
    to_label: Option<String>,
    subject: Option<String>,
}

/// One `messages` draft. Accepting it sends nothing: the guardian sends it themselves.
async fn draft_message(ctx: Ctx, v: Value) -> CoreResult<Value> {
    connected(&ctx)?;
    let r: MessageReq = parse(v)?;
    if !MESSAGE_KINDS.contains(&r.kind.as_str()) {
        return Err(CoreError::invalid("kind", "email, letter or note"));
    }
    let data = compact(serde_json::json!({
        "kind": r.kind,
        "toLabel": r.to_label.as_deref().map(str::trim).filter(|s| !s.is_empty()),
        "subject": r.subject.as_deref().map(str::trim).filter(|s| !s.is_empty()),
        "body": required_text("body", &r.body)?,
    }));
    let p = Proposal { target_type: "messages", target_id: None, op: "create", data, meta: serde_json::json!({}) };
    propose(&ctx, "hearth_draft_message", vec![p]).await
}

// ---- hearth_draft_feedback ----

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CriterionIn {
    label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    score: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    comment: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FeedbackReq {
    submission_id: String,
    body: String,
    suggested_score: Option<f64>,
    #[serde(default)]
    criteria: Vec<CriterionIn>,
}

/// One `feedback` draft for turned-in work. Accepting it adds the guardian's comment to the
/// submission (`comment.add`); the suggested score is shown to the guardian and never set as a grade.
async fn draft_feedback(ctx: Ctx, v: Value) -> CoreResult<Value> {
    connected(&ctx)?;
    let r: FeedbackReq = parse(v)?;
    let actor = ctx.actor()?.clone();
    let s = hearth_core::submissions::get(ctx.pool(), &actor, &r.submission_id).await?;
    if s.submission.status == "draft" {
        return Err(CoreError::invalid("submissionId", "This work hasn't been turned in yet"));
    }
    let max = s.assignment.row.points_possible;
    if let (Some(score), Some(max)) = (r.suggested_score, max)
        && score > max
    {
        return Err(CoreError::invalid("suggestedScore", format!("The most this work can score is {max}")));
    }
    let data = serde_json::json!({
        "targetType": "submission",
        "targetId": s.submission.id,
        "body": required_text("body", &r.body)?,
    });
    let meta = compact(serde_json::json!({
        "assignmentId": s.assignment.row.id,
        "assignmentTitle": s.assignment.row.title,
        "suggestedScore": r.suggested_score,
        "maxScore": max,
        "criteria": r.criteria,
    }));
    let p = Proposal { target_type: "feedback", target_id: Some(s.submission.id), op: "create", data, meta };
    propose(&ctx, "hearth_draft_feedback", vec![p]).await
}

// ---- hearth_draft_report_comments ----

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CourseCommentIn {
    course_id: String,
    body: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReportCommentsReq {
    student_id: String,
    term_id: Option<String>,
    comments: Vec<CourseCommentIn>,
}

/// One `documents` draft: term comments for the guardian to use. Accepting it writes nothing.
async fn draft_report_comments(ctx: Ctx, v: Value) -> CoreResult<Value> {
    connected(&ctx)?;
    let r: ReportCommentsReq = parse(v)?;
    let actor = ctx.actor()?.clone();
    let student = students::get_in(ctx.pool(), &actor, &r.student_id).await?;
    if r.comments.is_empty() {
        return Err(CoreError::invalid("comments", "Write at least one comment"));
    }
    let enrolled: Vec<String> = courses::list(ctx.pool(), &actor.household_id, Some(&student.id))
        .await?
        .into_iter()
        .map(|c| c.row.id)
        .collect();
    let mut comments = Vec::with_capacity(r.comments.len());
    for (i, c) in r.comments.into_iter().enumerate() {
        if !enrolled.contains(&c.course_id) {
            return Err(CoreError::invalid(
                format!("comments[{i}].courseId"),
                format!("{} isn't in that course", student.display_name),
            ));
        }
        let body = required_text("body", &c.body).map_err(|e| at("comments", i, e))?;
        comments.push(CourseCommentIn { course_id: c.course_id, body });
    }
    if let Some(t) = &r.term_id {
        let terms = hearth_core::terms::list(ctx.pool(), &actor.household_id).await?;
        if !terms.iter().any(|x| &x.term.id == t) {
            return Err(CoreError::invalid("termId", "Unknown term"));
        }
    }
    let data = compact(serde_json::json!({
        "kind": "report_comments",
        "title": format!("Report comments: {}", student.display_name),
        "studentId": student.id,
        "termId": r.term_id,
        "comments": comments,
    }));
    let p = Proposal {
        target_type: "documents",
        target_id: Some(student.id),
        op: "create",
        data,
        meta: serde_json::json!({}),
    };
    propose(&ctx, "hearth_draft_report_comments", vec![p]).await
}

// ---- hearth_draft_plan ----

const PLAN_KINDS: [&str; 3] = ["syllabus", "unit_study", "project_plan"];

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MilestoneIn {
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    due: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PlanLessonIn {
    unit_id: String,
    title: String,
    student_id: Option<String>,
    objectives: Option<String>,
    est_minutes: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PlanReq {
    kind: String,
    title: String,
    body: String,
    #[serde(default)]
    student_ids: Vec<String>,
    course_id: Option<String>,
    #[serde(default)]
    milestones: Vec<MilestoneIn>,
    #[serde(default)]
    lessons: Vec<PlanLessonIn>,
}

/// One `documents` draft for the plan, plus one `lessons` draft per lesson (each applied by
/// `lesson.create` when accepted), grouped.
async fn draft_plan(ctx: Ctx, v: Value) -> CoreResult<Value> {
    connected(&ctx)?;
    let r: PlanReq = parse(v)?;
    let actor = ctx.actor()?.clone();
    let hid = actor.household_id.clone();
    if !PLAN_KINDS.contains(&r.kind.as_str()) {
        return Err(CoreError::invalid("kind", "syllabus, unit_study or project_plan"));
    }
    let title = required_text("title", &r.title)?;
    for sid in &r.student_ids {
        students::get_in(ctx.pool(), &actor, sid).await?;
    }
    if let Some(cid) = &r.course_id {
        courses::get(ctx.pool(), &hid, cid).await?;
    }
    let mut milestones = Vec::with_capacity(r.milestones.len());
    for (i, m) in r.milestones.into_iter().enumerate() {
        let t = required_text("title", &m.title).map_err(|e| at("milestones", i, e))?;
        if let Some(d) = &m.due {
            date("due", d).map_err(|e| at("milestones", i, e))?;
        }
        milestones.push(MilestoneIn { title: t, due: m.due });
    }
    let group = hearth_core::ids::new_id();
    let meta = serde_json::json!({ "groupId": group, "summary": title });
    let mut list = vec![Proposal {
        target_type: "documents",
        target_id: None,
        op: "create",
        data: compact(serde_json::json!({
            "kind": r.kind,
            "title": title,
            "studentIds": r.student_ids,
            "courseId": r.course_id.clone(),
            "body": r.body,
            "milestones": milestones,
        })),
        meta: meta.clone(),
    }];
    for (i, l) in r.lessons.into_iter().enumerate() {
        let lesson = async {
            let unit = hearth_core::lessons::get_unit(ctx.pool(), &hid, &l.unit_id)
                .await
                .map_err(|_| CoreError::invalid("unitId", "Unknown unit"))?;
            if r.course_id.as_ref().is_some_and(|c| *c != unit.course_id) {
                return Err(CoreError::invalid("unitId", "That unit is in another course"));
            }
            if let Some(sid) = &l.student_id {
                students::get_in(ctx.pool(), &actor, sid).await?;
            }
            if l.est_minutes.is_some_and(|m| m <= 0) {
                return Err(CoreError::invalid("estMinutes", "Minutes must be more than zero"));
            }
            Ok(compact(serde_json::json!({
                "unitId": unit.id,
                "title": required_text("title", &l.title)?,
                "studentId": l.student_id,
                "objectives": l.objectives,
                "estMinutes": l.est_minutes,
            })))
        };
        let data = lesson.await.map_err(|e| at("lessons", i, e))?;
        list.push(Proposal { target_type: "lessons", target_id: None, op: "create", data, meta: meta.clone() });
    }
    propose(&ctx, "hearth_draft_plan", list).await
}

// ---- hearth_apply_draft ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ApplyReq {
    draft_id: String,
}

/// Reports what became of a draft this app proposed. Never applies anything: the guardian applies
/// a draft by accepting it in the drafts inbox (ADR-106). Another app's draft, or one that isn't an
/// app's, is not found.
async fn apply_draft(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let app = connected(&ctx)?.connection_id.clone();
    let r: ApplyReq = parse(v)?;
    let d = match drafts::get(ctx.pool(), ctx.actor()?, &r.draft_id).await {
        Ok(d) if d.mcp_app_id.as_deref() == Some(app.as_str()) => d,
        Ok(_) | Err(CoreError::NotFound(_)) => return Err(CoreError::not_found("draft")),
        Err(e) => return Err(e),
    };
    match d.status.as_str() {
        "pending" => {
            Err(CoreError::invalid("draftId", format!("Waiting for the guardian. Accept it in Hearth → {INBOX}.")))
        }
        "discarded" => Err(CoreError::invalid("draftId", "The guardian discarded this draft.")),
        status => ok(serde_json::json!({
            "status": "applied",
            "draftId": d.id,
            "decidedAt": d.decided_at,
            "edited": status == "edited",
            "targetType": d.target_type,
        })),
    }
}

struct Entry {
    command: &'static str,
    kind: McpKind,
    scope: Scope,
    data_class: Option<DataClass>,
    name: &'static str,
    title: &'static str,
    description: &'static str,
    input_schema: &'static str,
}

const fn tool(
    command: &'static str,
    scope: Scope,
    data_class: Option<DataClass>,
    name: &'static str,
    title: &'static str,
    description: &'static str,
    input_schema: &'static str,
) -> Entry {
    Entry { command, kind: McpKind::Tool, scope, data_class, name, title, description, input_schema }
}

const fn resource(
    command: &'static str,
    data_class: DataClass,
    name: &'static str,
    title: &'static str,
    description: &'static str,
    input_schema: &'static str,
) -> Entry {
    Entry {
        command,
        kind: McpKind::Resource,
        scope: Scope::Read,
        data_class: Some(data_class),
        name,
        title,
        description,
        input_schema,
    }
}

/// Every annotated command (AI_INTEGRATION §3.4: 16 tools and 4 resources).
const ENTRIES: &[Entry] = &[
    tool(
        "mcp.tool.listStudents",
        Scope::Read,
        Some(D1),
        "hearth_list_students",
        "List students",
        "Lists the household's students. Shares: student names, ages, grade levels and courses.",
        include_str!("mcp/schemas/hearth_list_students.input.json"),
    ),
    tool(
        "mcp.tool.getSchedule",
        Scope::Read,
        Some(D1),
        "hearth_get_schedule",
        "Get the schedule",
        "Gets the scheduled blocks for a date range, for everyone or one student. Shares: block titles, times, categories and which students each block is for.",
        include_str!("mcp/schemas/hearth_get_schedule.input.json"),
    ),
    tool(
        "mcp.tool.getTextbookStructure",
        Scope::Read,
        Some(D1),
        "hearth_get_textbook_structure",
        "Get a textbook's structure",
        "Gets a textbook's chapters, sections, page ranges and problem numbers. Never the book's text or answer keys. Shares: the book's title and structure.",
        include_str!("mcp/schemas/hearth_get_textbook_structure.input.json"),
    ),
    tool(
        "mcp.tool.listAssignments",
        Scope::Read,
        Some(D2),
        "hearth_list_assignments",
        "List assignments",
        "Lists assignments, optionally for one student, course, status or due-date range. Shares: assignment titles, courses, due dates and status.",
        include_str!("mcp/schemas/hearth_list_assignments.input.json"),
    ),
    tool(
        "mcp.tool.getGradebook",
        Scope::Read,
        Some(D2),
        "hearth_get_gradebook",
        "Get the gradebook",
        "Gets a student's grades: per-course averages and graded items. Shares: grades and scores.",
        include_str!("mcp/schemas/hearth_get_gradebook.input.json"),
    ),
    tool(
        "mcp.tool.getReadingLog",
        Scope::Read,
        Some(D2),
        "hearth_get_reading_log",
        "Get the reading log",
        "Gets a student's reading log for a date range. Shares: book titles, reading dates and session lengths.",
        include_str!("mcp/schemas/hearth_get_reading_log.input.json"),
    ),
    tool(
        "mcp.tool.getProgress",
        Scope::Read,
        Some(D2),
        "hearth_get_progress",
        "Get progress",
        "Gets a student's computed progress metrics and flags for the last four weeks, the term or the year. Shares: progress metrics and flags.",
        include_str!("mcp/schemas/hearth_get_progress.input.json"),
    ),
    tool(
        "mcp.tool.getCompliance",
        Scope::Read,
        Some(D1),
        "hearth_get_compliance",
        "Get compliance",
        "Gets the household's compliance requirements, tasks and program windows, each with its source. Shares: requirement and task status and program dates.",
        include_str!("mcp/schemas/hearth_get_compliance.input.json"),
    ),
    tool(
        "mcp.tool.searchLibrary",
        Scope::Read,
        Some(D0),
        "hearth_search_library",
        "Search the library",
        "Searches Hearth's library of materials and research entries. Shares: no household data.",
        include_str!("mcp/schemas/hearth_search_library.input.json"),
    ),
    tool(
        "mcp.tool.draftAssignments",
        Scope::Draft,
        Some(D1),
        "hearth_draft_assignments",
        "Draft assignments",
        "Proposes assignments from a textbook's sections and a template. They wait in the guardian's AI drafts inbox; nothing is assigned until the guardian accepts. Shares: the draft's id and status.",
        include_str!("mcp/schemas/hearth_draft_assignments.input.json"),
    ),
    tool(
        "mcp.tool.draftScheduleChange",
        Scope::Draft,
        Some(D1),
        "hearth_draft_schedule_change",
        "Draft a schedule change",
        "Proposes added, moved or changed schedule blocks, shown to the guardian as a diff. Nothing changes until the guardian accepts. Shares: the draft's id and status.",
        include_str!("mcp/schemas/hearth_draft_schedule_change.input.json"),
    ),
    tool(
        "mcp.tool.draftMessage",
        Scope::Draft,
        Some(D2),
        "hearth_draft_message",
        "Draft a message",
        "Saves an email, letter or note as a draft for the guardian. Nothing is sent. Shares: the draft's id and status.",
        include_str!("mcp/schemas/hearth_draft_message.input.json"),
    ),
    tool(
        "mcp.tool.draftFeedback",
        Scope::Draft,
        Some(D2),
        "hearth_draft_feedback",
        "Draft feedback",
        "Proposes feedback and a suggested score for a submission. The student sees nothing until the guardian accepts. Shares: the draft's id and status.",
        include_str!("mcp/schemas/hearth_draft_feedback.input.json"),
    ),
    tool(
        "mcp.tool.draftReportComments",
        Scope::Draft,
        Some(D2),
        "hearth_draft_report_comments",
        "Draft report comments",
        "Proposes term comments for a student, one per course, for the guardian to accept. Shares: the draft's id and status.",
        include_str!("mcp/schemas/hearth_draft_report_comments.input.json"),
    ),
    tool(
        "mcp.tool.draftPlan",
        Scope::Draft,
        Some(D1),
        "hearth_draft_plan",
        "Draft a plan",
        "Proposes a syllabus, unit study or project plan, with optional milestones and lessons, for the guardian to accept. Shares: the draft's id and status.",
        include_str!("mcp/schemas/hearth_draft_plan.input.json"),
    ),
    tool(
        "mcp.tool.applyDraft",
        Scope::Admin,
        None,
        "hearth_apply_draft",
        "Check an applied draft",
        "Reports whether the guardian accepted a draft this app proposed; accepted drafts are applied in Hearth when the guardian accepts them. Never applies anything itself. Shares: the draft's status only.",
        include_str!("mcp/schemas/hearth_apply_draft.input.json"),
    ),
    resource(
        "mcp.resource.studentSummary",
        D1,
        "hearth://students/{id}/summary",
        "Student summary",
        "A student's summary for planning. Shares: the student's name, age, grade level, courses, textbooks, books being read, and how many assignments are due this week or overdue.",
        include_str!("mcp/schemas/resource_student_summary.input.json"),
    ),
    resource(
        "mcp.resource.textbookStructure",
        D1,
        "hearth://textbooks/{id}/structure",
        "Textbook structure",
        "A textbook's chapters, sections, page ranges and problem numbers. Never the book's text or answer keys. Shares: the book's title and structure.",
        include_str!("mcp/schemas/resource_textbook_structure.input.json"),
    ),
    resource(
        "mcp.resource.progress",
        D2,
        "hearth://progress/{studentId}/{range}",
        "Progress",
        "A student's computed progress metrics and flags for weeks4, term or year. Shares: progress metrics and flags.",
        include_str!("mcp/schemas/resource_progress.input.json"),
    ),
    resource(
        "mcp.resource.compliance",
        D1,
        "hearth://compliance/{jurisdiction}",
        "Compliance",
        "The household's compliance requirements, tasks and program windows, each with its source. Shares: requirement and task status and program dates.",
        include_str!("mcp/schemas/resource_compliance.input.json"),
    ),
];

// --- Connections (S308): ordinary UI commands for the guardian, never reachable by an app ------

async fn conn_list(ctx: Ctx, _v: Value) -> CoreResult<Value> {
    ok(connections::list(ctx.pool(), ctx.actor()?).await?)
}

/// `{appName, scope, transport, acknowledgeAdmin?}` → `{connection, token, householdId}`. The token
/// is in this response only; Hearth keeps its hash.
async fn conn_create(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let n: NewConnection = parse(v)?;
    let actor = ctx.actor()?;
    let created = connections::create_at(ctx.pool(), actor, n, ctx.app.config.server.hosted, Utc::now()).await?;
    Ok(serde_json::json!({
        "connection": created.connection,
        "token": created.token,
        "householdId": actor.household_id,
    }))
}

#[derive(Deserialize)]
struct ConnId {
    id: String,
}

async fn conn_revoke(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: ConnId = parse(v)?;
    ok(connections::revoke_at(ctx.pool(), ctx.actor()?, &r.id, Utc::now()).await?)
}

pub fn register(r: &mut Registry) {
    r.add("mcp.connection.list", MinRole::Guardian, conn_list);
    r.add("mcp.connection.create", MinRole::Guardian, conn_create);
    r.add("mcp.connection.revoke", MinRole::Guardian, conn_revoke);
    for e in ENTRIES {
        let mcp = Mcp {
            expose: true,
            kind: e.kind,
            scope: e.scope,
            data_class: e.data_class,
            // Read scope never writes; draft tools write drafts; apply only reports (ADR-102).
            read_only: e.scope != Scope::Draft,
            name: e.name,
            title: e.title,
            description: e.description,
            input_schema: e.input_schema,
        };
        let g = MinRole::Guardian;
        match e.command {
            "mcp.tool.listStudents" => r.add_mcp(e.command, g, mcp, list_students),
            "mcp.tool.getSchedule" => r.add_mcp(e.command, g, mcp, get_schedule),
            "mcp.tool.getTextbookStructure" => r.add_mcp(e.command, g, mcp, get_textbook_structure),
            "mcp.tool.listAssignments" => r.add_mcp(e.command, g, mcp, list_assignments),
            "mcp.tool.getGradebook" => r.add_mcp(e.command, g, mcp, get_gradebook),
            "mcp.tool.getReadingLog" => r.add_mcp(e.command, g, mcp, get_reading_log),
            "mcp.tool.getProgress" => r.add_mcp(e.command, g, mcp, get_progress),
            "mcp.tool.getCompliance" => r.add_mcp(e.command, g, mcp, get_compliance),
            "mcp.tool.searchLibrary" => r.add_mcp(e.command, g, mcp, search_library),
            "mcp.resource.studentSummary" => r.add_mcp(e.command, g, mcp, student_summary),
            "mcp.resource.textbookStructure" => r.add_mcp(e.command, g, mcp, textbook_structure),
            // The same payload and output as the tool: `{studentId, range}` → `{summary}`.
            "mcp.resource.progress" => r.add_mcp(e.command, g, mcp, get_progress),
            "mcp.resource.compliance" => r.add_mcp(e.command, g, mcp, compliance_resource),
            "mcp.tool.draftAssignments" => r.add_mcp(e.command, g, mcp, draft_assignments),
            "mcp.tool.draftScheduleChange" => r.add_mcp(e.command, g, mcp, draft_schedule_change),
            "mcp.tool.draftMessage" => r.add_mcp(e.command, g, mcp, draft_message),
            "mcp.tool.draftFeedback" => r.add_mcp(e.command, g, mcp, draft_feedback),
            "mcp.tool.draftReportComments" => r.add_mcp(e.command, g, mcp, draft_report_comments),
            "mcp.tool.draftPlan" => r.add_mcp(e.command, g, mcp, draft_plan),
            "mcp.tool.applyDraft" => r.add_mcp(e.command, g, mcp, apply_draft),
            other => panic!("{other} has no handler"),
        }
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::auth::Actor;
    use hearth_core::mcp::{Caller, Transport};
    use serde_json::json;

    use super::*;
    use crate::registry::is_community;
    use crate::testkit::Kit;

    fn snapshot(r: &Registry) -> String {
        let list: Vec<Value> = r
            .exposed()
            .into_iter()
            .map(|(_, m)| {
                json!({
                    "name": m.name,
                    "title": m.title,
                    "description": m.description,
                    "kind": m.kind.as_str(),
                    "scope": m.scope.as_str(),
                    "dataClass": m.data_class.map(|c| c.as_str()),
                    "readOnly": m.read_only,
                    "inputSchema": serde_json::from_str::<Value>(m.input_schema).unwrap(),
                })
            })
            .collect();
        serde_json::to_string_pretty(&list).unwrap() + "\n"
    }

    /// S303 Check: the exposed commands and their schemas, in a deterministic order, against the
    /// golden file. Regenerate with `UPDATE_MCP_SNAPSHOT=1 cargo test -p hearth-api exposed_commands`.
    #[test]
    fn exposed_commands_and_schemas_match_the_snapshot() {
        let r = crate::registry();
        let a: Vec<_> = r.exposed().into_iter().map(|(c, m)| (c, m.kind, m.name)).collect();
        let b: Vec<_> = r.exposed().into_iter().map(|(c, m)| (c, m.kind, m.name)).collect();
        assert_eq!(a, b, "exposed() must be deterministic");

        let tools: Vec<&str> =
            r.exposed().iter().filter(|(_, m)| m.kind == McpKind::Tool).map(|(_, m)| m.name).collect();
        assert_eq!(
            tools,
            [
                "hearth_apply_draft",
                "hearth_draft_assignments",
                "hearth_draft_feedback",
                "hearth_draft_message",
                "hearth_draft_plan",
                "hearth_draft_report_comments",
                "hearth_draft_schedule_change",
                "hearth_get_compliance",
                "hearth_get_gradebook",
                "hearth_get_progress",
                "hearth_get_reading_log",
                "hearth_get_schedule",
                "hearth_get_textbook_structure",
                "hearth_list_assignments",
                "hearth_list_students",
                "hearth_search_library",
            ]
        );
        let resources: Vec<&str> =
            r.exposed().iter().filter(|(_, m)| m.kind == McpKind::Resource).map(|(_, m)| m.name).collect();
        assert_eq!(
            resources,
            [
                "hearth://compliance/{jurisdiction}",
                "hearth://progress/{studentId}/{range}",
                "hearth://students/{id}/summary",
                "hearth://textbooks/{id}/structure",
            ]
        );
        // Tools come before resources.
        let kinds: Vec<McpKind> = r.exposed().iter().map(|(_, m)| m.kind).collect();
        assert!(kinds.windows(2).all(|w| w[0] <= w[1]));

        for (command, m) in r.exposed() {
            let schema: Value = serde_json::from_str(m.input_schema).unwrap_or_else(|e| panic!("{command}: {e}"));
            assert_eq!(schema["$schema"], "https://json-schema.org/draft/2020-12/schema", "{command}");
            assert_eq!(schema["type"], "object", "{command}");
            assert_eq!(schema["additionalProperties"], false, "{command}");
            hearth_core::ai::validate::compile(&schema).unwrap_or_else(|e| panic!("{command}: {e}"));
            assert_eq!(r.get(command).unwrap().min_role, MinRole::Guardian, "{command}");
            assert!(!is_community(command) && command.starts_with("mcp."), "{command}");
            assert_ne!(
                m.data_class,
                Some(hearth_core::ai::DataClass::D3),
                "{command}: sensitive notes never go to apps"
            );
            assert_eq!(m.data_class.is_none(), m.name == "hearth_apply_draft", "{command}");
            match m.scope {
                Scope::Read => assert!(m.read_only, "{command}"),
                Scope::Draft => assert!(!m.read_only, "{command}"),
                Scope::Admin => assert_eq!(m.name, "hearth_apply_draft", "{command}"),
            }
            if m.kind == McpKind::Resource {
                assert_eq!(m.scope, Scope::Read, "{command}");
                assert!(m.name.starts_with("hearth://"), "{command}");
                // The schema describes exactly the URI template's variables.
                let vars: Vec<&str> = m.name.split('{').skip(1).map(|s| s.split('}').next().unwrap()).collect();
                let mut props: Vec<&str> =
                    schema["properties"].as_object().unwrap().keys().map(|k| k.as_str()).collect();
                props.sort();
                let mut sorted = vars.clone();
                sorted.sort();
                assert_eq!(props, sorted, "{command}");
            }
            assert!(!m.title.is_empty(), "{command}");
            let shares = m.description.rsplit("Shares: ").next().unwrap();
            assert!(
                m.description.contains("Shares: ") && shares.len() > 5 && shares.ends_with('.'),
                "{command}: the description must end with what data it shares"
            );
            // Never answer keys or book text, whatever the description says elsewhere.
            assert!(!shares.contains("answer key"), "{command}");
        }

        // Only `mcp.tool.*` and `mcp.resource.*` carry an annotation: drafts, answer keys, auth,
        // backups and the community are never reachable by an app.
        for c in r.commands() {
            if c.mcp.is_some() {
                assert!(c.name.starts_with("mcp.tool.") || c.name.starts_with("mcp.resource."), "{}", c.name);
            }
        }
        for name in ["draft.accept", "answerKey.list", "answerKey.set", "auth.login", "backup.list", "student.list"] {
            assert!(r.get(name).is_some_and(|c| c.mcp.is_none()), "{name}");
        }
        assert_eq!(r.exposed().len(), 20);
        assert_eq!(r.by_mcp_name(McpKind::Tool, "hearth_list_students").map(|(c, _)| c), Some("mcp.tool.listStudents"));
        assert_eq!(
            r.by_mcp_name(McpKind::Resource, "hearth://progress/{studentId}/{range}").map(|(c, _)| c),
            Some("mcp.resource.progress")
        );
        assert!(r.by_mcp_name(McpKind::Resource, "hearth_list_students").is_none());
        assert!(r.by_mcp_name(McpKind::Tool, "hearth_nope").is_none());

        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/mcp/tools.snapshot.json");
        let got = snapshot(&r);
        if std::env::var("UPDATE_MCP_SNAPSHOT").is_ok() || !path.exists() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &got).unwrap();
        }
        let expected = std::fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
        assert_eq!(got, expected, "MCP tools changed: update fixtures/mcp/tools.snapshot.json");
    }

    fn caller(actor: &Actor, scope: Scope) -> Caller {
        Caller {
            connection_id: "conn".into(),
            app_name: "Test app".into(),
            scope,
            transport: Transport::Http,
            actor: actor.clone(),
        }
    }

    async fn as_app(k: &Kit, actor: &Actor, scope: Scope, command: &str) -> CoreResult<Value> {
        let mut ctx = Ctx::new(k.app.clone(), Some(actor.clone()), None);
        ctx.mcp = Some(caller(actor, scope));
        k.registry.call(ctx, command, json!({})).await
    }

    fn forbidden(r: &CoreResult<Value>) -> bool {
        matches!(r, Err(CoreError::Forbidden(_)))
    }

    #[tokio::test]
    async fn mcp_commands_need_a_connected_app_and_apps_reach_nothing_else() {
        let k = Kit::new().await;
        // The UI (no connected app) never reaches an MCP command, even as the guardian.
        for (command, _) in k.registry.exposed() {
            assert!(forbidden(&k.guardian(command, json!({})).await), "{command} from the UI");
        }
        // A connected app reaches no UI command, whatever its scope.
        for command in ["student.list", "draft.accept", "answerKey.list", "auth.me", "backup.list"] {
            assert!(forbidden(&as_app(&k, &k.guardian, Scope::Admin, command).await), "{command} from an app");
        }
        // Scope: a read app can't draft or apply; a draft app can't apply.
        assert!(forbidden(&as_app(&k, &k.guardian, Scope::Read, "mcp.tool.draftMessage").await));
        assert!(forbidden(&as_app(&k, &k.guardian, Scope::Read, "mcp.tool.applyDraft").await));
        assert!(forbidden(&as_app(&k, &k.guardian, Scope::Draft, "mcp.tool.applyDraft").await));
        // Within scope, the guardian's app gets through the gate.
        let r = as_app(&k, &k.guardian, Scope::Read, "mcp.tool.listStudents").await;
        assert!(r.as_ref().is_ok_and(|v| v["students"].is_array()), "{r:?}");
        let r = as_app(&k, &k.guardian, Scope::Draft, "mcp.tool.draftMessage").await;
        assert!(matches!(r, Err(CoreError::Invalid { .. })), "past the gate, refused for its input: {r:?}");
        // The role still applies: an app acting as a student or a co-teacher is refused.
        let eli = k.student_actor(&k.eli);
        for actor in [&eli, &k.coteacher] {
            for (command, _) in k.registry.exposed() {
                assert!(forbidden(&as_app(&k, actor, Scope::Admin, command).await), "{command} as {:?}", actor.role);
            }
        }
        // The context's actor must be the connection's own guardian: a student's connection is
        // refused even if the context carries a guardian.
        for (command, _) in k.registry.exposed() {
            let mut ctx = Ctx::new(k.app.clone(), Some(k.guardian.clone()), None);
            ctx.mcp = Some(caller(&eli, Scope::Admin));
            assert!(forbidden(&k.registry.call(ctx, command, json!({})).await), "{command} for a student's connection");
        }
    }
    #[tokio::test]
    async fn students_and_coteachers_cannot_create_connections() {
        let k = Kit::new().await;
        let req = json!({ "appName": "Desk app", "scope": "read", "transport": "http" });
        // Neither a student nor a co-teacher can create, list or revoke a connection.
        assert!(forbidden(&k.as_student(&k.eli, "mcp.connection.create", req.clone()).await));
        assert!(forbidden(&k.as_actor(&k.coteacher, "mcp.connection.create", req.clone()).await));
        let eli = k.student_actor(&k.eli);
        for actor in [&eli, &k.coteacher] {
            assert!(forbidden(&k.as_actor(actor, "mcp.connection.list", json!({})).await));
            assert!(forbidden(&k.as_actor(actor, "mcp.connection.revoke", json!({ "id": "x" })).await));
        }
        // Nor through core directly.
        let n = NewConnection {
            app_name: "Desk app".into(),
            scope: Scope::Read,
            transport: Transport::Stdio,
            acknowledge_admin: false,
        };
        assert!(matches!(
            connections::create_at(&k.app.pool, &eli, n, false, Utc::now()).await,
            Err(CoreError::Forbidden(_))
        ));
        // A connected app can't manage connections either, whatever its scope.
        for command in ["mcp.connection.create", "mcp.connection.list", "mcp.connection.revoke"] {
            let mut ctx = Ctx::new(k.app.clone(), Some(k.guardian.clone()), None);
            ctx.mcp = Some(caller(&k.guardian, Scope::Admin));
            assert!(forbidden(&k.registry.call(ctx, command, req.clone()).await), "{command} from an app");
        }
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mcp_connection").fetch_one(&k.app.pool).await.unwrap();
        assert_eq!(n, 0);

        // The guardian: the token comes back once, then never again.
        let created = k.guardian("mcp.connection.create", req.clone()).await.unwrap();
        let token = created["token"].as_str().unwrap().to_string();
        assert!(token.starts_with("hm1_"));
        assert_eq!(created["householdId"], json!(k.guardian.household_id));
        let id = created["connection"]["id"].as_str().unwrap().to_string();
        assert_eq!(created["connection"]["appName"], "Desk app");
        let listed = k.guardian("mcp.connection.list", json!({})).await.unwrap();
        assert_eq!(listed.as_array().unwrap().len(), 1);
        assert!(!listed.to_string().contains(&token[4..]), "the list never carries the token");
        let revoked = k.guardian("mcp.connection.revoke", json!({ "id": id })).await.unwrap();
        assert!(revoked["revokedAt"].is_string());
        assert_eq!(k.guardian("mcp.connection.list", json!({})).await.unwrap(), json!([]));
        let bad = json!({ "appName": "x", "scope": "owner", "transport": "http" });
        assert!(matches!(k.guardian("mcp.connection.create", bad).await, Err(CoreError::Invalid { .. })));

        // A hosted Hearth issues no static tokens.
        let hosted = Kit::with_config(|c| c.server.hosted = true).await;
        assert!(matches!(hosted.guardian("mcp.connection.create", req).await, Err(CoreError::Invalid { .. })));
    }

    #[test]
    fn a_grade_filter_matches_grade_ranges() {
        assert_eq!(grade_number("K"), Some(0));
        assert_eq!(grade_number("Grade 5"), Some(5));
        assert_eq!(grade_number("5th"), Some(5));
        assert_eq!(grade_number("13"), None);
        assert!(grade_matches("5", ["K–12"]));
        assert!(grade_matches("grade 5", ["Online", "3-8"]));
        assert!(!grade_matches("9", ["3-8", "Online"]));
        assert!(grade_matches("k", ["Elementary"]));
        assert!(!grade_matches("7", ["Elementary"]));
        assert!(grade_matches("12", ["All ages"]));
        assert!(grade_matches("4", ["Multi-grade"]));
        assert!(!grade_matches("4", ["Diagnostic", "Online"]));
        // Not a grade level: matched as text.
        assert!(grade_matches("preschool", ["Preschool–K"]));
    }
}
