//! The practice quiz (`helper.quiz.start`, `helper.quiz.answer`, ADR-152): a short self-check on
//! the part of the book an assignment is about. It is never graded.
//!
//! - **What is sent**: the book's title, the chapter and the part (structure only: Hearth stores no
//!   book text), the student's level (her grade label or "school-age"), how many questions and
//!   which quiz on this part this is. D1. No name, age, key or work.
//! - **Checked after, per question** (code): choice questions have 3 or 4 different choices and the
//!   answer is exactly one of them; a short answer is at most 40 characters; no link and no
//!   placeholder name anywhere; and nothing the student would see (the text, each choice, the answer
//!   or the why) holds one of her open answer keys or a keyed problem's book number. Such a question
//!   is dropped and kept for the guardian. The quiz as a whole must not copy the book's titles
//!   (`materials::original`). Fewer than 3 left: "The helper couldn't make a quiz right now."
//! - **The answers stay on the server** (the session's withheld `quiz_key`) until the student
//!   answers; `helper.quiz.answer` checks each in code (a short answer by value or normalized
//!   text), shows the quiz's answer and why, and counts the score. The score lives only in the
//!   session: no grade, attempt, analytics or flag.
//! - **One session per quiz** (with the assignment), ended at its last answer, or when the next
//!   quiz on the same work starts, or after 30 minutes idle. At most `QUIZ_DAILY` a day.

use std::time::{Duration, Instant};

use hearth_core::ai::DataClass;
use hearth_core::ai::pseudo::leftover_label;
use hearth_core::time::{self, UtcTime};
use hearth_core::tutor::gate::{self, Refusal, Target};
use hearth_core::tutor::session::{self, QUIZ_KEY, SessionRow, Source, Turn, Who, Withheld};
use hearth_core::tutor::{OpenKeys, limits, open_keys, reveals_any};
use hearth_core::{CoreError, CoreResult};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{after, call_model, has_link, mark, own_session, refused, student};
use crate::Ctx;
use crate::ai_features::materials;

pub const KEY: &str = "practice_quiz";
/// How long a student waits for a quiz.
pub const DEADLINE: Duration = Duration::from_secs(90);
/// Questions asked for.
pub const QUIZ_COUNT: usize = 4;
/// Fewest questions a quiz is shown with.
pub const QUIZ_MIN: usize = 3;
/// A quiz left this long is over.
pub const IDLE_MINUTES: i64 = 30;
pub const QUIZ_FAILED: &str = "The helper couldn't make a quiz right now.";
pub const CANT_QUIZ_HERE: &str = "The helper can't make a quiz for this part.";
pub const MAX_RESPONSE_CHARS: usize = 60;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartReq {
    pub assignment_id: String,
}

/// A question as the student sees it before answering: never its answer or why.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub index: usize,
    pub kind: String,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub choices: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct QuizStart {
    pub session_id: String,
    pub title: String,
    pub questions: Vec<Question>,
    /// The helper's turn, for "This looks wrong".
    pub turn: u32,
}

/// One question as the model wrote it.
#[derive(Debug, Clone, Deserialize)]
struct Raw {
    kind: String,
    text: String,
    #[serde(default)]
    choices: Vec<String>,
    answer: String,
    #[serde(default)]
    why: String,
}

impl Raw {
    /// Everything the student would see of it, before and after answering.
    fn visible(&self) -> Vec<&str> {
        let mut v = vec![self.text.as_str(), self.answer.as_str(), self.why.as_str()];
        v.extend(self.choices.iter().map(String::as_str));
        v
    }
}

