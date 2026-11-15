//! Student helpers (AI_INTEGRATION §5.7, IDEA_ADDENDUM 14, ADR-149): the hint tutor, the writing
//! coach and, from S352, word help, the practice quiz and dictation.
//!
//! - **Off per student by default.** A helper needs the household switch and the student's own
//!   (`ai_student_setting`); younger-student mode gets voice and read-aloud only.
//! - **One gate** ([`gate::check`]) runs before anything is stored or sent: who asks, whose work,
//!   the switches, a model that can answer, where the guardian turned helpers off, no helper on a
//!   test or during an assessment, work not yet turned in, the right kind of work, and the day's
//!   limits. Every refusal after the scope check is written to the AI log; nothing is stored.
//! - **Every conversation is kept** ([`session`]): one session per student, work, helper and
//!   household day, with what the student saw (`transcript_json`) and, for the guardian only, the
//!   originals Hearth withheld (`withheld_json`).
//! - **The hint tutor (S350, ADR-150)** gives one short hint at a time about one problem. The
//!   guardian's answer for that problem steers the model privately; code checks every reply
//!   ([`check::hint`]) and shows Hearth's own safe hint ([`safe::hint`]) in place of one that gives
//!   the answer away, judges a guess, works the problem, runs long, can't be read or names someone.
//!   The original is kept for the guardian only, and the AI log row says why it was withheld.
//! - **The writing coach (S351, ADR-151)** reads the student's last saved draft and only asks
//!   questions about it. Code checks every reply ([`check::coach`]) and shows one of Hearth's own
//!   questions ([`safe::question`]) in place of one that rewrites more than one of her sentences,
//!   can't be read, tells instead of asking, runs long, names someone or reveals one of her open
//!   answer keys ([`keys::reveals_any`], in code only: the coach's prompt never gets a key). It
//!   never counts as a hint.
//! - **Word help, the practice quiz and dictation (S352, ADR-152)** live in `hearth-api`'s
//!   `student_ai`; they go through this gate and these sessions, and every student-visible model
//!   text they show passes [`keys::reveals_any`] against the student's open answer keys.
//! - **Students only, own work; never MCP.** Guardians read conversations; co-teachers don't.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ai::DataClass;
use crate::ai::features::{FeatureRef, FeatureSpec, lookup};
use crate::ai::gateway::{AiCall, AiResult, Gateway, OutputSpec, PromptInput};
use crate::ai::ledger;
use crate::ai::policy::Requester;
use crate::assignments;
use crate::auth::Actor;
use crate::db::Pool;
use crate::time::UtcTime;
use crate::{CoreError, CoreResult};

pub mod check;
pub(crate) mod context;
pub mod gate;
pub mod keys;
pub mod limits;
pub mod safe;
pub mod session;

#[cfg(test)]
mod check_tests;
#[cfg(test)]
mod tests;

/// The S122 compare (by exact value, else normalized text), for answers to a helper's own questions.
pub use crate::answers::normalize::matches as same_answer;
pub use keys::{OpenKeys, open_keys, reveals_any};
pub use session::{
    GuardianSession, GuardianTurn, ListFilter, SessionRow, SessionSummary, Source, StudentSession, StudentTurn, Turn,
    Who, Withheld,
};

