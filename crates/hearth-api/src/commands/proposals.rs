//! The shared kit for proposing drafts (ADR-106): connected AI apps' draft tools (`commands::mcp`)
//! and Hearth's own AI features (`ai_features`) both turn what they propose into [`Proposal`]s and
//! store them here, as pending drafts in the guardian's inbox. Nothing here writes a record:
//! `draft.accept` applies a draft later, through the normal command for its target.
//!
//! Every proposal is checked before any is stored (its target and op must be ones `draft.accept`
//! can apply, and its size must fit), then all are stored in one transaction, so one call or one
//! AI answer stores all of its drafts or none.

use chrono::Duration;
use hearth_core::ai::gateway::Provenance;
use hearth_core::assignments::{self, AssignmentInput};
use hearth_core::books::checks::{self, CheckInput};
use hearth_core::drafts::{self, NewDraft, Source};
use hearth_core::grading::rubrics::{self, RubricInput};
use hearth_core::scheduler::blocks::{self, Block, NewBlock};
use hearth_core::scheduler::conflicts::all_occurrences;
use hearth_core::scheduler::ops::Scope as MoveScope;
use hearth_core::scheduler::rhythms::{self, RhythmInput};
use hearth_core::students::Student;
use hearth_core::templates::generate::{PreviewRequest, Range as GenRange};
use hearth_core::time::{format_iso, parse_iso};
use hearth_core::{CoreError, CoreResult, courses};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::registry::Ctx;

/// Where the guardian finds drafts.
pub(crate) const INBOX: &str = "Settings → AI → Drafts inbox";

/// One draft: its target, the op and data `draft.accept` applies, and `meta`, which only the inbox
/// reads (a preview, the state before a change, a group id, warnings).
#[derive(Debug, Clone)]
pub struct Proposal {
    pub target_type: &'static str,
    pub target_id: Option<String>,
    pub op: &'static str,
    pub data: Value,
    pub meta: Value,
}

impl Proposal {
    /// A document draft (a syllabus, a letter, a digest): accepting it writes nothing; the
    /// guardian keeps, edits, copies or prints it. `extra` adds fields to `data` (`studentIds`,
    /// `courseId`, `termId`, `sections`) and may override `kind` and `title`.
    pub fn document(kind: &str, title: &str, body: &str, extra: Value) -> Proposal {
        let mut data = json!({ "kind": kind, "title": title, "body": body });
        if let (Some(d), Value::Object(x)) = (data.as_object_mut(), extra) {
            for (k, v) in x {
                d.insert(k, v);
            }
        }
        Proposal { target_type: "documents", target_id: None, op: "create", data, meta: json!({}) }
    }
}

/// Drop the `null` fields of an object, so a draft's data holds only what was proposed.
pub(crate) fn compact(v: Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(m.into_iter().filter(|(_, v)| !v.is_null()).collect()),
        other => other,
    }
}

/// Text that must not be blank, trimmed.
pub(crate) fn required_text(field: &str, s: &str) -> CoreResult<String> {
    let t = s.trim();
    if t.is_empty() {
        return Err(CoreError::invalid(field, "This can't be blank"));
    }
    Ok(t.to_string())
}

/// Name an invalid field by its place in a list (`changes[2].categoryId`).
pub(crate) fn at(list: &str, i: usize, e: CoreError) -> CoreError {
    match e {
        CoreError::Invalid { field, message } => CoreError::invalid(format!("{list}[{i}].{field}"), message),
        other => other,
    }
}

