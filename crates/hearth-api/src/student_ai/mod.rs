//! Student helpers in the portal (AI_INTEGRATION §5.7, IDEA_ADDENDUM 14, ADR-149, ADR-152): word
//! help, the practice quiz and dictation, the student's natural voice (`commands/speech.rs`), and
//! what the portal shows of every helper (`helper.status`). The hint tutor and the writing coach
//! live in `hearth_core::tutor`; everything here uses its gate, its sessions and its key screen.
//!
//! - **One gate** ([`gate::check`]) before anything is stored or sent: a student, her own work,
//!   both switches, younger-student mode, something here that can answer, where helpers are off, no
//!   content helper on a test or during an assessment, and the day's counts. A refusal is logged and
//!   is `Unavailable` in the student's words; only role and scope are `Forbidden`.
//! - **Synchronous, with a deadline.** Student features never stream; the portal shows "Thinking…".
//!   No probe is ever started for a student.
//! - **No drafts.** What a helper says goes to the student under "AI helper" and into the session
//!   for the guardian (`tutor_session`); nothing here writes `ai_draft`, a grade or an attempt.
//! - **The key stays private.** These helpers never read the answer key and never send one: the
//!   key screen ([`reveals_any`]) is the core's, against the student's open keys, and every
//!   student-visible model text passes it. A source scan keeps key reads out of this folder.
//! - **Never MCP.** The `helper.*` commands are registered with `r.add`.
//!
//! [`gate::check`]: hearth_core::tutor::gate::check
//! [`reveals_any`]: hearth_core::tutor::reveals_any

use hearth_core::ai::features::STUDENT_HELPERS;
use hearth_core::assignments;
use hearth_core::auth::Actor;
use hearth_core::time::UtcTime;
use hearth_core::tutor::gate::{self, Refusal, Target};
use hearth_core::tutor::limits;
use hearth_core::tutor::session::{self, SessionRow, Turn, Who};
use hearth_core::{CoreError, CoreResult};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::Ctx;

pub(crate) mod dictation;
pub(crate) mod practice_quiz;
pub(crate) mod word_help;

#[cfg(test)]
mod tests;

/// A helper's refusal in the student's words.
pub(crate) fn refused(r: &Refusal) -> CoreError {
    CoreError::Unavailable(r.message())
}

/// The caller must be a student (an adult on a student command is Forbidden, not logged).
pub(crate) fn student(ctx: &Ctx) -> CoreResult<Actor> {
    let actor = ctx.actor()?.clone();
    if !actor.is_student() || actor.student_id.is_none() {
        return Err(CoreError::forbidden("The helper is for students"));
    }
    Ok(actor)
}

/// An assignment of this household (another household's is NotFound); the gate checks it is the
/// student's own.
pub(crate) async fn assignment(
    ctx: &Ctx,
    actor: &Actor,
    id: Option<&str>,
) -> CoreResult<Option<assignments::Assignment>> {
    match id {
        Some(id) => Ok(Some(assignments::get(ctx.pool(), &actor.household_id, id).await?)),
        None => Ok(None),
    }
}

/// A session of this household that is the student's own (a sibling's is Forbidden and logged).
pub(crate) async fn own_session(ctx: &Ctx, actor: &Actor, id: &str) -> CoreResult<SessionRow> {
    let row = session::get(ctx.pool(), &actor.household_id, id).await?;
    gate::own_session(&ctx.app.ai, actor, &row).await?;
    Ok(row)
}

/// One helper as the portal shows it: `on`, or off here and why (`test`, `assessment`,
/// `turnedIn`, `offHere`, `limit`). A helper that is off for the student, isn't set up, or doesn't
/// fit this work isn't listed at all.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HelperEntry {
    pub key: &'static str,
    pub on: bool,
    pub why: Option<&'static str>,
    /// Minutes left today (hint tutor, writing coach, practice quiz).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minutes_left: Option<i64>,
    /// Uses left today (word help, dictation, practice quizzes).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left: Option<i64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HelperStatus {
    pub helpers: Vec<HelperEntry>,
    /// The student is taking an assessment now (content helpers are off).
    pub assessment: bool,
    /// With an assignment: its part of the book is one a practice quiz can be about (a titled
    /// chapter, section or lesson step).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quiz_ready: Option<bool>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StatusReq {
    #[serde(default)]
    pub assignment_id: Option<String>,
}

/// `helper.status {assignmentId?}`: the signed-in student's helpers, computed with the gate and
/// never logged. Nothing about the settings, a model, another student or a key.
pub async fn status(ctx: &Ctx, req: &StatusReq, now: UtcTime) -> CoreResult<HelperStatus> {
    let actor = student(ctx)?;
    let pool = ctx.pool();
    let gw = &ctx.app.ai;
    let a = assignment(ctx, &actor, req.assignment_id.as_deref()).await?;
    let own = actor.student_id.clone().unwrap_or_default();
    let mut helpers = vec![];
    for key in STUDENT_HELPERS {
        let target = a.as_ref().map(Target::Assignment).unwrap_or(Target::None);
        let r = gate::evaluate(pool, gw, &actor, key, target, now).await?;
        let (on, why) = match r {
            Ok(_) => (true, None),
            Err(r) => match r.why() {
                Some(why) => (false, Some(why)),
                None => continue,
            },
        };
        let minutes_left = limits::minutes_left(pool, &own, key, now).await?;
        let left = match limits::daily_count(key) {
            Some((cap, kind)) => Some((cap - limits::count_today(pool, &own, key, kind, now).await?).max(0)),
            None => None,
        };
        helpers.push(HelperEntry { key, on, why, minutes_left, left });
    }
    let quiz_ready = match &a {
        Some(a) => Some(gate::quiz_ready(pool, a).await?),
        None => None,
    };
    Ok(HelperStatus { helpers, assessment: limits::assessment_active(pool, &own, now).await?, quiz_ready })
}

