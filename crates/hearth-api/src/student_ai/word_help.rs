//! Word help (`helper.wordHelp`, ADR-152): what one word means, in a child's words, with an
//! example. The Students tab calls its switch "Read-aloud" (it also turns on the natural voice).
//!
//! - **Checked before any call** (Invalid, nothing sent, nothing logged): 1 to 3 words of letters,
//!   apostrophes and hyphens, at most 40 characters. No digits, so a word can't carry an answer.
//! - **What is sent**: the word, an age band computed in code, and the sentence it came from only
//!   when the server finds that sentence in text the guardian wrote for that assignment (its title,
//!   steps, course and part of the book). Then the call is D1; otherwise the sentence is dropped and
//!   the call is D0. The student's own writing is never sent. No name, grade, birthdate or id.
//! - **Checked after**: a meaning of at most 30 words and an example of at most 20, no link, no
//!   placeholder name, and neither holding one of the student's open answer keys. A miss shows
//!   "I can't explain that word. Ask a grown-up." and keeps the original for the guardian.
//! - **Kept**: one `word_help` session per student and household day (no assignment), with the
//!   word (a student turn of kind `word`) and the answer (a helper turn of kind `word`). At most
//!   `WORD_HELP_DAILY` lookups a day.

use std::time::{Duration, Instant};

use hearth_core::ai::DataClass;
use hearth_core::ai::gateway::AiResult;
use hearth_core::ai::pseudo::leftover_label;
use hearth_core::time::UtcTime;
use hearth_core::tutor::gate::{self, Refusal, Target};
use hearth_core::tutor::session::{self, Source, Turn, Who, Withheld};
use hearth_core::tutor::{OpenKeys, limits, open_keys, reveals_any, safe};
use hearth_core::{CoreError, CoreResult, assignments, students};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{after, call_model, has_link, mark, refused, student, words};
use crate::Ctx;
use crate::ai_features::materials;

pub const KEY: &str = "word_help";
/// How long a child waits for a word.
pub const DEADLINE: Duration = Duration::from_secs(45);
/// What the child sees when the word can't be explained (or the answer failed a check).
pub const WORD_FAILED: &str = "I can't explain that word. Ask a grown-up.";
pub const MAX_WORD_CHARS: usize = 40;
pub const MAX_SENTENCE_CHARS: usize = 200;
pub const MAX_MEANING_WORDS: usize = 30;
pub const MAX_EXAMPLE_WORDS: usize = 20;

/// The three reading levels the prompt names, by age.
pub const LEVELS: [&str; 3] =
    ["just learning to read (about 5 to 7)", "in the middle grades (about 8 to 11)", "older (12 or more)"];