/// Who proposed the drafts.
pub(crate) enum Origin {
    /// A connected AI app's draft tool (`feature_key` `mcp:<tool>`, no provenance).
    App { tool: &'static str, app_id: String },
    /// One of Hearth's AI features, with where its answer came from.
    Feature { key: &'static str, provenance: Provenance },
}

/// Check every proposal (an applyable target and op, a size that fits), then store all of them as
/// pending drafts in one transaction. Returns their ids, in order.
pub(crate) async fn store(ctx: &Ctx, origin: Origin, list: Vec<Proposal>) -> CoreResult<Vec<String>> {
    let hid = ctx.actor()?.household_id.clone();
    for p in &list {
        // A draft accept would refuse is a bug in whatever proposed it, never the guardian's.
        crate::commands::drafts::applyable(p.target_type, p.op)
            .map_err(|e| CoreError::Internal(format!("unapplyable draft proposed: {e}")))?;
    }
    let (feature_key, provenance, mcp_app_id) = match origin {
        Origin::App { tool, app_id } => (format!("mcp:{tool}"), None, Some(app_id)),
        Origin::Feature { key, provenance } => (key.to_string(), Some(provenance), None),
    };
    let drafts: Vec<NewDraft> = list
        .into_iter()
        .map(|p| NewDraft {
            source: Source::Ai,
            feature_key: feature_key.clone(),
            plugin_id: None,
            target_type: p.target_type.into(),
            target_id: p.target_id,
            payload: json!({ "op": p.op, "data": p.data, "meta": p.meta }),
            provenance: provenance.clone(),
            mcp_app_id: mcp_app_id.clone(),
        })
        .collect();
    drafts::create_all(ctx.pool(), &hid, drafts).await
}

// ---- Messages ----

/// The kinds of message a draft may be (`messages` drafts).
pub(crate) const MESSAGE_KINDS: [&str; 3] = ["email", "letter", "note"];

/// One `messages`/`create` draft: an email, letter or note for the guardian to send themselves.
/// Accepting it sends and writes nothing. Blank `to_label` and `subject` are left out; the body
/// can't be blank.
pub(crate) fn message(kind: &str, to_label: Option<&str>, subject: Option<&str>, body: &str) -> CoreResult<Proposal> {
    if !MESSAGE_KINDS.contains(&kind) {
        return Err(CoreError::invalid("kind", "email, letter or note"));
    }
    let data = compact(json!({
        "kind": kind,
        "toLabel": to_label.map(str::trim).filter(|s| !s.is_empty()),
        "subject": subject.map(str::trim).filter(|s| !s.is_empty()),
        "body": required_text("body", body)?,
    }));
    Ok(Proposal { target_type: "messages", target_id: None, op: "create", data, meta: json!({}) })
}

// ---- Report comments ----

/// One `documents` draft of term comments for `student`, one per course (`(courseId, body)`), from
/// a connected AI app (`hearth_draft_report_comments`) or Hearth's own report comments (S339).
/// Checked in this order: at least one comment, each course one the student takes, each body not
/// blank, and the term (when given) one of the household's. Accepting it writes nothing: no grade
/// is ever set from it.
pub(crate) async fn report_comments(
    ctx: &Ctx,
    student: &Student,
    term_id: Option<&str>,
    comments: Vec<(String, String)>,
) -> CoreResult<Proposal> {
    if comments.is_empty() {
        return Err(CoreError::invalid("comments", "Write at least one comment"));
    }
    let hid = &ctx.actor()?.household_id;
    let enrolled: Vec<String> =
        courses::list(ctx.pool(), hid, Some(&student.id)).await?.into_iter().map(|c| c.row.id).collect();
    let mut list = Vec::with_capacity(comments.len());
    for (i, (course_id, body)) in comments.into_iter().enumerate() {
        if !enrolled.contains(&course_id) {
            return Err(CoreError::invalid(
                format!("comments[{i}].courseId"),
                format!("{} isn't in that course", student.display_name),
            ));
        }
        let body = required_text("body", &body).map_err(|e| at("comments", i, e))?;
        list.push(json!({ "courseId": course_id, "body": body }));
    }
    if let Some(t) = term_id {
        let terms = hearth_core::terms::list(ctx.pool(), hid).await?;
        if !terms.iter().any(|x| x.term.id == t) {
            return Err(CoreError::invalid("termId", "Unknown term"));
        }
    }
    let data = compact(json!({
        "kind": "report_comments",
        "title": format!("Report comments: {}", student.display_name),
        "studentId": student.id,
        "termId": term_id,
        "comments": list,
    }));
    Ok(Proposal { target_type: "documents", target_id: Some(student.id.clone()), op: "create", data, meta: json!({}) })
}

// ---- Assignments ----

/// One `assignments`/`create` draft, checked now exactly as `assignment.create` will check it when
/// the guardian accepts (`assignments::check`: title, answer and grading modes, due date, points,
/// the household's own course and student). `data` is the command's request (camelCase
/// `AssignmentInput`), built by the proposer from validated values. The caller may set
/// `target_id` (the section the work is about) for the inbox; nothing applies it.
pub(crate) async fn assignment_create(ctx: &Ctx, data: Value, meta: Value) -> CoreResult<Proposal> {
    let input: AssignmentInput = serde_json::from_value(data.clone())
        .map_err(|e| CoreError::Internal(format!("assignment draft data doesn't fit assignment.create: {e}")))?;
    assignments::check(ctx.pool(), ctx.actor()?, &input).await?;
    Ok(Proposal { target_type: "assignments", target_id: None, op: "create", data: compact(data), meta })
}

// ---- Rubrics ----

/// One `rubrics`/`create` draft (S330): a reusable rubric, attached to an assignment when
/// `data.assignmentId` is set, checked now exactly as `rubric.save` will check it when the
/// guardian accepts (`rubrics::check`: the shape, descending points, the household's own
/// assignment). `data` is the command's request (`RubricInput`), built by the proposer from
/// validated values; the draft's `target_id` is the assignment.
pub(crate) async fn rubric_save(ctx: &Ctx, data: Value, meta: Value) -> CoreResult<Proposal> {
    let input: RubricInput = serde_json::from_value(data.clone())
        .map_err(|e| CoreError::Internal(format!("rubric draft data doesn't fit rubric.save: {e}")))?;
    rubrics::check(ctx.pool(), &ctx.actor()?.household_id, &input).await?;
    Ok(Proposal {
        target_type: "rubrics",
        target_id: input.assignment_id.clone(),
        op: "create",
        data: compact(data),
        meta,
    })
}

// ---- Day rhythms ----

/// One `rhythms`/`create` draft (S345 rhythm helper): a new day rhythm, checked now exactly as
/// `rhythm.create` will check it when the guardian accepts (`rhythms::check`: a name, each block's
/// time, minutes and title, the household's own category, lanes that never mix together with
/// students). `data` is the command's request (camelCase `RhythmInput`), built by the proposer
/// from validated values. Accepting saves the rhythm and nothing else; applying it to days stays
/// the guardian's own `rhythm.apply`.
pub(crate) async fn rhythm_create(ctx: &Ctx, data: Value, meta: Value) -> CoreResult<Proposal> {
    let input: RhythmInput = serde_json::from_value(data.clone())
        .map_err(|e| CoreError::Internal(format!("rhythm draft data doesn't fit rhythm.create: {e}")))?;
    rhythms::check(ctx.pool(), &ctx.actor()?.household_id, &input).await?;
    Ok(Proposal { target_type: "rhythms", target_id: None, op: "create", data: compact(data), meta })
}

// ---- Feedback (moved from `commands::mcp` in S334; shared by connected apps and writing feedback) ----

/// One criterion of a feedback draft as the inbox shows it (`meta.criteria`). Connected apps send
/// only a label, a score and a comment (their `CriterionIn`, unchanged); writing feedback (S334)
/// adds the rubric level it suggests, that level's points and the line's best, and the quotes
/// that back it. Only the inbox reads it: accepting never applies a score.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CriterionMeta {
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub points: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<String>,
}

/// What a feedback draft proposes: the comment's text and, for the guardian only, a suggested
/// score out of `max_score` (the assignment's points possible when `None`).
pub(crate) struct FeedbackIn {
    pub submission_id: String,
    pub body: String,
    pub suggested_score: Option<f64>,
    pub max_score: Option<f64>,
    pub criteria: Vec<CriterionMeta>,
}

/// One `feedback`/`create` draft for turned-in work, checked now: the household's own submission
/// (another household's is NotFound), turned in, a body that isn't blank and a suggested score no
/// more than the most it can score. Accepting adds the comment through `comment.add` (`data` is
/// exactly its request); the suggested score lives only in `meta`, which accept never reads, so
/// no feedback draft ever sets a grade.
pub(crate) async fn feedback(ctx: &Ctx, f: FeedbackIn) -> CoreResult<Proposal> {
    let actor = ctx.actor()?;
    let s = hearth_core::submissions::get(ctx.pool(), actor, &f.submission_id).await?;
    if s.submission.status == "draft" {
        return Err(CoreError::invalid("submissionId", "This work hasn't been turned in yet"));
    }
    let possible = s.assignment.row.points_possible;
    let max = f.max_score.or(possible);
    if let (Some(score), Some(max)) = (f.suggested_score, max)
        && score > max
    {
        return Err(CoreError::invalid("suggestedScore", format!("The most this work can score is {max}")));
    }
    let data = json!({
        "targetType": "submission",
        "targetId": s.submission.id,
        "body": required_text("body", &f.body)?,
    });
    let mut meta = json!({
        "assignmentId": s.assignment.row.id,
        "assignmentTitle": s.assignment.row.title,
        "suggestedScore": f.suggested_score,
        "maxScore": max,
        "criteria": f.criteria,
    });
    // The assignment's own points, when the score is out of something else (a rubric's total).
    if f.max_score.is_some() {
        meta["pointsPossible"] = json!(possible);
    }
    Ok(Proposal { target_type: "feedback", target_id: Some(s.submission.id), op: "create", data, meta: compact(meta) })
}

// ---- Reading checks ----

/// One `reading_checks`/`create` draft (S329): questions or a narration prompt on a reading entry,
/// checked now exactly as `reading.addCheck` will check it when the guardian accepts
/// (`checks::check`: an adult, the household's own entry, a known kind, questions written out).
/// `data` is the command's request (`{entryId, kind, prompt}`), built by the proposer; the draft's
/// `target_id` is the entry.
pub(crate) async fn reading_check(ctx: &Ctx, data: Value, meta: Value) -> CoreResult<Proposal> {
    let input: CheckInput = serde_json::from_value(data.clone())
        .map_err(|e| CoreError::Internal(format!("reading check draft data doesn't fit reading.addCheck: {e}")))?;
    checks::check(ctx.pool(), ctx.actor()?, &input).await?;
    Ok(Proposal {
        target_type: "reading_checks",
        target_id: Some(input.entry_id.clone()),
        op: "create",
        data: compact(data),
        meta,
    })
}

/// An `assignment.generateCommit` request as a proposer builds it (the MCP draft tool's input
/// without its note).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct GenerateIn {
    pub(crate) textbook_id: String,
    pub(crate) node_ids: Vec<String>,
    pub(crate) template_key: String,
    pub(crate) days: Vec<String>,
    pub(crate) steps_enabled: Option<Vec<String>>,
    pub(crate) range: Option<GenRange>,
    pub(crate) answer_mode: Option<String>,
    pub(crate) grading_mode: Option<String>,
    pub(crate) start_date: Option<String>,
    pub(crate) category: Option<String>,
}