/// Minutes a day when the guardian set none (the mockup's note).
pub const DEFAULT_DAILY_MINUTES: i64 = 20;
/// Hints per problem when the guardian set none (the mockup's note).
pub const DEFAULT_HINTS_PER_PROBLEM: i64 = 3;
pub const MAX_HINTS_PER_PROBLEM: i64 = 10;
/// A pause longer than this counts as this long toward the day's minutes.
pub const GAP_SECONDS: i64 = 300;
/// How long a student waits on one reply.
pub const ASK_DEADLINE: Duration = Duration::from_secs(60);
/// A busy lock older than this is stale.
pub const BUSY_SECONDS: i64 = 120;
pub const MAX_MESSAGE_CHARS: usize = 1000;
/// Student turns in one session; the next ask starts a new session.
pub const MAX_STUDENT_TURNS: usize = 30;
/// An assessment response this recent means the student is taking an assessment now.
pub const ASSESSMENT_WINDOW_MINUTES: i64 = 30;
/// Earlier turns about the same problem sent with a new message.
pub const CONTEXT_TURNS: usize = 8;
/// A hint longer than this many sentences is withheld.
pub const MAX_REPLY_SENTENCES: usize = 3;
/// Fewest words in a draft before the writing coach asks about it.
pub const COACH_MIN_WORDS: usize = 15;
/// The longest draft the writing coach reads at once, in characters (its input schema's length).
pub const COACH_MAX_DRAFT_CHARS: usize = 12_000;
/// The student's turn when she asks the coach without a message.
pub const COACH_ASKED: &str = "(Asked about my draft)";

/// The two helpers that answer through `tutor.ask`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Helper {
    HintTutor,
    WritingCoach,
}

impl Helper {
    pub fn key(self) -> &'static str {
        match self {
            Helper::HintTutor => "hint_tutor",
            Helper::WritingCoach => "writing_coach",
        }
    }

    pub fn parse(s: &str) -> CoreResult<Helper> {
        match s {
            "hint_tutor" => Ok(Helper::HintTutor),
            "writing_coach" => Ok(Helper::WritingCoach),
            _ => Err(CoreError::invalid("feature", "Not a student helper")),
        }
    }

    pub fn spec(self) -> &'static FeatureSpec {
        lookup(self.key()).expect("student helpers are registered")
    }
}

/// A helper the assignment page can offer. `on` false says why it is off here (`why`: `test`,
/// `assessment`, `turnedIn`, `offHere` or `limit`). Never holds the key.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    pub on: bool,
    pub why: Option<&'static str>,
    /// Minutes left today for this helper.
    pub minutes_left: i64,
}

/// One problem the hint tutor can help with, and the hints left for it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HintItem {
    pub item_id: String,
    pub label: String,
    /// The guardian has an answer for this problem; without one the tutor can't help with it.
    pub has_key: bool,
    pub hints_left: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HintOffer {
    #[serde(flatten)]
    pub offer: Offer,
    pub hints_per_problem: i64,
    pub items: Vec<HintItem>,
}

/// What `tutor.status` shows on an assignment. A helper that is off for the student, isn't set
/// up, or doesn't fit this kind of work is `None`: the student sees nothing for it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub hint_tutor: Option<HintOffer>,
    pub writing_coach: Option<Offer>,
    /// Today's open sessions on this work.
    pub sessions: Vec<StudentSession>,
}

/// A student's own assignment, or an error: an adult is Forbidden, another household's work is
/// NotFound and a sibling's Forbidden.
async fn own_assignment(pool: &Pool, actor: &Actor, assignment_id: &str) -> CoreResult<assignments::Assignment> {
    if !actor.is_student() {
        return Err(CoreError::forbidden("The helper is for students"));
    }
    let a = assignments::get(pool, &actor.household_id, assignment_id).await?;
    actor.require_student_scope(&a.row.student_id)?;
    Ok(a)
}

