//! The one student gate (ADR-149), checked before anything is stored or sent. In order, the first
//! that applies wins:
//!
//! 1. the actor is a student (else Forbidden, not logged);
//! 2. the key is a student helper (else Invalid, not logged);
//! 3. the work is the student's own: another household's is NotFound (the caller's load), a
//!    sibling's Forbidden, logged `denied_not_own_work`;
//! 4. the household switch, then the student's switch;
//! 5. younger-student mode allows only `YOUNG_HELPERS`;
//! 6. the helper ships and a model here can answer the student (dictation: speech-to-text is ready);
//! 7. the guardian turned helpers off for this course or assignment;
//! 8. no content helper on a test or quiz, or while the student is taking an assessment;
//! 9. no helper that edits the work once it is turned in;
//! 10. the kind of work fits the helper;
//! 11. the day's limits.
//!
//! From step 3 on, [`check`] writes every refusal to the AI log (nothing was sent); [`evaluate`]
//! computes the same without logging, for status. A student sees the same words whichever switch
//! is off, so she learns nothing about the settings.
//!
//! The natural voice behind the Read-aloud switch (`word_help`, S352) has its own use
//! ([`check_read_aloud`]): steps 1–5 as for word help, then Kokoro ready in place of a chat model,
//! and nothing else. It changes the medium, not the content, so it stays on during an assessment,
//! and it counts nothing.

use chrono::NaiveDate;

use super::limits::{self, Limits};
use super::session::SessionRow;
use crate::ai::features::{ENGINE_ONLY, STUDENT_HELPERS, YOUNG_HELPERS, lookup};
use crate::ai::gateway::Gateway;
use crate::ai::policy::{self, Requester};
use crate::analytics::grades::{Kind, kind_of};
use crate::assignments::Assignment;
use crate::auth::Actor;
use crate::db::Pool;
use crate::submissions::Submission;
use crate::time::UtcTime;
use crate::{CoreError, CoreResult, assignments};

/// What a helper is used on.
#[derive(Debug, Clone, Copy)]
pub enum Target<'a> {
    /// An assignment the caller loaded for the actor's household (`assignments::get`).
    Assignment(&'a Assignment),
    /// A session the caller loaded for the actor's household (`session::get`); its assignment, if
    /// it has one, is checked like an assignment target.
    Session(&'a SessionRow),
    /// The portal itself (word help, dictation without an assignment).
    None,
}

/// Why a helper refused, before anything was sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    FeatureOff,
    StudentOff,
    Younger,
    NotAvailable,
    NoSpeech,
    HelperOff,
    TestOrQuiz,
    Assessment,
    TurnedIn,
    WrongKind,
    Minutes {
        minutes: i64,
    },
    DailyCount,
    /// The hint tutor's own (S350): every hint for this problem is used.
    HintCap {
        label: String,
        cap: i64,
    },
    /// The hint tutor's own (S350): the guardian has no answer for this problem.
    NoKey {
        label: String,
    },
    /// The writing coach's own (S351): the saved draft has too few words to ask about.
    DraftTooShort,
    /// The writing coach's own (S351): the saved draft is longer than the coach reads at once.
    DraftTooLong,
}

/// The words every switch refusal gives the student.
pub const NOT_ON: &str = "The helper isn't turned on for you.";