/// One `assignments`/`generate` draft (moved from `commands::mcp` in S323; shared by connected
/// apps and the catch-up plan): exactly the `assignment.generateCommit` request, checked as that
/// command checks it (the textbook, its course, the template preview, days and start date).
/// `meta` carries the preview (each assignment's section, title and item count) and the book's
/// title, for the inbox.
pub(crate) async fn assignments_generate(ctx: &Ctx, r: GenerateIn) -> CoreResult<Proposal> {
    let actor = ctx.actor()?;
    let tb = hearth_core::books::textbooks::get(ctx.pool(), actor, &r.textbook_id).await?;
    if tb.row.course_id.is_none() {
        return Err(CoreError::invalid("textbookId", "Link this textbook to a course first"));
    }
    for d in &r.days {
        hearth_core::time::parse_weekday_code(d)?;
    }
    if let Some(d) = &r.start_date {
        hearth_core::time::parse_date(d).map_err(|_| CoreError::invalid("startDate", "Use a date like 2026-11-09"))?;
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
    let preview = hearth_core::templates::generate::preview(ctx.pool(), actor, &req).await?;
    let data = compact(json!({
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
        .map(|d| json!({ "structureNodeId": d.structure_node_id, "title": d.title, "itemCount": d.items.len() }))
        .collect();
    let meta = json!({ "preview": items, "book": tb.book.title });
    Ok(Proposal { target_type: "assignments", target_id: None, op: "generate", data, meta })
}

// ---- Lessons (moved from `commands::mcp` in S325; shared by connected apps and the unit study) ----

/// One lesson a plan proposes: the `lesson.create` request.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PlanLessonIn {
    pub(crate) unit_id: String,
    pub(crate) title: String,
    pub(crate) student_id: Option<String>,
    pub(crate) objectives: Option<String>,
    pub(crate) est_minutes: Option<i64>,
}

/// One `lessons`/`create` draft, checked now as `lesson.create` will check it when the guardian
/// accepts: the household's own unit (in `course_id` when the plan names a course), the
/// household's own student, a title, and minutes above zero. `meta` is the inbox's (a group, a
/// summary).
pub(crate) async fn plan_lesson(
    ctx: &Ctx,
    course_id: Option<&str>,
    l: PlanLessonIn,
    meta: Value,
) -> CoreResult<Proposal> {
    let actor = ctx.actor()?;
    let unit = hearth_core::lessons::get_unit(ctx.pool(), &actor.household_id, &l.unit_id)
        .await
        .map_err(|_| CoreError::invalid("unitId", "Unknown unit"))?;
    if course_id.is_some_and(|c| c != unit.course_id) {
        return Err(CoreError::invalid("unitId", "That unit is in another course"));
    }
    if let Some(sid) = &l.student_id {
        hearth_core::students::get_in(ctx.pool(), actor, sid).await?;
    }
    if l.est_minutes.is_some_and(|m| m <= 0) {
        return Err(CoreError::invalid("estMinutes", "Minutes must be more than zero"));
    }
    let data = compact(json!({
        "unitId": unit.id,
        "title": required_text("title", &l.title)?,
        "studentId": l.student_id,
        "objectives": l.objectives,
        "estMinutes": l.est_minutes,
    }));
    Ok(Proposal { target_type: "lessons", target_id: None, op: "create", data, meta })
}

// ---- Schedule changes (moved from `commands::mcp` in S319; shared by connected apps and features) ----

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub(crate) enum Change {
    Add(AddBlock),
    Move(MoveBlock),
    Update(UpdateBlock),
}

/// A new block. No repeat rule, source or rhythm key: an app can't add a program date or a series
/// (Critique A3).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct AddBlock {
    pub(crate) title: String,
    pub(crate) category_id: String,
    pub(crate) start_at: String,
    pub(crate) duration_min: i64,
    #[serde(default)]
    pub(crate) student_ids: Vec<String>,
    #[serde(default)]
    pub(crate) together: bool,
    pub(crate) lesson_id: Option<String>,
    pub(crate) assignment_id: Option<String>,
    #[serde(default)]
    pub(crate) pinned: bool,
    pub(crate) notes: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct MoveBlock {
    pub(crate) block_id: String,
    pub(crate) occurrence_start: String,
    pub(crate) new_start: String,
    pub(crate) new_duration_min: Option<i64>,
    pub(crate) scope: Option<MoveScope>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct UpdateBlock {
    pub(crate) block_id: String,
    pub(crate) patch: BlockPatchIn,
}

/// The fields an app may change on a block: never its id, repeat rule or source.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct BlockPatchIn {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) category_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) start_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) duration_min: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) student_ids: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) together: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) lesson_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) assignment_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) pinned: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) notes: Option<String>,
}

/// A block an app may change: the household's own, not a program window's tentative date (those
/// come only from the signed program feed), an imported calendar event or a pack's overlay date.
pub(crate) async fn changeable_block(ctx: &Ctx, hid: &str, id: &str) -> CoreResult<Block> {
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
pub(crate) async fn check_links(
    ctx: &Ctx,
    hid: &str,
    lesson: Option<&str>,
    assignment: Option<&str>,
) -> CoreResult<()> {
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
pub(crate) fn instant(field: &str, s: &str) -> CoreResult<hearth_core::time::UtcTime> {
    let full = match s.strip_suffix('Z') {
        Some(hm) if hm.len() == 16 => format!("{hm}:00Z"),
        _ => s.to_string(),
    };
    parse_iso(&full).map_err(|_| CoreError::invalid(field, "Use a UTC time like 2026-11-10T15:00:00Z"))
}

/// What a block looked like before the change, for the inbox's before → after line.
pub(crate) fn before(title: &str, start: &str, duration_min: i64, student_ids: &[String], together: bool) -> Value {
    let end = parse_iso(start).map(|s| format_iso(s + Duration::minutes(duration_min))).ok();
    json!({ "title": title, "start": start, "end": end, "studentIds": student_ids, "together": together })
}

/// Check one schedule change against live data, as the command that applies it will, and build its
/// draft (`schedule` create, update or move; `meta.before` for the inbox's before → after line).
/// Used by the connected-app tool `hearth_draft_schedule_change` and by AI features (S319 on).
pub(crate) async fn schedule_change(ctx: &Ctx, hid: &str, change: Change) -> CoreResult<Proposal> {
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
            let data = compact(json!({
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
            Ok(Proposal { target_type: "schedule", target_id: None, op: "create", data, meta: json!({}) })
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
            let meta = json!({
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
            let data = compact(json!({
                "blockId": cur.row.id,
                "occurrenceStart": format_iso(occ),
                "newStart": format_iso(to),
                "newDuration": m.new_duration_min,
                "scope": scope,
            }));
            let meta = json!({
                "before": before(&o.title, &o.start, o.duration_min, &o.student_ids, o.together),
                "recurring": o.recurring,
            });
            Ok(Proposal { target_type: "schedule", target_id: Some(cur.row.id), op: "move", data, meta })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An assignment draft is checked as `assignment.create` checks it, before anything is stored,
    /// and accepting it applies exactly its data.
    #[tokio::test]
    async fn assignment_create_checks_as_the_command_does() {
        let k = crate::testkit::Kit::new().await;
        let ctx = Ctx::new(k.app.clone(), Some(k.guardian.clone()), None);
        let data = json!({ "courseId": k.course, "studentId": k.eli, "title": "Review: 1.1",
                           "steps": [{ "id": "do", "label": "Three problems from memory." }],
                           "answerMode": "checkoff", "gradingMode": "parent", "dueDate": "2026-11-16",
                           "pointsPossible": null });
        let p = assignment_create(&ctx, data, json!({ "section": { "label": "1.1" } })).await.unwrap();
        assert_eq!((p.target_type, p.op, p.target_id.clone()), ("assignments", "create", None));
        assert!(p.data.get("pointsPossible").is_none(), "nulls are dropped: {}", p.data);
        let bad = |f: &str, v: Value| {
            let mut d = p.data.clone();
            d[f] = v;
            d
        };
        for (d, field) in [
            (bad("gradingMode", json!("ai")), "gradingMode"),
            (bad("title", json!(" ")), "title"),
            (bad("dueDate", json!("next week")), "date"),
        ] {
            let e = assignment_create(&ctx, d, json!({})).await.unwrap_err();
            assert!(matches!(&e, CoreError::Invalid { field: f, .. } if f == field), "{e:?}");
        }
        let b = crate::isolation::other_household(&k).await;
        let bctx = Ctx::new(k.app.clone(), Some(b.guardian.clone()), None);
        let e = assignment_create(&bctx, p.data.clone(), json!({})).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "another household's course: {e:?}");
        let e = assignment_create(&ctx, json!({ "title": "No course" }), json!({})).await.unwrap_err();
        assert!(matches!(e, CoreError::Internal(_)), "a proposer bug, not the guardian's: {e:?}");
        let before = hearth_core::assignments::list(&k.app.pool, &k.guardian.household_id, &Default::default())
            .await
            .unwrap()
            .len();
        let made = k.guardian("assignment.create", p.data.clone()).await.unwrap();
        assert_eq!((made["title"].as_str(), made["gradingMode"].as_str()), (Some("Review: 1.1"), Some("parent")));
        assert_eq!(made["structureNodeId"], Value::Null);
        let after = hearth_core::assignments::list(&k.app.pool, &k.guardian.household_id, &Default::default())
            .await
            .unwrap()
            .len();
        assert_eq!(after, before + 1);
    }

    #[test]
    fn a_document_takes_extra_fields_and_overrides() {
        let p = Proposal::document(
            "syllabus",
            "Math 5",
            "Week 1…",
            json!({ "courseId": "c1", "title": "Math 5 syllabus" }),
        );
        assert_eq!((p.target_type, p.op, p.target_id.clone()), ("documents", "create", None));
        assert_eq!(
            p.data,
            json!({ "kind": "syllabus", "title": "Math 5 syllabus", "body": "Week 1…", "courseId": "c1" })
        );
        assert_eq!(
            Proposal::document("k", "t", "b", Value::Null).data,
            json!({ "kind": "k", "title": "t", "body": "b" })
        );
    }
}