/// The age band for `age` (whole years on the household's day).
pub fn level_for(age: i32) -> &'static str {
    match age {
        ..=7 => LEVELS[0],
        8..=11 => LEVELS[1],
        _ => LEVELS[2],
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WordFrom {
    /// Text on the page the guardian wrote (titles, steps, instructions).
    Page,
    /// The student's own writing: no sentence is ever sent.
    OwnWork,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WordReq {
    pub word: String,
    #[serde(default)]
    pub sentence: Option<String>,
    pub from: WordFrom,
    #[serde(default)]
    pub assignment_id: Option<String>,
}

/// What the student sees: the meaning and an example, or `message` when there is none.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WordHelp {
    pub word: String,
    pub meaning: Option<String>,
    pub example: Option<String>,
    pub message: Option<String>,
    pub session_id: String,
    /// The helper's turn, for "This looks wrong".
    pub turn: u32,
}

/// The word as it is sent: trimmed, single spaces, 1 to 3 words of letters, apostrophes and
/// hyphens, at most 40 characters.
pub fn clean_word(w: &str) -> CoreResult<String> {
    let parts: Vec<&str> = w.split_whitespace().collect();
    let word = parts.join(" ");
    let ok_char = |c: char| c.is_alphabetic() || matches!(c, '\'' | '\u{2019}' | '-');
    let fits = (1..=3).contains(&parts.len())
        && word.chars().count() <= MAX_WORD_CHARS
        && parts.iter().all(|p| p.chars().all(ok_char) && p.chars().any(char::is_alphabetic));
    if !fits {
        return Err(CoreError::invalid("word", "Pick one word (letters only)."));
    }
    Ok(word)
}

/// Text the guardian wrote for this assignment: its title, its steps, the course, and its part of
/// the book (the part's label, its chapter and the book's title).
async fn guardian_text(ctx: &Ctx, a: &assignments::Assignment) -> Vec<String> {
    let mut out = vec![a.row.title.clone(), a.course_title.clone()];
    if let Some(steps) = a.steps.as_array() {
        out.extend(steps.iter().filter_map(|s| s.get("label").and_then(Value::as_str)).map(String::from));
    }
    if let Some(node) = &a.row.structure_node_id
        && let Ok(skill) = materials::skill_from_node(ctx, node).await
    {
        out.extend([skill.book, skill.chapter, skill.label]);
    }
    out
}

/// The sentence to send, when the server finds it in what the guardian wrote for the assignment
/// and it holds the word; otherwise none (the call is then D0).
async fn verified_sentence(
    ctx: &Ctx,
    req: &WordReq,
    word: &str,
    a: Option<&assignments::Assignment>,
) -> Option<String> {
    let (WordFrom::Page, Some(a), Some(s)) = (req.from, a, req.sentence.as_deref()) else { return None };
    let s: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.is_empty() || s.chars().count() > MAX_SENTENCE_CHARS {
        return None;
    }
    let norm = materials::normalize(&s);
    if !format!(" {norm} ").contains(&format!(" {} ", materials::normalize(word))) {
        return None;
    }
    let found = guardian_text(ctx, a)
        .await
        .iter()
        .any(|t| format!(" {} ", materials::normalize(t)).contains(&format!(" {norm} ")));
    found.then_some(s)
}

/// Why an answer is kept from the child, if it is: its turn flag and log outcome.
fn screen(meaning: &str, example: &str, warnings: &[String], open: &OpenKeys) -> Option<(&'static str, &'static str)> {
    let both = format!("{meaning} {example}");
    if reveals_any(meaning, open) || reveals_any(example, open) {
        return Some(("answer", "blocked_answer"));
    }
    if warnings.iter().any(|w| w == "possible_real_name") || leftover_label(&both).is_some() {
        return Some(("name", "blocked_name"));
    }
    let shape = meaning.trim().chars().count() > 200
        || words(meaning) > MAX_MEANING_WORDS
        || words(example) > MAX_EXAMPLE_WORDS
        || has_link(&both);
    shape.then_some(("unusable", "blocked_unusable"))
}

/// `helper.wordHelp`.
pub async fn word_help(ctx: &Ctx, req: WordReq, now: UtcTime) -> CoreResult<WordHelp> {
    let actor = student(ctx)?;
    let word = clean_word(&req.word)?;
    if req.sentence.as_deref().is_some_and(|s| s.chars().count() > 2_000) {
        return Err(CoreError::invalid("sentence", "That sentence is too long"));
    }
    let pool = ctx.pool();
    let gw = &ctx.app.ai;
    let a = super::assignment(ctx, &actor, req.assignment_id.as_deref()).await?;
    let target = a.as_ref().map(Target::Assignment).unwrap_or(Target::None);
    let g = match gate::check(pool, gw, &actor, KEY, target, now).await? {
        Ok(g) => g,
        Err(r) => return Err(refused(&r)),
    };
    let sentence = verified_sentence(ctx, &req, &word, a.as_ref()).await;
    let class = if sentence.is_some() { DataClass::D1 } else { DataClass::D0 };
    let s = students::get_in(pool, &actor, &g.student_id).await?;
    let age = hearth_core::time::parse_date(&s.birthdate).map(|b| students::age_on(b, g.today)).unwrap_or(10);
    let input = json!({
        "word": word,
        "sentence": sentence.clone().unwrap_or_else(|| "(none)".into()),
        "level": level_for(age),
    });
    let open = open_keys(pool, &g.student_id).await?;

    let row = session::open_today(pool, &g.student_id, KEY, None, now).await?;
    session::lock(pool, &row.id, now).await?;
    let out = answer(ctx, &actor, &g.student_id, &row.id, &word, &req, sentence, class, input, &open, now).await;
    session::unlock(pool, &row.id).await?;
    out
}

#[allow(clippy::too_many_arguments)]
async fn answer(
    ctx: &Ctx,
    actor: &hearth_core::auth::Actor,
    student_id: &str,
    session_id: &str,
    word: &str,
    req: &WordReq,
    sentence: Option<String>,
    class: DataClass,
    input: Value,
    open: &OpenKeys,
    now: UtcTime,
) -> CoreResult<WordHelp> {
    let pool = ctx.pool();
    // Again under the lock, so two lookups at once can't pass the day's count together.
    if let Some((cap, kind)) = limits::daily_count(KEY)
        && limits::count_today(pool, student_id, KEY, kind, now).await? >= cap
    {
        gate::log(&ctx.app.ai, actor, KEY, &Refusal::DailyCount).await?;
        return Err(refused(&Refusal::DailyCount));
    }
    let row = session::get(pool, &actor.household_id, session_id).await?;
    let started = Instant::now();
    let result = call_model(ctx, actor, KEY, class, student_id, input, DEADLINE).await;
    let reply_at = after(now, started);
    let n = row.next_n();
    let mut asked = Turn::new(n, Who::Student, word, now);
    asked.kind = Some("word".into());
    asked.data = Some(match &sentence {
        Some(s) => json!({ "from": req.from, "sentence": s }),
        None => json!({ "from": req.from }),
    });
    let mut answered = Turn::new(n + 1, Who::Helper, WORD_FAILED, reply_at);
    answered.kind = Some("word".into());
    answered.source = Some(Source::Hearth);
    let mut withheld = vec![];
    let (mut meaning, mut example, mut message) = (None, None, Some(WORD_FAILED.to_string()));
    match &result {
        Ok(res) => {
            let (m, e) = fields(res);
            if m.is_empty() {
                // The model found nothing to explain: Hearth's words, nothing withheld.
            } else if let Some((code, outcome)) = screen(&m, &e, &res.provenance.warnings, open) {
                answered.flag = Some(code.into());
                withheld.push(Withheld {
                    n: n + 1,
                    reason: code.into(),
                    text: m.clone(),
                    data: Some(json!({ "example": e })),
                });
                mark(ctx, actor, res, outcome).await?;
            } else {
                answered.text = m.clone();
                answered.source = Some(Source::Model);
                answered.data = Some(json!({ "example": e }));
                (meaning, example, message) = (Some(m), Some(e), None);
            }
        }
        Err(err) => {
            if let CoreError::Invalid { .. } = err {
                gate::log_outcome(&ctx.app.ai, actor, KEY, "invalid_input").await?;
            }
            answered.text = safe::UNAVAILABLE.into();
            answered.flag = Some("unavailable".into());
            message = Some(safe::UNAVAILABLE.into());
        }
    }
    // Numbered when written: a read-aloud turn may have joined the day session meanwhile.
    let (row, first) = session::append_next(pool, &row, &[asked, answered], &withheld, reply_at).await?;
    Ok(WordHelp { word: word.to_string(), meaning, example, message, session_id: row.id, turn: first + 1 })
}

/// The answer's meaning and example, trimmed (empty when missing).
fn fields(res: &AiResult) -> (String, String) {
    let get = |k: &str| res.output.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    (get("meaning"), get("example"))
}
