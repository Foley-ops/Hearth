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
//! - **Students only, own work; never MCP.** Guardians read conversations; co-teachers don't.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ai::features::{FeatureSpec, lookup};
use crate::ai::gateway::Gateway;
use crate::assignments;
use crate::auth::Actor;
use crate::db::Pool;
use crate::time::UtcTime;
use crate::{CoreError, CoreResult};

pub mod gate;
pub mod limits;
pub mod session;

#[cfg(test)]
mod tests;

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
            let mut items = vec![];
            for it in &a.items {
                let shown = limits::hints_shown(pool, student, &a.row.id, &it.label).await?;
                items.push(HintItem {
                    item_id: it.id.clone(),
                    label: it.label.clone(),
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
/// student's message is dropped. The hint tutor (S350) and the writing coach (S351) answer after it.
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
    if let Err(r) = gate::check(pool, gw, actor, helper.key(), gate::Target::Assignment(&a), now).await? {
        return Err(CoreError::Unavailable(r.message()));
    }
    // No helper answers yet: the hint tutor ships in S350 and the writing coach in S351.
    let r = gate::Refusal::NotAvailable;
    gate::log(gw, actor, helper.key(), &r).await?;
    Err(CoreError::Unavailable(r.message()))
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