/// The words a student turn records for "This looks wrong".
pub const FLAG_TEXT: &str = "This looks wrong";
/// The longest reason a student may add to a flag.
pub const FLAG_REASON_MAX: usize = 200;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FlagReq {
    pub session_id: String,
    /// The helper turn the student flags.
    pub turn: u32,
    #[serde(default)]
    pub reason: Option<String>,
}

/// `helper.flag`: the student's "This looks wrong" on a helper's turn, kept in the session for the
/// guardian. Her own session (a sibling's is Forbidden and logged); she must have at least one
/// helper on, though not necessarily this session's (flagging calls no model).
pub async fn flag(ctx: &Ctx, req: &FlagReq, now: UtcTime) -> CoreResult<serde_json::Value> {
    let actor = student(ctx)?;
    let pool = ctx.pool();
    let row = own_session(ctx, &actor, &req.session_id).await?;
    let own = actor.student_id.clone().unwrap_or_default();
    let mut any_on = false;
    for key in STUDENT_HELPERS {
        any_on |= hearth_core::ai::policy::load_setting(pool, &actor.household_id, key).await?.enabled
            && limits::limits(pool, &own, key).await?.enabled;
    }
    if !any_on {
        gate::log(&ctx.app.ai, &actor, &row.feature_key, &Refusal::StudentOff).await?;
        return Err(refused(&Refusal::StudentOff));
    }
    let reason = req.reason.as_deref().map(str::trim).filter(|r| !r.is_empty());
    if reason.is_some_and(|r| r.chars().count() > FLAG_REASON_MAX) {
        return Err(CoreError::invalid("reason", format!("Say it in at most {FLAG_REASON_MAX} characters")));
    }
    if !row.turns().iter().any(|t| t.n == req.turn && t.who == Who::Helper) {
        return Err(CoreError::invalid("turn", "That isn't one of the helper's answers"));
    }
    let mut t = Turn::new(row.next_n(), Who::Student, FLAG_TEXT, now);
    t.kind = Some("flag".into());
    t.data = Some(match reason {
        Some(r) => json!({ "turn": req.turn, "reason": r }),
        None => json!({ "turn": req.turn }),
    });
    session::append(pool, &row, &[t], &[], now).await?;
    Ok(json!({ "ok": true }))
}

/// Text a student sees from a model passes code checks that need no key: not empty, no link and no
/// placeholder name (the prompt sends no names, so a "Student A" would reach the child unrestored).
pub(crate) fn has_link(s: &str) -> bool {
    let l = s.to_lowercase();
    l.contains("http:") || l.contains("https:") || l.contains("www.") || l.contains("://")
}

/// Word count, as the prompts count words.
pub(crate) fn words(s: &str) -> usize {
    s.split_whitespace().count()
}

/// One model call for a student helper: the student as the requester, her own id as the only
/// subject, no probe, never streamed, names restored, with a deadline. The gateway checks the
/// policy again per candidate and writes the AI log row.
pub(crate) async fn call_model(
    ctx: &Ctx,
    actor: &Actor,
    key: &str,
    class: hearth_core::ai::DataClass,
    student_id: &str,
    input: serde_json::Value,
    deadline: std::time::Duration,
) -> CoreResult<hearth_core::ai::gateway::AiResult> {
    use hearth_core::ai::features::{FeatureRef, lookup};
    use hearth_core::ai::gateway::{AiCall, OutputSpec, PromptInput};
    use hearth_core::ai::policy::Requester;
    let spec = lookup(key).ok_or_else(|| CoreError::Internal(format!("{key} isn't registered")))?;
    let call = AiCall {
        requester: Requester::User(actor.clone()),
        feature: FeatureRef::Spec(spec),
        class,
        subjects: vec![student_id.to_string()],
        prompt: PromptInput::Template { feature: key.into(), input, images: vec![], turns: vec![] },
        output: OutputSpec::Text,
        tools: vec![],
        max_tokens: 0,
        deadline: Some(std::time::Instant::now() + deadline),
        allow_probe: false,
        stream: false,
        restore: true,
    };
    ctx.app.ai.call(call, None).await
}

/// Mark a blocked call's AI log row with why its answer was kept from the student.
pub(crate) async fn mark(
    ctx: &Ctx,
    actor: &Actor,
    res: &hearth_core::ai::gateway::AiResult,
    outcome: &str,
) -> CoreResult<()> {
    if let Some(id) = &res.log_id {
        hearth_core::ai::ledger::set_outcome(ctx.pool(), &actor.household_id, id, outcome).await?;
    }
    Ok(())
}

/// The clock a reply came on: the ask's `now` plus the time the call took.
pub(crate) fn after(now: UtcTime, started: std::time::Instant) -> UtcTime {
    now + chrono::Duration::from_std(started.elapsed()).unwrap_or_default()
}