/// The helpers on an assignment page (students, own work). Computes the gate without logging.
pub async fn status(pool: &Pool, gw: &Gateway, actor: &Actor, assignment_id: &str, now: UtcTime) -> CoreResult<Status> {
    let a = own_assignment(pool, actor, assignment_id).await?;
    let offer = |r: Result<gate::Gate, gate::Refusal>, minutes_left: i64| -> Option<Offer> {
        match r {
            Ok(_) => Some(Offer { on: true, why: None, minutes_left }),
            Err(r) => r.why().map(|why| Offer { on: false, why: Some(why), minutes_left }),
        }
    };
    let student = &a.row.student_id;
    let hint_minutes = limits::minutes_left(pool, student, Helper::HintTutor.key(), now).await?.unwrap_or(0);
    let hint = gate::evaluate(pool, gw, actor, Helper::HintTutor.key(), gate::Target::Assignment(&a), now).await?;
    let hint_tutor = match offer(hint, hint_minutes) {
        Some(offer) => {
            let l = limits::limits(pool, student, Helper::HintTutor.key()).await?;
            let keyed = context::keyed(pool, &a).await?;
            let mut items = vec![];
            for it in &a.items {
                let shown = limits::hints_shown(pool, student, &a.row.id, &it.label).await?;
                items.push(HintItem {
                    item_id: it.id.clone(),
                    label: it.label.clone(),
                    has_key: keyed.contains(&it.label),
                    hints_left: (l.hints_per_problem - shown).max(0),
                });
            }
            Some(HintOffer { offer, hints_per_problem: l.hints_per_problem, items })
        }
        None => None,
    };
    let coach_minutes = limits::minutes_left(pool, student, Helper::WritingCoach.key(), now).await?.unwrap_or(0);
    let coach = gate::evaluate(pool, gw, actor, Helper::WritingCoach.key(), gate::Target::Assignment(&a), now).await?;
    let writing_coach = offer(coach, coach_minutes);
    let sessions = session::open_for(pool, student, &a.row.id, now).await?;
    let mut views = vec![];
    for s in &sessions {
        views.push(session::student_view(pool, s, now).await?);
    }
    Ok(Status { hint_tutor, writing_coach, sessions: views })
}

/// `tutor.ask`: a student's message to a helper about her own work.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AskInput {
    pub assignment_id: String,
    pub feature: String,
    #[serde(default)]
    pub item_id: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
}

/// Ask a helper. The gate runs first and logs any refusal; a refused ask stores nothing and the
/// student's message is dropped. Then the hint tutor or the writing coach answers.
pub async fn ask(
    pool: &Pool,
    gw: &Gateway,
    actor: &Actor,
    input: AskInput,
    now: UtcTime,
) -> CoreResult<StudentSession> {
    if !actor.is_student() {
        return Err(CoreError::forbidden("The helper is for students"));
    }
    let a = assignments::get(pool, &actor.household_id, &input.assignment_id).await?;
    let helper = Helper::parse(&input.feature)?;
    // The gate checks whose work it is, and logs a sibling's attempt.
    let g = match gate::check(pool, gw, actor, helper.key(), gate::Target::Assignment(&a), now).await? {
        Ok(g) => g,
        Err(r) => return Err(CoreError::Unavailable(r.message())),
    };
    let message = input.message.as_deref().unwrap_or("").trim().to_string();
    match helper {
        Helper::HintTutor => {
            if message.is_empty() || message.chars().count() > MAX_MESSAGE_CHARS {
                return Err(CoreError::invalid("message", "Tell the helper what you tried"));
            }
            let Some(item_id) = input.item_id.as_deref() else {
                return Err(CoreError::invalid("itemId", "Choose the problem you want a hint for"));
            };
            ask_hint(pool, gw, actor, &a, &g, item_id, &message, now).await
        }
        Helper::WritingCoach => {
            if message.chars().count() > MAX_MESSAGE_CHARS {
                return Err(CoreError::invalid("message", "That message is too long for the coach"));
            }
            if input.item_id.is_some() {
                return Err(CoreError::invalid("itemId", "The writing coach reads the whole draft, not one problem"));
            }
            ask_coach(pool, gw, actor, &a, &g, &message, now).await
        }
    }
}

/// Log a refusal and give the student its words.
async fn refuse(gw: &Gateway, actor: &Actor, key: &str, r: gate::Refusal) -> CoreResult<StudentSession> {
    gate::log(gw, actor, key, &r).await?;
    Err(CoreError::Unavailable(r.message()))
}