/// The question's shape, or why it is unusable.
fn shape(q: &Raw) -> Result<(), &'static str> {
    let text_ok = (1..=240).contains(&q.text.trim().chars().count()) && q.why.trim().chars().count() <= 160;
    let fits = match q.kind.as_str() {
        "choice" => {
            let mut norm: Vec<String> = q.choices.iter().map(|c| materials::normalize(c)).collect();
            norm.sort();
            norm.dedup();
            (3..=4).contains(&q.choices.len())
                && norm.len() == q.choices.len()
                && norm.iter().all(|c| !c.is_empty())
                && q.choices.iter().filter(|c| c.trim() == q.answer.trim()).count() == 1
        }
        "short" => q.choices.is_empty() && (1..=40).contains(&q.answer.trim().chars().count()),
        _ => false,
    };
    if !text_ok || !fits {
        return Err("shape");
    }
    if q.visible().iter().any(|s| has_link(s)) {
        return Err("link");
    }
    if q.visible().iter().any(|s| leftover_label(s).is_some()) {
        return Err("name");
    }
    Ok(())
}

/// Does any text hold a keyed problem's book number ("4.3.2")? Runs of digits and dots are
/// compared whole, so "14.3.25" is not "4.3.2".
fn names_a_problem(q: &Raw, open: &OpenKeys) -> bool {
    let numbered: Vec<&str> =
        open.labels().filter(|l| l.contains('.') && l.chars().any(|c| c.is_ascii_digit())).collect();
    if numbered.is_empty() {
        return false;
    }
    q.visible().iter().any(|s| {
        s.split(|c: char| !(c.is_ascii_digit() || c == '.'))
            .map(|run| run.trim_matches('.'))
            .any(|run| numbered.contains(&run))
    })
}

/// The key the server checks answers with (withheld from the student).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct QuizKey {
    answers: Vec<String>,
    why: Vec<String>,
    kinds: Vec<String>,
}

/// `helper.quiz.start`.
pub async fn start(ctx: &Ctx, req: &StartReq, now: UtcTime) -> CoreResult<QuizStart> {
    let actor = student(ctx)?;
    let pool = ctx.pool();
    let gw = &ctx.app.ai;
    let a = hearth_core::assignments::get(pool, &actor.household_id, &req.assignment_id).await?;
    let g = match gate::check(pool, gw, &actor, KEY, Target::Assignment(&a), now).await? {
        Ok(g) => g,
        Err(Refusal::WrongKind) => return Err(CoreError::Unavailable(CANT_QUIZ_HERE.into())),
        Err(r) => return Err(refused(&r)),
    };
    let node = a.row.structure_node_id.clone().ok_or_else(|| CoreError::Unavailable(CANT_QUIZ_HERE.into()))?;
    let skill = match materials::skill_from_node(ctx, &node).await {
        Ok(s) if s.titled => s,
        Ok(_) | Err(CoreError::Invalid { .. }) => return Err(CoreError::Unavailable(CANT_QUIZ_HERE.into())),
        Err(e) => return Err(e),
    };
    // One session per quiz: the last one on this work is over.
    for open in session::open_for(pool, &g.student_id, &a.row.id, now).await? {
        if open.feature_key == KEY {
            let last = time::parse_iso(open.last_at.as_deref().unwrap_or(&open.started_at))?;
            session::end(pool, &open, last).await?;
        }
    }
    // Again just before a new one is made.
    if limits::count_today(pool, &g.student_id, KEY, None, now).await? >= limits::QUIZ_DAILY {
        gate::log(gw, &actor, KEY, &Refusal::DailyCount).await?;
        return Err(refused(&Refusal::DailyCount));
    }
    let earlier: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM tutor_session ts JOIN assignment a ON a.id = ts.assignment_id
         WHERE ts.student_id=? AND ts.feature_key=? AND a.structure_node_id=? AND ts.transcript_json <> '[]'",
    )
    .bind(&g.student_id)
    .bind(KEY)
    .bind(&node)
    .fetch_one(pool)
    .await?;
    let none = |s: &str| if s.trim().is_empty() { "(none)".to_string() } else { s.to_string() };
    let input = json!({
        "level": materials::level(&skill.student),
        "count": QUIZ_COUNT.to_string(),
        "round": (earlier + 1).min(999).to_string(),
        "book": none(&skill.book),
        "chapter": none(&skill.chapter),
        "part": none(&skill.label),
    });
    let open = open_keys(pool, &g.student_id).await?;
    let title = format!("Practice quiz · {}", skill.label);

    let row = session::open_today(pool, &g.student_id, KEY, Some(&a.row.id), now).await?;
    session::lock(pool, &row.id, now).await?;
    let out = make(ctx, &actor, &g.student_id, &row, input, &open, &skill.forbidden, &title, now).await;
    session::unlock(pool, &row.id).await?;
    out
}

