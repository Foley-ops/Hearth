//! The commands connected AI apps call over MCP (AI_INTEGRATION §3.4). Each is a guardian-only
//! wrapper with an MCP annotation and an allow-listed output, so existing UI commands are never
//! exposed as they are. Only connected apps reach these (see the gate in `Registry::call`).
//! Handlers arrive with the MCP steps (S305 read tools, S306 resources, S307 draft tools).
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
use hearth_core::grading::math::Average;
use hearth_core::mcp::Scope;
use hearth_core::time::{local_to_utc, parse_date, today};
use hearth_core::{CoreError, CoreResult, assignments, books, courses, household, students};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::registry::{Ctx, Mcp, McpKind, MinRole, Registry, ok, parse};

/// Not built yet: the handler arrives in a later MCP step.
async fn pending(_ctx: Ctx, _v: Value) -> CoreResult<Value> {
    Err(CoreError::Unavailable("Not built yet".into()))
}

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

pub fn register(r: &mut Registry) {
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
            _ => r.add_mcp(e.command, g, mcp, pending),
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
        assert!(matches!(r, Err(CoreError::Unavailable(_))), "{r:?}");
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