/// The hint tutor: one hint about one problem.
///
/// 1. The problem (in the assignment, with a key and hints left), before anything is stored.
/// 2. Today's session, locked while the model answers; the cap and the day's minutes are checked
///    again under the lock, so two asks at once can't both pass.
/// 3. The model, through the gateway: the student as the requester, D2, her own id as the only
///    subject, no probe, the key only inside the prompt.
/// 4. The checker: a blocked reply is replaced with a safe hint and kept for the guardian, and its
///    log row says why. Any failure becomes Hearth's "can't answer right now" turn, never the error.
/// 5. The two turns, what was withheld and the hint shown, in one transaction.
#[allow(clippy::too_many_arguments)]
async fn ask_hint(
    pool: &Pool,
    gw: &Gateway,
    actor: &Actor,
    a: &assignments::Assignment,
    g: &gate::Gate,
    item_id: &str,
    message: &str,
    now: UtcTime,
) -> CoreResult<StudentSession> {
    let key = Helper::HintTutor.key();
    let p = match context::problem(pool, a, item_id, &g.student_id, g.limits.hints_per_problem).await? {
        Ok(p) => p,
        Err(r) => return refuse(gw, actor, key, r).await,
    };
    let row = session::open_today(pool, &g.student_id, key, Some(&a.row.id), now).await?;
    session::lock(pool, &row.id, now).await?;
    let out = answer_hint(pool, gw, actor, a, g, &p, &row.id, message, now).await;
    session::unlock(pool, &row.id).await?;
    out
}

#[allow(clippy::too_many_arguments)]
async fn answer_hint(
    pool: &Pool,
    gw: &Gateway,
    actor: &Actor,
    a: &assignments::Assignment,
    g: &gate::Gate,
    p: &context::Problem,
    session_id: &str,
    message: &str,
    now: UtcTime,
) -> CoreResult<StudentSession> {
    let key = Helper::HintTutor.key();
    let cap = g.limits.hints_per_problem;
    // Again under the lock.
    if limits::hints_shown(pool, &g.student_id, &a.row.id, &p.item.label).await? >= cap {
        return refuse(gw, actor, key, gate::Refusal::HintCap { label: p.item.label.clone(), cap }).await;
    }
    if limits::seconds_used(pool, &g.student_id, key, g.today).await? >= g.limits.daily_minutes * 60 {
        return refuse(gw, actor, key, gate::Refusal::Minutes { minutes: g.limits.daily_minutes }).await;
    }
    let row = session::get(pool, &actor.household_id, session_id).await?;
    let hi = context::hint_input(pool, a, p, g.submission.as_ref(), &row, &g.student_id, cap, message).await?;
    let (result, reply_at) = call_model(gw, actor, Helper::HintTutor, &g.student_id, hi.input, now).await;
    let n = row.next_n();
    let mut asked = Turn::new(n, Who::Student, message, now);
    asked.item_id = Some(p.item.id.clone());
    asked.item_label = Some(p.item.label.clone());
    let mut answered = Turn::new(n + 1, Who::Helper, "", reply_at);
    answered.item_id = asked.item_id.clone();
    answered.item_label = asked.item_label.clone();
    answered.source = Some(Source::Hearth);
    let mut withheld = vec![];
    let mut shown = None;
    match (&result, reply_of(&result)) {
        (Ok(res), Some(reply)) => {
            let saw = check::Asked { message, saved: hi.saved.as_deref(), earlier: &hi.earlier };
            let block = check::hint(&reply, &p.key, &saw).or_else(|| check::names(&reply, &res.provenance.warnings));
            match block {
                None => {
                    answered.text = reply;
                    answered.source = Some(Source::Model);
                }
                Some(b) => {
                    answered.text = safe::hint(hi.hint_number, &p.key).to_string();
                    answered.flag = Some(b.code().to_string());
                    withheld.push(Withheld { n: n + 1, reason: b.code().to_string(), text: reply, data: None });
                    if let Some(id) = &res.log_id {
                        ledger::set_outcome(pool, &actor.household_id, id, b.outcome()).await?;
                    }
                }
            }
            shown = Some(session::HintShown {
                assignment_id: &a.row.id,
                problem_label: &p.item.label,
                item_id: &p.item.id,
                replaced: block.is_some(),
            });
        }
        (r, _) => unavailable(gw, actor, key, r, &mut answered).await?,
    }
    let row = session::append_with(pool, &row, &[asked, answered], &withheld, shown.as_ref(), reply_at).await?;
    session::student_view(pool, &row, reply_at).await
}