impl Refusal {
    /// `ai_call_log.outcome`.
    pub fn outcome(&self) -> &'static str {
        match self {
            Refusal::FeatureOff => "denied_feature_off",
            Refusal::StudentOff => "denied_student_off",
            Refusal::Younger => "denied_younger",
            Refusal::NotAvailable => "denied_not_available",
            Refusal::NoSpeech => "denied_no_speech",
            Refusal::HelperOff => "denied_helper_off",
            Refusal::TestOrQuiz | Refusal::Assessment => "denied_assessment",
            Refusal::TurnedIn => "denied_turned_in",
            Refusal::WrongKind => "denied_wrong_kind",
            Refusal::Minutes { .. } => "denied_daily_minutes",
            Refusal::DailyCount => "denied_daily_count",
            Refusal::HintCap { .. } => "denied_hint_cap",
            Refusal::NoKey { .. } => "denied_no_key",
            Refusal::DraftTooShort => "denied_draft_too_short",
            Refusal::DraftTooLong => "denied_draft_too_long",
        }
    }

    /// In the student's words. Nothing here names a setting or the household.
    pub fn message(&self) -> String {
        match self {
            Refusal::FeatureOff | Refusal::StudentOff | Refusal::Younger => NOT_ON.into(),
            Refusal::NotAvailable => "The helper isn't ready on this computer yet. Ask your parent.".into(),
            Refusal::NoSpeech => "Speech isn't ready on this computer yet. Ask your parent.".into(),
            Refusal::HelperOff => "Your parent turned the helper off for this work.".into(),
            Refusal::TestOrQuiz => "The helper is off for quizzes and tests.".into(),
            Refusal::Assessment => "The helper is off while you're taking an assessment.".into(),
            Refusal::TurnedIn => "This work is turned in.".into(),
            Refusal::WrongKind => "The helper doesn't work with this kind of assignment.".into(),
            Refusal::Minutes { minutes } => {
                format!("You've used your helper time for today ({minutes} minutes). Try again tomorrow.")
            }
            Refusal::DailyCount => "You've used this helper a lot today. Try again tomorrow.".into(),
            Refusal::HintCap { label, cap } => {
                let hints = if *cap == 1 { "hint".to_string() } else { format!("{cap} hints") };
                format!("You've used your {hints} for {label}. Try your best answer, or ask your parent.")
            }
            Refusal::NoKey { label } => {
                format!("The helper can't help with {label} yet. Ask your parent to add its answer.")
            }
            Refusal::DraftTooShort => "Write a little first, then ask the coach.".into(),
            Refusal::DraftTooLong => {
                "Your draft is longer than the coach can read at once. Ask your parent for help with it.".into()
            }
        }
    }

    /// Why a helper the student has is off here, for status (`test`, `assessment`, `turnedIn`,
    /// `offHere`, `limit`). `None` means the helper is not shown at all: it is off for the
    /// student, isn't set up, or doesn't fit this kind of work.
    pub fn why(&self) -> Option<&'static str> {
        match self {
            Refusal::TestOrQuiz => Some("test"),
            Refusal::Assessment => Some("assessment"),
            Refusal::TurnedIn => Some("turnedIn"),
            Refusal::HelperOff => Some("offHere"),
            Refusal::Minutes { .. } | Refusal::DailyCount | Refusal::HintCap { .. } => Some("limit"),
            Refusal::FeatureOff
            | Refusal::StudentOff
            | Refusal::Younger
            | Refusal::NotAvailable
            | Refusal::NoSpeech
            | Refusal::WrongKind
            | Refusal::NoKey { .. }
            | Refusal::DraftTooShort
            | Refusal::DraftTooLong => None,
        }
    }
}

/// What a helper may go on with once the gate passed.
#[derive(Debug, Clone)]
pub struct Gate {
    pub student_id: String,
    /// The household day the limits were counted on.
    pub today: NaiveDate,
    pub limits: Limits,
    /// Seconds used today (minute-capped helpers).
    pub seconds_used: i64,
    pub assignment: Option<Assignment>,
    /// The student's latest submission for the assignment, if any.
    pub submission: Option<Submission>,
}

/// Content helpers: off on tests and during an assessment. Dictation and read-aloud stay.
pub const CONTENT_HELPERS: &[&str] = &["hint_tutor", "writing_coach", "word_help", "practice_quiz"];
/// Helpers that work on the student's answers or writing: off once the work is turned in.
const EDITS_WORK: &[&str] = &["hint_tutor", "writing_coach", "dictation"];
/// Answer modes the hint tutor helps with (problems with answers).
pub const HINT_MODES: &[&str] = &["answer", "answer_photo", "photo"];

/// Write a refusal to the AI log: who, which helper, and why; nothing was sent.
pub async fn log(gw: &Gateway, actor: &Actor, key: &str, r: &Refusal) -> CoreResult<()> {
    record(gw, actor, key, r.outcome()).await
}

/// Write any outcome for a helper to the AI log (nothing was sent, or what was sent is logged
/// already), with the helper's class and the student as the actor.
pub async fn log_outcome(gw: &Gateway, actor: &Actor, key: &str, outcome: &str) -> CoreResult<()> {
    record(gw, actor, key, outcome).await
}

async fn record(gw: &Gateway, actor: &Actor, key: &str, outcome: &str) -> CoreResult<()> {
    let class = lookup(key).map(|s| s.class).unwrap_or(crate::ai::DataClass::D2);
    gw.record_refusal(&actor.household_id, Requester::User(actor.clone()).log_actor(), key, class, outcome).await
}

/// Steps 1 and 3 alone, on a session, for what a student may do with one whatever the switches
/// say now (`tutor.end`; S352's flag and quiz answer): a student, and her own session. A sibling's
/// is Forbidden and logged `denied_not_own_work`.
pub async fn own_session(gw: &Gateway, actor: &Actor, row: &SessionRow) -> CoreResult<()> {
    if !actor.is_student() {
        return Err(CoreError::forbidden("The helper is for students"));
    }
    if let Err(e) = actor.require_student_scope(&row.student_id) {
        record(gw, actor, &row.feature_key, "denied_not_own_work").await?;
        return Err(e);
    }
    Ok(())
}

