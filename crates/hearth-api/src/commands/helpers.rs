//! helper.* commands: the student helpers in the portal (AI_INTEGRATION §5.7, ADR-152). Students
//! only, their own work; registered with `r.add`, never `add_mcp`, so a connected AI app never
//! reaches them.
//!
//! - `helper.status {assignmentId?}`: which helpers show, and why one is off here.
//! - `helper.wordHelp`, `helper.quiz.start`, `helper.quiz.answer`, `helper.dictate`.
//! - `helper.flag`: "This looks wrong" on any helper's turn.
//!
//! The student gate and the sessions are `hearth_core::tutor`'s; `crate::student_ai` holds the rest.

use hearth_core::CoreResult;
use serde_json::Value;

use crate::registry::{Ctx, MinRole, Registry, ok, parse};
use crate::student_ai::{self, dictation, practice_quiz, word_help};

async fn status(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: student_ai::StatusReq = parse(v)?;
    ok(student_ai::status(&ctx, &r, chrono::Utc::now()).await?)
}

async fn word(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: word_help::WordReq = parse(v)?;
    ok(word_help::word_help(&ctx, r, chrono::Utc::now()).await?)
}

async fn quiz_start(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: practice_quiz::StartReq = parse(v)?;
    ok(practice_quiz::start(&ctx, &r, chrono::Utc::now()).await?)
}

async fn quiz_answer(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: practice_quiz::AnswerReq = parse(v)?;
    ok(practice_quiz::answer(&ctx, &r, chrono::Utc::now()).await?)
}

async fn flag(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: student_ai::FlagReq = parse(v)?;
    student_ai::flag(&ctx, &r, chrono::Utc::now()).await
}

async fn dictate(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: dictation::DictateReq = parse(v)?;
    ok(dictation::dictate(&ctx, &r, chrono::Utc::now()).await?)
}

pub fn register(r: &mut Registry) {
    r.add("helper.status", MinRole::Member, status);
    r.add("helper.wordHelp", MinRole::Member, word);
    r.add("helper.quiz.start", MinRole::Member, quiz_start);
    r.add("helper.quiz.answer", MinRole::Member, quiz_answer);
    r.add("helper.flag", MinRole::Member, flag);
    r.add("helper.dictate", MinRole::Member, dictate);
}