#[allow(clippy::too_many_arguments)]
async fn make(
    ctx: &Ctx,
    actor: &hearth_core::auth::Actor,
    student_id: &str,
    row: &SessionRow,
    input: Value,
    open: &OpenKeys,
    forbidden: &[String],
    title: &str,
    now: UtcTime,
) -> CoreResult<QuizStart> {
    let pool = ctx.pool();
    let started = Instant::now();
    let result = call_model(ctx, actor, KEY, DataClass::D1, student_id, input, DEADLINE).await;
    let at = after(now, started);
    let n = row.next_n();
    let mut turn = Turn::new(n, Who::Helper, title, at);
    turn.kind = Some("quiz".into());
    turn.source = Some(Source::Model);
    let mut withheld = vec![];
    let res = match result {
        Ok(r) => r,
        Err(e) => {
            if let CoreError::Invalid { .. } = e {
                gate::log_outcome(&ctx.app.ai, actor, KEY, "invalid_input").await?;
            }
            turn.text = QUIZ_FAILED.into();
            turn.source = Some(Source::Hearth);
            turn.flag = Some("unavailable".into());
            session::append(pool, row, &[turn], &[], at).await?;
            return Err(CoreError::Unavailable(QUIZ_FAILED.into()));
        }
    };
    let raw: Vec<Raw> =
        res.output.get("questions").cloned().and_then(|q| serde_json::from_value(q).ok()).unwrap_or_default();
    let mut kept: Vec<Raw> = vec![];
    let mut answer_hit = false;
    for q in raw {
        let why = match shape(&q) {
            Err(why) => Some(why),
            Ok(()) if q.visible().iter().any(|s| reveals_any(s, open)) => {
                answer_hit = true;
                Some("answer")
            }
            Ok(()) if names_a_problem(&q, open) => Some("label"),
            Ok(()) => None,
        };
        match why {
            Some(why) => withheld.push(Withheld {
                n,
                reason: "quiz_dropped".into(),
                text: q.text.clone(),
                data: Some(json!({ "why": why, "kind": q.kind, "choices": q.choices, "answer": q.answer })),
            }),
            None => kept.push(q),
        }
    }
    let texts: Vec<&str> = kept.iter().map(|q| q.text.as_str()).collect();
    let copied = materials::original("questions", &texts, forbidden).is_err();
    if copied || kept.len() < QUIZ_MIN {
        turn.text = QUIZ_FAILED.into();
        turn.source = Some(Source::Hearth);
        turn.flag = Some(if answer_hit && !copied { "answer" } else { "unusable" }.into());
        if copied {
            withheld.push(Withheld {
                n,
                reason: "unusable".into(),
                text: texts.join("\n"),
                data: Some(json!({ "why": "copied" })),
            });
        }
        mark(ctx, actor, &res, if answer_hit && !copied { "blocked_answer" } else { "blocked_unusable" }).await?;
        session::append(pool, row, &[turn], &withheld, at).await?;
        return Err(CoreError::Unavailable(QUIZ_FAILED.into()));
    }
    let questions: Vec<Question> = kept
        .iter()
        .enumerate()
        .map(|(i, q)| Question {
            index: i,
            kind: q.kind.clone(),
            text: q.text.trim().to_string(),
            choices: (q.kind == "choice").then(|| q.choices.iter().map(|c| c.trim().to_string()).collect()),
        })
        .collect();
    let key = QuizKey {
        answers: kept.iter().map(|q| q.answer.trim().to_string()).collect(),
        why: kept.iter().map(|q| q.why.trim().to_string()).collect(),
        kinds: kept.iter().map(|q| q.kind.clone()).collect(),
    };
    turn.data = Some(json!({ "title": title, "questions": questions }));
    withheld.push(Withheld {
        n,
        reason: QUIZ_KEY.into(),
        text: String::new(),
        data: Some(serde_json::to_value(&key).map_err(CoreError::internal)?),
    });
    let row = session::append(pool, row, &[turn], &withheld, at).await?;
    Ok(QuizStart { session_id: row.id, title: title.to_string(), questions, turn: n })
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnswerReq {
    pub session_id: String,
    pub index: usize,
    pub response: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Score {
    pub right: usize,
    pub answered: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Checked {
    pub index: usize,
    pub correct: bool,
    /// The quiz's own answer, shown once the student has tried.
    pub answer: String,
    pub why: String,
    pub score: Score,
    pub done: bool,
}

/// Is `response` right? A choice must be exactly the answer; a short answer matches by value
/// ("0.5" is "1/2", the S122 compare) or by normalized text.
pub fn is_right(kind: &str, response: &str, answer: &str) -> bool {
    match kind {
        "choice" => response.trim() == answer.trim(),
        _ => {
            hearth_core::tutor::same_answer(response, answer, false)
                || (!response.trim().is_empty() && materials::normalize(response) == materials::normalize(answer))
        }
    }
}

/// `helper.quiz.answer`: one answer, checked in code. The student's own quiz only; each question
/// is answered once; the quiz ends with its last answer.
pub async fn answer(ctx: &Ctx, req: &AnswerReq, now: UtcTime) -> CoreResult<Checked> {
    let actor = student(ctx)?;
    let pool = ctx.pool();
    let row = own_session(ctx, &actor, &req.session_id).await?;
    if row.feature_key != KEY {
        return Err(CoreError::invalid("sessionId", "That isn't a practice quiz"));
    }
    if row.ended_at.is_some() {
        return Err(CoreError::invalid("sessionId", "This quiz is over. Start a new one."));
    }
    let last = time::parse_iso(row.last_at.as_deref().unwrap_or(&row.started_at))?;
    if now - last > chrono::Duration::minutes(IDLE_MINUTES) {
        session::end(pool, &row, last).await?;
        return Err(CoreError::invalid("sessionId", "This quiz is over. Start a new one."));
    }
    let key: QuizKey = session::withheld(pool, &row)
        .await?
        .into_iter()
        .rev()
        .find(|w| w.reason == QUIZ_KEY)
        .and_then(|w| w.data)
        .and_then(|d| serde_json::from_value(d).ok())
        .ok_or_else(|| CoreError::invalid("sessionId", "This quiz has no questions"))?;
    let total = key.answers.len();
    if req.index >= total {
        return Err(CoreError::invalid("index", "That question isn't in this quiz"));
    }
    let response = req.response.trim();
    if response.is_empty() || response.chars().count() > MAX_RESPONSE_CHARS {
        return Err(CoreError::invalid("response", format!("Answer in 1 to {MAX_RESPONSE_CHARS} characters")));
    }
    let turns = row.turns();
    let answered: Vec<(usize, bool)> = turns
        .iter()
        .filter(|t| t.who == Who::Student && t.kind.as_deref() == Some("quiz_answer"))
        .filter_map(|t| {
            let d = t.data.as_ref()?;
            Some((d.get("index")?.as_u64()? as usize, d.get("correct")?.as_bool()?))
        })
        .collect();
    if answered.iter().any(|(i, _)| *i == req.index) {
        return Err(CoreError::Conflict("You already answered that question.".into()));
    }
    let correct = is_right(&key.kinds[req.index], response, &key.answers[req.index]);
    let mut t = Turn::new(row.next_n(), Who::Student, response, now);
    t.kind = Some("quiz_answer".into());
    t.data = Some(json!({ "index": req.index, "correct": correct }));
    let row = session::append(pool, &row, &[t], &[], now).await?;
    let right = answered.iter().filter(|(_, c)| *c).count() + usize::from(correct);
    let done = answered.len() + 1 >= total;
    if done {
        session::end(pool, &row, now).await?;
    }
    Ok(Checked {
        index: req.index,
        correct,
        answer: key.answers[req.index].clone(),
        why: key.why[req.index].clone(),
        score: Score { right, answered: answered.len() + 1, total },
        done,
    })
}