/// What the student uses: a helper, or the natural voice behind the Read-aloud switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Use {
    Helper,
    ReadAloud,
}

/// The switch the natural voice is behind (the Students tab's "Read-aloud").
pub const READ_ALOUD_KEY: &str = "word_help";

/// The gate, with every refusal from the scope check on written to the AI log.
pub async fn check(
    pool: &Pool,
    gw: &Gateway,
    actor: &Actor,
    key: &str,
    target: Target<'_>,
    now: UtcTime,
) -> CoreResult<Result<Gate, Refusal>> {
    logged(pool, gw, actor, key, target, Use::Helper, now).await
}

/// The gate for the natural voice (Kokoro) a student reads with, logged like [`check`].
pub async fn check_read_aloud(
    pool: &Pool,
    gw: &Gateway,
    actor: &Actor,
    now: UtcTime,
) -> CoreResult<Result<Gate, Refusal>> {
    logged(pool, gw, actor, READ_ALOUD_KEY, Target::None, Use::ReadAloud, now).await
}

/// [`check_read_aloud`] without logging (`speech.available`).
pub async fn evaluate_read_aloud(
    pool: &Pool,
    gw: &Gateway,
    actor: &Actor,
    now: UtcTime,
) -> CoreResult<Result<Gate, Refusal>> {
    match run(pool, gw, actor, READ_ALOUD_KEY, Target::None, Use::ReadAloud, now).await {
        Err(Stop::Error(e) | Stop::Sibling(e)) => Err(e),
        Ok(r) => Ok(r),
    }
}

async fn logged(
    pool: &Pool,
    gw: &Gateway,
    actor: &Actor,
    key: &str,
    target: Target<'_>,
    using: Use,
    now: UtcTime,
) -> CoreResult<Result<Gate, Refusal>> {
    match run(pool, gw, actor, key, target, using, now).await {
        Err(Stop::Error(e)) => Err(e),
        Err(Stop::Sibling(e)) => {
            record(gw, actor, key, "denied_not_own_work").await?;
            Err(e)
        }
        Ok(Err(r)) => {
            log(gw, actor, key, &r).await?;
            Ok(Err(r))
        }
        Ok(Ok(g)) => Ok(Ok(g)),
    }
}

/// The same gate without logging (what status shows).
pub async fn evaluate(
    pool: &Pool,
    gw: &Gateway,
    actor: &Actor,
    key: &str,
    target: Target<'_>,
    now: UtcTime,
) -> CoreResult<Result<Gate, Refusal>> {
    match run(pool, gw, actor, key, target, Use::Helper, now).await {
        Err(Stop::Error(e) | Stop::Sibling(e)) => Err(e),
        Ok(r) => Ok(r),
    }
}

enum Stop {
    Error(CoreError),
    /// A sibling's work: Forbidden, and logged by `check`.
    Sibling(CoreError),
}

impl From<sqlx::Error> for Stop {
    fn from(e: sqlx::Error) -> Self {
        Stop::Error(e.into())
    }
}

impl From<CoreError> for Stop {
    fn from(e: CoreError) -> Self {
        Stop::Error(e)
    }
}