/// One model call for a helper: the student as the requester, D2, her own id as the only subject,
/// no probe, a short deadline, never streamed or cached, names restored in the reply. Also when
/// the reply came, on the clock the ask was made with.
async fn call_model(
    gw: &Gateway,
    actor: &Actor,
    helper: Helper,
    student_id: &str,
    input: Value,
    now: UtcTime,
) -> (CoreResult<AiResult>, UtcTime) {
    let started = Instant::now();
    let call = AiCall {
        requester: Requester::User(actor.clone()),
        feature: FeatureRef::Spec(helper.spec()),
        class: DataClass::D2,
        subjects: vec![student_id.to_string()],
        prompt: PromptInput::Template { feature: helper.key().into(), input, images: vec![], turns: vec![] },
        output: OutputSpec::Text,
        tools: vec![],
        max_tokens: 0,
        deadline: Some(started + ASK_DEADLINE),
        allow_probe: false,
        stream: false,
        restore: true,
    };
    let result = gw.call(call, None).await;
    (result, now + chrono::Duration::from_std(started.elapsed()).unwrap_or_default())
}

/// The model's `reply`, when it answered with one.
fn reply_of(result: &CoreResult<AiResult>) -> Option<String> {
    result.as_ref().ok().and_then(|r| r.output.get("reply").and_then(Value::as_str)).map(str::to_string)
}

/// Refused, failed or unusable: Hearth's "can't answer right now" turn. The reason is in the AI
/// log already, except an input the template refused, which is logged here. Its message could
/// quote the key or the draft, so the student never sees any error.
async fn unavailable(
    gw: &Gateway,
    actor: &Actor,
    key: &str,
    result: &CoreResult<AiResult>,
    answered: &mut Turn,
) -> CoreResult<()> {
    if let Err(CoreError::Invalid { .. }) = result {
        gate::log_outcome(gw, actor, key, "invalid_input").await?;
    }
    answered.text = safe::UNAVAILABLE.to_string();
    answered.flag = Some("unavailable".into());
    Ok(())
}

/// The writing coach: questions about the student's last saved draft.
///
/// 1. The draft (typed work, saved, 15 words to 12,000 characters), before anything is stored;
///    a refusal is logged.
/// 2. Today's session, locked while the model answers; the day's minutes again under the lock.
/// 3. The model, through the gateway, as for the hint tutor (no key goes into the coach's prompt).
/// 4. The checker: a reply that reveals one of the student's open answer keys (screened here, in
///    code), a rewrite, a statement, a long reply or a name is replaced with one of Hearth's
///    questions and kept for the guardian; the log row says why. No hint is counted.
async fn ask_coach(
    pool: &Pool,
    gw: &Gateway,
    actor: &Actor,
    a: &assignments::Assignment,
    g: &gate::Gate,
    message: &str,
    now: UtcTime,
) -> CoreResult<StudentSession> {
    let key = Helper::WritingCoach.key();
    let draft = match context::coach_draft(g.submission.as_ref()) {
        Ok(d) => d,
        Err(r) => return refuse(gw, actor, key, r).await,
    };
    let row = session::open_today(pool, &g.student_id, key, Some(&a.row.id), now).await?;
    session::lock(pool, &row.id, now).await?;
    let out = answer_coach(pool, gw, actor, a, g, &draft, &row.id, message, now).await;
    session::unlock(pool, &row.id).await?;
    out
}

