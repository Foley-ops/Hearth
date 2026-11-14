//! What the hint tutor's prompt is made of (ADR-150), and the one place in the tutor that reads the
//! answer key (with S352's `keys.rs`). It reads only: the assignment (already loaded for the
//! student), the problem, the structure node's title, the course title, the student's grade label,
//! the guardian's key for that one problem, the student's saved answer for it, and this session's
//! turns about it. Never notes, comments or birthdates.
//!
//! Every string is cut to its schema length here, so the template always renders (a schema error
//! could quote the key back), and a key too long for the prompt counts as no key.
//!
//! The writing coach's prompt (S351, ADR-151) is made here too, from less: the grade label, the
//! assignment's title, the student's last saved draft as plain text, this session's last turns and
//! the new message. It never reads a key.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::gate::Refusal;
use super::session::{SessionRow, Who};
use super::{COACH_MAX_DRAFT_CHARS, COACH_MIN_WORDS, CONTEXT_TURNS, limits};
use crate::answers::keys::{self, KeyEntry};
use crate::assignments::{Assignment, Item};
use crate::db::Pool;
use crate::submissions::{self, Submission};
use crate::{CoreError, CoreResult};

/// The longest key the prompt takes (the input schema's `answerKey` length).
pub const MAX_KEY_CHARS: usize = 200;
/// The longest conversation the prompt takes; the oldest lines go first.
pub const MAX_CONVERSATION_CHARS: usize = 8000;

/// The problem a hint is for, with the guardian's key for it.
pub(crate) struct Problem {
    pub item: Item,
    pub key: KeyEntry,
}

fn cut(s: &str, max: usize) -> String {
    s.trim().chars().take(max).collect::<String>().trim().to_string()
}

fn or_none(s: String, none: &str) -> String {
    if s.is_empty() { none.to_string() } else { s }
}

/// The problem's key, when it has one the prompt can take.
async fn key_for(pool: &Pool, textbook: Option<&str>, label: &str) -> CoreResult<Option<KeyEntry>> {
    let Some(tb) = textbook else { return Ok(None) };
    let key = keys::lookup(pool, tb, label).await?;
    Ok(key.filter(|k| !k.answer.trim().is_empty() && k.answer.trim().chars().count() <= MAX_KEY_CHARS))
}

/// The labels of the assignment's problems the hint tutor can help with (a key is set). Only
/// whether there is one leaves this module, never the key.
pub(crate) async fn keyed(pool: &Pool, a: &Assignment) -> CoreResult<BTreeSet<String>> {
    let tb = submissions::textbook_of(pool, a).await?;
    let mut out = BTreeSet::new();
    for it in &a.items {
        if key_for(pool, tb.as_deref(), &it.label).await?.is_some() {
            out.insert(it.label.clone());
        }
    }
    Ok(out)
}

/// The problem for a hint, before any session is made or anything sent: it must be in the
/// assignment (else Invalid, nothing logged), have a key (`NoKey`) and hints left (`HintCap`).
pub(crate) async fn problem(
    pool: &Pool,
    a: &Assignment,
    item_id: &str,
    student_id: &str,
    cap: i64,
) -> CoreResult<Result<Problem, Refusal>> {
    let Some(item) = a.items.iter().find(|i| i.id == item_id).cloned() else {
        return Err(CoreError::invalid("itemId", "That problem isn't in this assignment"));
    };
    let tb = submissions::textbook_of(pool, a).await?;
    let Some(key) = key_for(pool, tb.as_deref(), &item.label).await? else {
        return Ok(Err(Refusal::NoKey { label: item.label }));
    };
    if limits::hints_shown(pool, student_id, &a.row.id, &item.label).await? >= cap {
        return Ok(Err(Refusal::HintCap { label: item.label, cap }));
    }
    Ok(Ok(Problem { item, key }))
}

/// The prompt input for this hint, the hint's number, the student's saved answer and her earlier
/// messages about the problem in the conversation sent.
pub(crate) struct HintInput {
    pub input: Value,
    pub hint_number: i64,
    pub saved: Option<String>,
    pub earlier: Vec<String>,
}

/// This session's turns about one problem, as the student saw them, newest last: "Kid: …" and
/// "Helper: …" (the words "Student" and "Tutor" are pseudonymizer labels). Never a withheld reply.
/// Also the student's own messages among them, which the checker treats as offered guesses.
fn conversation(session: &SessionRow, item: &Item) -> (String, Vec<String>) {
    let turns: Vec<_> = session
        .turns()
        .into_iter()
        .filter(|t| t.item_label.as_deref() == Some(item.label.as_str()) || t.item_id.as_deref() == Some(&item.id))
        .collect();
    let recent = &turns[turns.len().saturating_sub(CONTEXT_TURNS)..];
    let earlier = recent.iter().filter(|t| t.who == Who::Student).map(|t| t.text.clone()).collect();
    let mut lines: Vec<String> = recent
        .iter()
        .map(|t| {
            let who = if t.who == Who::Student { "Kid" } else { "Helper" };
            format!("{who}: {}", t.text.replace(['\r', '\n'], " "))
        })
        .collect();
    while !lines.is_empty() && lines.join("\n").chars().count() > MAX_CONVERSATION_CHARS {
        lines.remove(0);
    }
    (or_none(lines.join("\n"), "(none yet)"), earlier)
}