async fn run(
    pool: &Pool,
    gw: &Gateway,
    actor: &Actor,
    key: &str,
    target: Target<'_>,
    using: Use,
    now: UtcTime,
) -> Result<Result<Gate, Refusal>, Stop> {
    // 1–2. Who asks, and for what.
    if !actor.is_student() {
        return Err(CoreError::forbidden("The helper is for students").into());
    }
    let Some(spec) = lookup(key).filter(|s| STUDENT_HELPERS.contains(&s.key)) else {
        return Err(CoreError::invalid("feature", "Not a student helper").into());
    };
    let own = actor.student_id.clone().ok_or_else(|| CoreError::forbidden("The helper is for students"))?;
    // 3. Whose work.
    let assignment = match target {
        Target::Assignment(a) => Some(a.clone()),
        Target::Session(s) => {
            actor.require_student_scope(&s.student_id).map_err(Stop::Sibling)?;
            match &s.assignment_id {
                Some(id) => match assignments::get(pool, &actor.household_id, id).await {
                    Ok(a) => Some(a),
                    Err(CoreError::NotFound(_)) => None,
                    Err(e) => return Err(e.into()),
                },
                None => None,
            }
        }
        Target::None => None,
    };
    if let Some(a) = &assignment {
        actor.require_student_scope(&a.row.student_id).map_err(Stop::Sibling)?;
    }
    let h = &actor.household_id;
    // 4. Both switches.
    if !policy::load_setting(pool, h, key).await?.enabled {
        return Ok(Err(Refusal::FeatureOff));
    }
    let l = limits::limits(pool, &own, key).await?;
    if !l.enabled {
        return Ok(Err(Refusal::StudentOff));
    }
    // 5. Younger-student mode (also catches a helper turned on before the mode was).
    let younger: bool = sqlx::query_scalar("SELECT simplified_mode FROM student WHERE id=?")
        .bind(&own)
        .fetch_optional(pool)
        .await?
        .unwrap_or(false);
    if younger && !YOUNG_HELPERS.contains(&key) {
        return Ok(Err(Refusal::Younger));
    }
    // 6. Shipped, and something here can answer.
    if gw.prompt_tag(key).is_none() && !ENGINE_ONLY.contains(&key) {
        return Ok(Err(Refusal::NotAvailable));
    }
    if using == Use::ReadAloud {
        // Kokoro on this machine, not a chat model; nothing else applies to a voice.
        if gw.speech().tts_for(pool, h).await.is_none() {
            return Ok(Err(Refusal::NoSpeech));
        }
        let today = limits::student_day(pool, &own, now).await?;
        return Ok(Ok(Gate { student_id: own, today, limits: l, seconds_used: 0, assignment: None, submission: None }));
    }
    if key == "dictation" {
        if gw.speech().stt_for(pool, h).await.is_none() {
            return Ok(Err(Refusal::NoSpeech));
        }
    } else if !limits::servable(pool, gw, actor, spec, &own).await? {
        return Ok(Err(Refusal::NotAvailable));
    }
    let mut submission = None;
    if let Some(a) = &assignment {
        // 7. Off here.
        if limits::is_off(pool, h, &a.row.course_id, Some(&a.row.id)).await? {
            return Ok(Err(Refusal::HelperOff));
        }
        // 8. Tests and quizzes.
        if CONTENT_HELPERS.contains(&key) && kind_of(a.row.category.as_deref()) == Kind::Test {
            return Ok(Err(Refusal::TestOrQuiz));
        }
    }
    // 8. Taking an assessment now.
    if CONTENT_HELPERS.contains(&key) && limits::assessment_active(pool, &own, now).await? {
        return Ok(Err(Refusal::Assessment));
    }
    if let Some(a) = &assignment {
        // 9. Turned in. Read the latest submission; never create one here.
        submission = sqlx::query_as::<_, Submission>(
            "SELECT * FROM submission WHERE assignment_id=? ORDER BY created_at DESC LIMIT 1",
        )
        .bind(&a.row.id)
        .fetch_optional(pool)
        .await?;
        let turned_in = match &submission {
            Some(s) => !matches!(s.status.as_str(), "draft" | "returned"),
            None => matches!(a.row.status.as_str(), "submitted" | "graded"),
        };
        if EDITS_WORK.contains(&key) && turned_in {
            return Ok(Err(Refusal::TurnedIn));
        }
        // 10. The kind of work.
        let fits = match key {
            "hint_tutor" => HINT_MODES.contains(&a.row.answer_mode.as_str()) && !a.items.is_empty(),
            "writing_coach" => a.row.answer_mode == "typed",
            "practice_quiz" => quiz_ready(pool, a).await?,
            _ => true,
        };
        if !fits {
            return Ok(Err(Refusal::WrongKind));
        }
    } else if matches!(key, "hint_tutor" | "writing_coach" | "practice_quiz") {
        // These work only on an assignment.
        return Ok(Err(Refusal::WrongKind));
    }
    // 11. Today's limits.
    let today = limits::student_day(pool, &own, now).await?;
    let seconds_used = limits::seconds_used(pool, &own, key, today).await?;
    if limits::MINUTE_HELPERS.contains(&key) && seconds_used >= l.daily_minutes * 60 {
        return Ok(Err(Refusal::Minutes { minutes: l.daily_minutes }));
    }
    if let Some((cap, kind)) = limits::daily_count(key)
        && limits::count_today(pool, &own, key, kind, now).await? >= cap
    {
        return Ok(Err(Refusal::DailyCount));
    }
    Ok(Ok(Gate { student_id: own, today, limits: l, seconds_used, assignment, submission }))
}

/// A practice quiz needs a titled chapter, section or lesson step to quiz on.
pub async fn quiz_ready(pool: &Pool, a: &Assignment) -> CoreResult<bool> {
    let Some(node) = &a.row.structure_node_id else { return Ok(false) };
    let n: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM structure_node WHERE id=? AND kind IN ('chapter','section','lesson_step')
           AND title IS NOT NULL AND TRIM(title) <> ''",
    )
    .bind(node)
    .fetch_one(pool)
    .await?;
    Ok(n > 0)
}