#[allow(clippy::too_many_arguments)]
async fn answer_coach(
    pool: &Pool,
    gw: &Gateway,
    actor: &Actor,
    a: &assignments::Assignment,
    g: &gate::Gate,
    draft: &str,
    session_id: &str,
    message: &str,
    now: UtcTime,
) -> CoreResult<StudentSession> {
    let key = Helper::WritingCoach.key();
    // Again under the lock.
    if limits::seconds_used(pool, &g.student_id, key, g.today).await? >= g.limits.daily_minutes * 60 {
        return refuse(gw, actor, key, gate::Refusal::Minutes { minutes: g.limits.daily_minutes }).await;
    }
    let row = session::get(pool, &actor.household_id, session_id).await?;
    let input = context::coach_input(pool, a, &row, &g.student_id, draft, message).await?;
    let (result, reply_at) = call_model(gw, actor, Helper::WritingCoach, &g.student_id, input, now).await;
    let n = row.next_n();
    let ask_number = row.student_turns() as i64 + 1;
    let asked = Turn::new(n, Who::Student, if message.is_empty() { COACH_ASKED } else { message }, now);
    let mut answered = Turn::new(n + 1, Who::Helper, "", reply_at);
    answered.source = Some(Source::Hearth);
    let mut withheld = vec![];
    match (&result, reply_of(&result)) {
        (Ok(res), Some(reply)) => {
            // The open keys stay in memory for this check; the prompt above never carried one.
            let open = keys::open_keys(pool, &g.student_id).await?;
            let block = if keys::reveals_any(&reply, &open) {
                Some(check::Block::Answer)
            } else {
                check::coach(&reply, draft).or_else(|| check::names(&reply, &res.provenance.warnings))
            };
            match block {
                None => {
                    answered.text = reply;
                    answered.source = Some(Source::Model);
                }
                Some(b) => {
                    answered.text = safe::question(ask_number, draft).to_string();
                    answered.flag = Some(b.code().to_string());
                    withheld.push(Withheld { n: n + 1, reason: b.code().to_string(), text: reply, data: None });
                    if let Some(id) = &res.log_id {
                        ledger::set_outcome(pool, &actor.household_id, id, b.outcome()).await?;
                    }
                }
            }
        }
        (r, _) => unavailable(gw, actor, key, r, &mut answered).await?,
    }
    let row = session::append(pool, &row, &[asked, answered], &withheld, reply_at).await?;
    session::student_view(pool, &row, reply_at).await
}

/// `tutor.end`: the student is done with a session (own session; ending twice is fine). A
/// sibling's attempt is Forbidden and logged.
pub async fn end(
    pool: &Pool,
    gw: &Gateway,
    actor: &Actor,
    session_id: &str,
    now: UtcTime,
) -> CoreResult<StudentSession> {
    if !actor.is_student() {
        return Err(CoreError::forbidden("The helper is for students"));
    }
    let row = session::get(pool, &actor.household_id, session_id).await?;
    gate::own_session(gw, actor, &row).await?;
    let row = if row.ended_at.is_none() { session::end(pool, &row, now).await? } else { row };
    session::student_view(pool, &row, now).await
}

/// `tutor.session`: the guardian reads any session of the household, with what Hearth withheld;
/// a student reads only her own, as she saw it. Co-teachers don't read conversations.
pub async fn read(pool: &Pool, actor: &Actor, id: &str, now: UtcTime) -> CoreResult<Value> {
    let row = session::get(pool, &actor.household_id, id).await?;
    if actor.is_guardian() {
        let v = session::guardian_view(pool, &actor.household_id, &row).await?;
        return serde_json::to_value(v).map_err(CoreError::internal);
    }
    if !actor.is_student() {
        return Err(CoreError::forbidden("Conversations are for the guardian"));
    }
    actor.require_student_scope(&row.student_id)?;
    let v = session::student_view(pool, &row, now).await?;
    serde_json::to_value(v).map_err(CoreError::internal)
}

/// `tutor.sessions`: every helper conversation of the household (guardians), newest first.
pub async fn list(pool: &Pool, actor: &Actor, f: &ListFilter) -> CoreResult<Vec<SessionSummary>> {
    actor.require_guardian()?;
    session::list(pool, &actor.household_id, f).await
}