/// The student's grade label as the prompts take it.
async fn grade_of(pool: &Pool, student_id: &str) -> CoreResult<String> {
    let grade: Option<String> = sqlx::query_scalar("SELECT grade_label FROM student WHERE id=?")
        .bind(student_id)
        .fetch_optional(pool)
        .await?
        .flatten();
    Ok(or_none(cut(grade.as_deref().unwrap_or(""), 40), "school-age"))
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn hint_input(
    pool: &Pool,
    a: &Assignment,
    p: &Problem,
    submission: Option<&Submission>,
    session: &SessionRow,
    student_id: &str,
    cap: i64,
    message: &str,
) -> CoreResult<HintInput> {
    let grade = grade_of(pool, student_id).await?;
    let node: Option<String> = match &a.row.structure_node_id {
        Some(id) => sqlx::query_scalar("SELECT title FROM structure_node WHERE id=?")
            .bind(id)
            .fetch_optional(pool)
            .await?
            .flatten(),
        None => None,
    };
    let saved: Option<String> = match submission {
        Some(s) => sqlx::query_scalar(
            "SELECT value FROM submission_answer WHERE submission_id=? AND assignment_item_id=? ORDER BY rowid DESC LIMIT 1",
        )
        .bind(&s.id)
        .bind(&p.item.id)
        .fetch_optional(pool)
        .await?
        .flatten()
        .filter(|v: &String| !v.trim().is_empty()),
        None => None,
    };
    let shown = limits::hints_shown(pool, student_id, &a.row.id, &p.item.label).await?;
    let hint_number = (shown + 1).min(cap);
    let section = cut(node.as_deref().filter(|t| !t.trim().is_empty()).unwrap_or(&a.row.title), 200);
    let (conversation, earlier) = conversation(session, &p.item);
    let input = json!({
        "grade": grade,
        "course": or_none(cut(&a.course_title, 200), "(no course)"),
        "section": or_none(section, "(untitled)"),
        "problem": or_none(cut(&p.item.label, 40), "(unnumbered)"),
        "answerKey": cut(&p.key.answer, MAX_KEY_CHARS),
        "studentAnswer": or_none(cut(saved.as_deref().unwrap_or(""), 200), "(none yet)"),
        "conversation": conversation,
        "message": or_none(cut(message, super::MAX_MESSAGE_CHARS), "(no message)"),
        "hintNumber": hint_number.clamp(1, 99).to_string(),
        "hintCap": cap.clamp(1, 99).to_string(),
    });
    Ok(HintInput { input, hint_number, saved, earlier })
}

/// The student's last saved draft as plain text, when the coach can read it: at most
/// [`COACH_MAX_DRAFT_CHARS`] characters (`DraftTooLong`) and at least [`COACH_MIN_WORDS`] words
/// (`DraftTooShort`, also when nothing is saved yet). Checked before anything is stored or sent.
pub(crate) fn coach_draft(submission: Option<&Submission>) -> Result<String, Refusal> {
    let html = submission.and_then(|s| s.text_body.as_deref()).unwrap_or_default();
    let draft = submissions::plain_work(html);
    if draft.chars().count() > COACH_MAX_DRAFT_CHARS {
        return Err(Refusal::DraftTooLong);
    }
    if draft.split_whitespace().count() < COACH_MIN_WORDS {
        return Err(Refusal::DraftTooShort);
    }
    Ok(draft)
}

/// This session's last turns, as the student saw them, newest last: "Kid: …" and "Coach: …"
/// (never a withheld reply), the oldest lines dropped to fit.
fn coach_conversation(session: &SessionRow) -> String {
    let turns = session.turns();
    let recent = &turns[turns.len().saturating_sub(CONTEXT_TURNS)..];
    let mut lines: Vec<String> = recent
        .iter()
        .map(|t| {
            let who = if t.who == Who::Student { "Kid" } else { "Coach" };
            format!("{who}: {}", t.text.replace(['\r', '\n'], " "))
        })
        .collect();
    while !lines.is_empty() && lines.join("\n").chars().count() > MAX_CONVERSATION_CHARS {
        lines.remove(0);
    }
    or_none(lines.join("\n"), "(none yet)")
}

/// The writing coach's prompt input: every string cut to its schema length.
pub(crate) async fn coach_input(
    pool: &Pool,
    a: &Assignment,
    session: &SessionRow,
    student_id: &str,
    draft: &str,
    message: &str,
) -> CoreResult<Value> {
    Ok(json!({
        "grade": grade_of(pool, student_id).await?,
        "title": or_none(cut(&a.row.title, 200), "(untitled)"),
        "draft": cut(draft, COACH_MAX_DRAFT_CHARS),
        "conversation": coach_conversation(session),
        "message": or_none(cut(message, super::MAX_MESSAGE_CHARS), "(no message)"),
    }))
}
