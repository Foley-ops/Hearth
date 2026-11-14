//! S331 · Leveled text, scaffolds and decodable text: the shared text-transform framework.
//!
//! - `leveled_text` (D0, small, adult): "Adapt a passage (AI)" on a reader's card of the Books →
//!   Reading tab. The guardian pastes a passage (their own writing or a public-domain text) and
//!   picks a reading level and a mode: `level` rewrites it for that reader; `scaffold` keeps the
//!   guardian's copy and adds "Words to know" and guiding questions (scaffolds are a mode of this
//!   key, not a key of their own). The request names no student, book or textbook
//!   (`deny_unknown_fields`), and no record is read, so the call is D0 with no subjects.
//! - `decodable_text` (D1, small, adult): "Decodable story (AI)" on a textbook's Structure page,
//!   or for a student with typed patterns. The taught patterns are the titles of the phonics
//!   lessons the family marked done (book order, the latest 40), plus any the guardian typed;
//!   lessons not yet done are never sent. The reader's grade label is sent, never a name, an age or
//!   the date of birth.
//!
//! **The passage is never stored** (materials C7). It travels only in the prompt and, in memory, in
//! `keep` (which is never sent or stored), so it is in no draft, no log row, no audit row, and the
//! cache keeps only the masked answer. A scaffold answer must not repeat the passage (an answer with
//! a `body` is refused), and no answer, JSON or plain text, may copy a run of
//! [`ECHO_WORDS`] words of it (or all of a shorter one): the one way a pasted textbook page could
//! otherwise be kept.
//!
//! Every answer has one shape (`schemas/text_transform.output.json`) and one mapper
//! ([`document`]): a single pending `documents`/`create` draft `{kind, title, body, sections}`
//! ("Words to know", "Questions"; empty sections left out). Accepting it writes nothing; the
//! guardian keeps the text to use. Code cannot check phonics, so a decodable story carries the
//! patterns it was written with (`meta.patterns`) and a "Check it decodes" warning for the
//! guardian, who decides. Only `leveled_text` may fall back to plain text (one plain document);
//! `decodable_text` fails instead, so the patterns are never lost (materials C13).

use std::sync::LazyLock;

use async_trait::async_trait;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::ai::pseudo::leftover_label;
use hearth_core::analytics::textbooks::book_order;
use hearth_core::books::{structure, textbooks};
use hearth_core::{CoreError, CoreResult, students};
use serde::Deserialize;
use serde_json::{Value, json};

use super::common::cut;
use super::materials::{self, MATERIAL_KINDS, normalize};
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::{Proposal, required_text};
use crate::registry::parse;

pub struct LeveledText;
pub struct DecodableText;

static LEVELED: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("leveled_text").expect("leveled_text is in FEATURES"));
static DECODABLE: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("decodable_text").expect("decodable_text is in FEATURES"));

/// The passage's length, in characters (input schema `minLength`/`maxLength`).
pub const PASSAGE_MIN: usize = 40;
pub const PASSAGE_MAX: usize = 6000;
/// The longest reading level (input schemas `maxLength`).
const LEVEL_MAX: usize = 40;
/// An answer that repeats this many words of the passage in a row copies it.
pub const ECHO_WORDS: usize = 16;
/// What a scaffold keeps in place of the passage.
pub const SCAFFOLD_BODY: &str = "Use with your passage.";
/// The taught patterns a prompt carries from the book (the latest in book order).
pub const BOOK_PATTERNS: usize = 40;
/// The patterns a guardian may type, and the longest pattern (input schema `maxLength`).
pub const TYPED_PATTERNS: usize = 20;
const PATTERN_MAX: usize = 60;
/// The sight words a guardian may type, and the longest one.
pub const SIGHT_WORDS: usize = 40;
const SIGHT_WORD_MAX: usize = 30;
/// Set in `meta.warnings` on every decodable story: code can't check phonics ("Check it decodes").
pub const CHECK_DECODABLE: &str = "check_decodable";

const WORDS_TO_KNOW: &str = "Words to know";
const QUESTIONS: &str = "Questions";

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Level,
    Scaffold,
}

impl Mode {
    fn as_str(self) -> &'static str {
        match self {
            Mode::Level => "level",
            Mode::Scaffold => "scaffold",
        }
    }
    /// The document's kind.
    fn kind(self) -> &'static str {
        match self {
            Mode::Level => "leveled_text",
            Mode::Scaffold => "scaffolded_text",
        }
    }
}

/// `leveled_text`'s request. There is no student, book or textbook field: the feature can't attach
/// to a book, and an unknown field is refused.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LeveledReq {
    passage: String,
    /// A UI option (prefilled from the student's grade label); "school-age" when empty.
    #[serde(default)]
    level: Option<String>,
    mode: Mode,
}

#[derive(Deserialize, Clone, Copy, Default)]
#[serde(rename_all = "lowercase")]
enum Length {
    #[default]
    Short,
    Medium,
}

impl Length {
    fn as_str(self) -> &'static str {
        match self {
            Length::Short => "short",
            Length::Medium => "medium",
        }
    }
}

/// `decodable_text`'s request: a textbook (its done lessons are the taught patterns, plus any
/// typed), or a student with typed patterns. Exactly one of the two ids.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DecodableReq {
    #[serde(default)]
    textbook_id: Option<String>,
    #[serde(default)]
    student_id: Option<String>,
    #[serde(default)]
    patterns: Vec<String>,
    #[serde(default)]
    sight_words: Vec<String>,
    #[serde(default)]
    length: Option<Length>,
}

/// The shared answer of every text transform (`schemas/text_transform.output.json`).
#[derive(Deserialize)]
struct Transformed {
    title: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    glossary: Vec<Gloss>,
    #[serde(default)]
    questions: Vec<String>,
}

#[derive(Deserialize)]
struct Gloss {
    term: String,
    meaning: String,
}

fn answer(out: &Value) -> CoreResult<Transformed> {
    serde_json::from_value(out.clone()).map_err(|_| CoreError::invalid("title", "The answer isn't an adapted text"))
}

/// The child reads this text, and no student name was sent, so a placeholder label would reach
/// them unrestored (materials C1).
fn no_label(field: &str, s: &str) -> CoreResult<()> {
    match leftover_label(s) {
        Some(l) => Err(CoreError::invalid(field, format!("The AI used a placeholder name ({l})"))),
        None => Ok(()),
    }
}

/// Whether `text` repeats [`ECHO_WORDS`] words of `passage` in a row (letters and digits only,
/// any case or punctuation). A passage shorter than that is copied when `text` repeats all of it.
fn copies(passage: &str, text: &str) -> bool {
    let words: Vec<String> = normalize(passage).split(' ').filter(|w| !w.is_empty()).map(String::from).collect();
    let run = words.len().min(ECHO_WORDS);
    if run == 0 {
        return false;
    }
    let hay = format!(" {} ", normalize(text));
    words.windows(run).any(|w| hay.contains(&format!(" {} ", w.join(" "))))
}

const COPIED: &str = "The AI copied your passage word for word. Hearth doesn't keep the passage";

/// The answer → one `documents`/`create` draft: `{kind, title, body, sections}`, where `sections`
/// holds "Words to know" (one `term: meaning` line each) and "Questions" (numbered), each only when
/// it has something, and is left out when both are empty. Every text is checked for placeholder
/// names; `extra` adds fields to `data`.
fn document(kind: &str, t: &Transformed, body: &str, extra: Value) -> CoreResult<Proposal> {
    let title = cut(&required_text("title", &t.title)?, 120);
    no_label("title", &title)?;
    no_label("body", body)?;
    let mut sections: Vec<Value> = vec![];
    let mut words: Vec<String> = vec![];
    for (i, g) in t.glossary.iter().enumerate() {
        let term = required_text(&format!("glossary[{i}].term"), &g.term)?;
        let meaning = required_text(&format!("glossary[{i}].meaning"), &g.meaning)?;
        no_label(&format!("glossary[{i}].term"), &term)?;
        no_label(&format!("glossary[{i}].meaning"), &meaning)?;
        words.push(format!("{term}: {meaning}"));
    }
    if !words.is_empty() {
        sections.push(json!({ "heading": WORDS_TO_KNOW, "body": words.join("\n") }));
    }
    let mut questions: Vec<String> = vec![];
    for (i, q) in t.questions.iter().enumerate() {
        let q = required_text(&format!("questions[{i}]"), q)?;
        no_label(&format!("questions[{i}]"), &q)?;
        questions.push(format!("{}. {q}", i + 1));
    }
    if !questions.is_empty() {
        sections.push(json!({ "heading": QUESTIONS, "body": questions.join("\n") }));
    }
    let mut extra = extra;
    if !sections.is_empty() {
        extra["sections"] = json!(sections);
    }
    Ok(Proposal::document(kind, &title, body, extra))
}

/// Every text of an answer, for the copy check.
fn texts(t: &Transformed) -> Vec<(String, &str)> {
    let mut v: Vec<(String, &str)> = vec![("title".into(), &t.title), ("body".into(), &t.body)];
    for (i, g) in t.glossary.iter().enumerate() {
        v.push((format!("glossary[{i}].meaning"), &g.meaning));
    }
    for (i, q) in t.questions.iter().enumerate() {
        v.push((format!("questions[{i}]"), q));
    }
    v
}

fn level_of(raw: Option<&str>) -> CoreResult<String> {
    let level = raw.map(str::trim).unwrap_or_default();
    if level.chars().count() > LEVEL_MAX {
        return Err(CoreError::invalid("level", format!("Keep the reading level to {LEVEL_MAX} characters")));
    }
    Ok(if level.is_empty() { "school-age".to_string() } else { level.to_string() })
}

impl LeveledText {
    fn mode(c: &Context) -> Mode {
        if c.keep["mode"] == "scaffold" { Mode::Scaffold } else { Mode::Level }
    }
}

#[async_trait]
impl AiFeature for LeveledText {
    fn spec(&self) -> &'static FeatureSpec {
        *LEVELED
    }

    /// No record is read: the prompt is the mode, the level and the passage, D0, with no subjects.
    /// `keep` holds the passage in memory for the copy check; it is never sent or stored.
    async fn context(&self, _ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let r: LeveledReq = parse(input)?;
        let passage = r.passage.trim().to_string();
        let n = passage.chars().count();
        if !(PASSAGE_MIN..=PASSAGE_MAX).contains(&n) {
            return Err(CoreError::invalid(
                "passage",
                format!("Paste a passage of {PASSAGE_MIN} to {PASSAGE_MAX} characters"),
            ));
        }
        let level = level_of(r.level.as_deref())?;
        let prompt = json!({ "mode": r.mode.as_str(), "level": level, "passage": passage });
        let keep = json!({
            "mode": r.mode.as_str(),
            "passage": passage,
            // The plain-text fallback document is a scaffold too in that mode.
            "documentExtra": { "kind": r.mode.kind() },
        });
        Ok(Context::new(prompt, DataClass::D0, vec![], Refs::default()).with_keep(keep))
    }

    /// `level`: the rewrite is the body. `scaffold`: no body (a scaffold never repeats the passage),
    /// 1 to 20 words to know and 3 to 6 questions. Either way, no text may copy the passage.
    async fn drafts(&self, _ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let t = answer(out)?;
        let passage = c.keep["passage"].as_str().unwrap_or_default();
        for (field, text) in texts(&t) {
            if copies(passage, text) {
                return Err(CoreError::invalid(field, COPIED));
            }
        }
        let mode = Self::mode(c);
        let body = match mode {
            Mode::Level => required_text("body", &t.body)?,
            Mode::Scaffold => {
                if !t.body.trim().is_empty() {
                    return Err(CoreError::invalid("body", "Scaffolds don't repeat the passage"));
                }
                if !(1..=20).contains(&t.glossary.len()) {
                    return Err(CoreError::invalid("glossary", "Expected 1 to 20 words to know"));
                }
                if !(3..=6).contains(&t.questions.len()) {
                    return Err(CoreError::invalid("questions", "Expected 3 to 6 questions"));
                }
                SCAFFOLD_BODY.to_string()
            }
        };
        let mut d = document(mode.kind(), &t, &body, json!({}))?;
        let what = match mode {
            Mode::Level => "Leveled text",
            Mode::Scaffold => "Scaffolds",
        };
        d.meta = json!({ "summary": format!("{what}: {}", d.data["title"].as_str().unwrap_or_default()) });
        Ok(vec![d])
    }

    /// A plain answer is kept as one plain document, unless it copies the passage.
    fn check_plain_text(&self, c: &Context, text: &str) -> CoreResult<()> {
        if copies(c.keep["passage"].as_str().unwrap_or_default(), text) {
            return Err(CoreError::invalid("text", COPIED));
        }
        Ok(())
    }
}

/// Trimmed, non-blank, unique (ignoring case), each at most `max` characters, at most `count`.
fn word_list(field: &str, list: &[String], count: usize, max: usize, what: &str) -> CoreResult<Vec<String>> {
    if list.len() > count {
        return Err(CoreError::invalid(field, format!("Up to {count} {what}")));
    }
    let mut out: Vec<String> = vec![];
    for (i, w) in list.iter().enumerate() {
        let w = w.trim();
        if w.is_empty() {
            continue;
        }
        if w.chars().count() > max {
            return Err(CoreError::invalid(format!("{field}[{i}]"), format!("Keep each to {max} characters")));
        }
        if !out.iter().any(|x| x.eq_ignore_ascii_case(w)) {
            out.push(w.to_string());
        }
    }
    Ok(out)
}

#[async_trait]
impl AiFeature for DecodableText {
    fn spec(&self) -> &'static FeatureSpec {
        *DECODABLE
    }

    /// The textbook (household- and student-scoped) or the student, the taught patterns, the typed
    /// sight words, the reader's grade label and this story's number (`materials::round`, keyed by
    /// the textbook or the student). Everything is checked before any model call.
    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let r: DecodableReq = parse(input)?;
        let typed = word_list("patterns", &r.patterns, TYPED_PATTERNS, PATTERN_MAX, "typed patterns")?;
        let sight = word_list("sightWords", &r.sight_words, SIGHT_WORDS, SIGHT_WORD_MAX, "sight words")?;
        let actor = ctx.actor()?;
        let pool = ctx.pool();
        let (student, textbook, mut patterns) = match (&r.textbook_id, &r.student_id) {
            (Some(tb), None) => {
                let tb = textbooks::get(pool, actor, tb).await?;
                let student = students::get_in(pool, actor, &tb.row.student_id).await?;
                // Titles of the lessons marked done, in book order; never one not yet taught.
                let mut taught: Vec<String> = vec![];
                for n in book_order(&structure::nodes(pool, &tb.row.id).await?) {
                    let title = n.title.as_deref().map(str::trim).unwrap_or_default();
                    if n.status != "done" || !MATERIAL_KINDS.contains(&n.kind.as_str()) || title.is_empty() {
                        continue;
                    }
                    let title = cut(title, PATTERN_MAX);
                    taught.retain(|t| !t.eq_ignore_ascii_case(&title));
                    taught.push(title);
                }
                let skip = taught.len().saturating_sub(BOOK_PATTERNS);
                (student, Some(tb.row.id), taught.split_off(skip))
            }
            (None, Some(s)) => (students::get_in(pool, actor, s).await?, None, vec![]),
            _ => return Err(CoreError::invalid("textbookId", "Pick a phonics textbook or a student")),
        };
        for p in typed {
            if !patterns.iter().any(|x| x.eq_ignore_ascii_case(&p)) {
                patterns.push(p);
            }
        }
        if patterns.is_empty() {
            return Err(CoreError::invalid(
                "patterns",
                "Mark the phonics lessons you've taught as done, or type the patterns",
            ));
        }
        let target = textbook.clone().unwrap_or_else(|| student.id.clone());
        let round = materials::round(ctx, self.key(), &target).await?;
        let prompt = json!({
            "patterns": patterns,
            "sightWords": sight,
            "length": r.length.unwrap_or_default().as_str(),
            "level": materials::level(&student),
            "round": round.to_string(),
        });
        // The reader's first name stays in Hearth (the inbox summary); it is never in the prompt.
        let name = student.display_name.split_whitespace().next().unwrap_or_default();
        let keep = json!({
            "targetId": target,
            "studentId": student.id,
            "patterns": patterns,
            "name": cut(name, 40),
        });
        Ok(Context::new(prompt, DataClass::D1, vec![student.id.clone()], Refs::default()).with_keep(keep))
    }

    /// The story is the body (questions, if any, as a section), about the textbook or the student
    /// it was asked for, with the patterns it was written with and the "Check it decodes" warning.
    async fn drafts(&self, _ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let t = answer(out)?;
        let body = required_text("body", &t.body)?;
        let k = &c.keep;
        let mut d = document("decodable_text", &t, &body, json!({ "studentIds": [k["studentId"]] }))?;
        d.target_id = k["targetId"].as_str().map(String::from);
        let title = d.data["title"].as_str().unwrap_or_default().to_string();
        let summary = match k["name"].as_str().filter(|n| !n.is_empty()) {
            Some(name) => format!("Decodable story: {title} ({name})"),
            None => format!("Decodable story: {title}"),
        };
        d.meta = json!({ "patterns": k["patterns"], "warnings": [CHECK_DECODABLE], "summary": summary });
        Ok(vec![d])
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;
    use hearth_core::books::{self, structure::NodeInput};

    use super::*;
    use crate::ai_features::testing::{AiKit, seed_answer_key};
    use crate::commands::proposals::INBOX;

    /// A passage of the parent's own, with a sentence the fixture answers never contain.
    const SENTINEL: &str = "The keeper polished the great brass lamp every single evening before the ships came home.";

    fn passage() -> String {
        format!(
            "The lighthouse stood on a rocky point at the edge of the bay. {SENTINEL} When fog rolled in, \
             he rang a heavy bell so sailors would know where the rocks were hidden."
        )
    }

    fn leveled(mode: &str) -> Value {
        json!({ "passage": passage(), "level": "Grade 2", "mode": mode })
    }

    fn scaffold_reply(body: &str) -> MockReply {
        MockReply::Json(json!({
            "title": "The Lighthouse",
            "body": body,
            "glossary": [
                { "term": "keeper", "meaning": "the person who looks after the lighthouse" },
                { "term": "fog", "meaning": "a thick cloud close to the ground" },
            ],
            "questions": [
                "Where does the lighthouse stand?",
                "What does the keeper do each evening?",
                "Why does he ring the bell?",
            ],
        }))
    }

    /// Every stored text a passage could hide in: drafts, the cache, the AI log and the audit log.
    async fn stored(a: &AiKit) -> String {
        let pool = &a.k.app.pool;
        let q = |sql: &'static str| async move {
            let v: Option<String> = sqlx::query_scalar(sql).fetch_one(pool).await.unwrap();
            v.unwrap_or_default()
        };
        [
            q("SELECT group_concat(payload_json || coalesce(target_id, ''), '\n') FROM ai_draft").await,
            q("SELECT group_concat(output_json, '\n') FROM ai_cache").await,
            q("SELECT group_concat(id || at || actor || coalesce(feature_key, '') || data_class || coalesce(model, '') || outcome || coalesce(provider_label, ''), '\n') FROM ai_call_log").await,
            q("SELECT group_concat(action || coalesce(target, '') || coalesce(detail_json, ''), '\n') FROM audit_log").await,
        ]
        .join("\n")
    }

    async fn data_classes(a: &AiKit) -> Vec<String> {
        sqlx::query_scalar("SELECT data_class FROM ai_call_log ORDER BY rowid").fetch_all(&a.k.app.pool).await.unwrap()
    }

    /// The template check: a leveled rewrite lands in the guardian's drafts inbox as one pending
    /// `documents` draft; nothing changes before or after accept. D0, with no student.
    #[tokio::test]
    async fn leveled_text_lands_in_the_drafts_inbox() {
        let a = AiKit::new("leveled_text").await;
        let before = a.live_counts().await;
        let out = a.run(&a.k.guardian, "leveled_text", leveled("level")).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"]);
        let drafts = a.pending("leveled_text").await;
        assert_eq!(drafts.len(), 1, "{drafts:#?}");
        let d = &drafts[0];
        assert_eq!(out["draftIds"], json!([d["id"]]));
        assert_eq!(out["summary"], "Leveled text: The Lighthouse (easier)");
        assert!(d["source"] == "ai" && d["promptVersion"] == "leveled_text@1");
        assert_eq!((d["targetType"].as_str(), d["payload"]["op"].as_str()), (Some("documents"), Some("create")));
        assert!(d["targetId"].is_null());
        let data = &d["payload"]["data"];
        assert_eq!(data["kind"], "leveled_text");
        assert_eq!(data["title"], "The Lighthouse (easier)");
        assert!(data["body"].as_str().unwrap().starts_with("A lighthouse stands"), "{data}");
        assert!(data.get("sections").is_none(), "no words or questions: no sections");
        assert!(d["payload"]["meta"]["warnings"].is_null(), "{}", d["payload"]["meta"]);
        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");

        // The model saw the mode, the level and the passage (fenced as data); nothing else.
        let sent = a.sent();
        for want in ["for a Grade 2 reader", r#"The mode is \"level\""#, r"<data>\nThe lighthouse stood"] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }
        for never in ["Eli", "June", a.k.eli.as_str(), "Sample Math"] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        assert_eq!(data_classes(&a).await, ["D0"]);

        // Accepting keeps the text for the guardian; no record changes.
        a.k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap();
        assert!(a.pending("leveled_text").await.is_empty());
        assert_eq!(a.live_counts().await, before);
    }

    /// The context reads no record: no subjects, D0, and the passage only in `keep` (never sent
    /// anywhere but the prompt).
    #[tokio::test]
    async fn leveled_text_context_has_no_subjects() {
        let a = AiKit::new("leveled_text").await;
        let ctx = Ctx::new(a.k.app.clone(), Some(a.k.guardian.clone()), None);
        let c = LeveledText.context(&ctx, leveled("scaffold")).await.unwrap();
        assert!(c.subjects.is_empty());
        assert_eq!(c.class, DataClass::D0);
        assert_eq!(c.prompt, json!({ "mode": "scaffold", "level": "Grade 2", "passage": passage() }));
        assert_eq!(c.keep["documentExtra"], json!({ "kind": "scaffolded_text" }));
        let plain = LeveledText.context(&ctx, json!({ "passage": passage(), "mode": "level" })).await.unwrap();
        assert_eq!(plain.prompt["level"], "school-age", "an empty level is never null");
    }

    /// Scaffold mode: "Words to know" and "Questions" around the guardian's own copy; the passage
    /// is not repeated.
    #[tokio::test]
    async fn scaffold_mode_adds_words_and_questions() {
        let mut a = AiKit::new("leveled_text").await;
        a.mock_with(|m| m.on("leveled_text@1", [scaffold_reply("")]));
        let out = a.run(&a.k.guardian, "leveled_text", leveled("scaffold")).await.unwrap();
        assert_eq!(out["summary"], "Scaffolds: The Lighthouse");
        let drafts = a.pending("leveled_text").await;
        assert_eq!(drafts.len(), 1);
        assert_eq!(
            drafts[0]["payload"]["data"],
            json!({
                "kind": "scaffolded_text",
                "title": "The Lighthouse",
                "body": SCAFFOLD_BODY,
                "sections": [
                    { "heading": "Words to know", "body": "keeper: the person who looks after the lighthouse\nfog: a thick cloud close to the ground" },
                    { "heading": "Questions", "body": "1. Where does the lighthouse stand?\n2. What does the keeper do each evening?\n3. Why does he ring the bell?" },
                ],
            })
        );
        assert!(a.sent().contains(r#"The mode is \"scaffold\""#));
    }

    /// The passage is never stored: not by a rewrite, not by a scaffold that echoes it (refused),
    /// not by a rewrite or a plain answer that copies it (refused); and no draft, cache entry, AI
    /// log row or audit row holds it.
    #[tokio::test]
    async fn passage_is_never_stored() {
        let mut a = AiKit::new("leveled_text").await;
        a.run(&a.k.guardian, "leveled_text", leveled("level")).await.unwrap();
        assert_eq!(a.pending("leveled_text").await.len(), 1);

        let copy =
            MockReply::Json(json!({ "title": "The Lighthouse", "body": passage(), "glossary": [], "questions": [] }));
        let refusals = [
            ("scaffold", scaffold_reply(SENTINEL), "output.body", "don't repeat the passage"),
            ("level", copy, "output.body", "copied your passage"),
            (
                "level",
                MockReply::InvalidJson(format!("Here it is: {}", passage())),
                "output.text",
                "copied your passage",
            ),
            (
                "scaffold",
                MockReply::InvalidJson(format!("Words to know: keeper. {SENTINEL} When fog rolled in")),
                "output.text",
                "copied",
            ),
        ];
        for (i, (mode, reply, field, words)) in refusals.into_iter().enumerate() {
            a.mock_with(|m| m.on("leveled_text@1", [reply]));
            let e = a
                .run(
                    &a.k.guardian,
                    "leveled_text",
                    json!({ "passage": passage(), "level": format!("Grade {}", i + 3), "mode": mode }),
                )
                .await
                .unwrap_err();
            let msg = e.to_string();
            assert!(matches!(e, CoreError::Unavailable(_)), "case {i}: {e:?}");
            assert!(msg.contains(field) && msg.contains(words), "case {i}: {msg}");
            assert_eq!(a.count("ai_draft").await, 1, "case {i}: nothing new stored");
        }
        let all = stored(&a).await;
        assert!(!all.is_empty());
        for never in [SENTINEL, "rocky point at the edge of the bay", "brass lamp every single evening"] {
            assert!(!all.contains(never), "{never} was stored");
        }
        assert!(a.sent().contains("brass lamp every single evening"), "it was sent to the model");
    }

    /// The request names no book: a textbook (or any other) field is refused before any model
    /// call, as are a passage too short or too long and a long level.
    #[tokio::test]
    async fn leveled_text_refuses_a_textbook_id() {
        let a = AiKit::new("leveled_text").await;
        let mut with_book = leveled("level");
        with_book["textbookId"] = json!(a.k.eli_textbook);
        let bad = [
            (with_book, "payload"),
            (json!({ "passage": passage(), "mode": "simplify" }), "payload"),
            (json!({ "passage": "Too short to adapt.", "mode": "level" }), "passage"),
            (json!({ "passage": "x".repeat(PASSAGE_MAX + 1), "mode": "level" }), "passage"),
            (json!({ "passage": passage(), "level": "x".repeat(41), "mode": "level" }), "level"),
        ];
        for (req, want) in bad {
            let e = a.run(&a.k.guardian, "leveled_text", req.clone()).await.unwrap_err();
            assert!(matches!(&e, CoreError::Invalid { field, .. } if field == want), "{req}: {e:?}");
        }
        assert_eq!(a.count("ai_call_log").await, 0, "nothing was sent or logged");
        assert!(a.requests().is_empty());
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// The fallback: an answer that isn't JSON becomes one plain document (a scaffold in that
    /// mode), marked as plain text and not cached.
    #[tokio::test]
    async fn text_fallback_is_one_plain_document() {
        let mut a = AiKit::new("leveled_text").await;
        a.mock_with(|m| m.on("leveled_text@1", [MockReply::InvalidJson("A lighthouse keeps ships safe.".into())]));
        let out = a.run(&a.k.guardian, "leveled_text", leveled("level")).await.unwrap();
        assert_eq!(out["draftIds"].as_array().unwrap().len(), 1);
        let d = &a.pending("leveled_text").await[0];
        assert_eq!(d["targetType"], "documents");
        assert_eq!(
            d["payload"]["data"],
            json!({ "kind": "leveled_text", "title": "Leveled text", "body": "A lighthouse keeps ships safe." })
        );
        assert_eq!(d["payload"]["meta"]["unstructured"], json!(true));
        assert_eq!(a.count("ai_cache").await, 0, "a plain-text answer is not reused");

        a.run(&a.k.guardian, "leveled_text", leveled("scaffold")).await.unwrap();
        let drafts = a.pending("leveled_text").await;
        assert_eq!(drafts.len(), 2);
        assert!(drafts.iter().any(|d| d["payload"]["data"]["kind"] == "scaffolded_text"), "{drafts:#?}");
    }

    /// A co-teacher may adapt a passage (an adult feature) and learns only that a draft waits.
    #[tokio::test]
    async fn leveled_text_for_a_coteacher_goes_to_the_inbox() {
        let a = AiKit::new("leveled_text").await;
        let out = a.run(&a.k.coteacher, "leveled_text", leveled("level")).await.unwrap();
        assert_eq!(out, json!({ "status": "pending", "where": INBOX, "count": 1 }));
        let student = a.k.student_actor(&a.k.eli);
        let e = a.run(&student, "leveled_text", leveled("level")).await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    }

    /// June's phonics book: "Short a" (chapter, done), "Digraph sh" (section, done) and "Vowel team
    /// ee" (lesson step, not yet taught), plus an untitled done section. Returns the textbook id.
    async fn phonics(a: &AiKit) -> String {
        let pool = &a.k.app.pool;
        let tb = books::textbooks::add(
            pool,
            &a.k.guardian,
            books::textbooks::TextbookInput {
                book: Some(books::BookInput {
                    title: "Sample Phonics 1".into(),
                    kind: "textbook".into(),
                    ..Default::default()
                }),
                student_id: a.k.june.clone(),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .row
        .id;
        let node = |parent: Option<String>, kind: &str, pos: i64, title: Option<&str>, status: &str| NodeInput {
            id: None,
            textbook_id: tb.clone(),
            parent_id: parent,
            kind: kind.into(),
            position: Some(pos),
            number: Some(pos.to_string()),
            title: title.map(String::from),
            numbering: None,
            problem_count: None,
            page_from: None,
            page_to: None,
            status: Some(status.into()),
        };
        let ch =
            structure::upsert(pool, &a.k.guardian, node(None, "chapter", 1, Some("Short a"), "done")).await.unwrap();
        for (pos, kind, title, status) in [
            (1, "section", Some("Digraph sh"), "done"),
            (2, "section", None, "done"),
            (3, "lesson_step", Some("Vowel team ee"), "todo"),
        ] {
            structure::upsert(pool, &a.k.guardian, node(Some(ch.id.clone()), kind, pos, title, status)).await.unwrap();
        }
        tb
    }

    /// The template check: a decodable story from the taught patterns lands in the drafts inbox as
    /// one pending document about the textbook, with the patterns and "Check it decodes"; lessons
    /// not yet taught, names, ids and the answer key are never sent.
    #[tokio::test]
    async fn decodable_text_lands_in_the_drafts_inbox() {
        let a = AiKit::new("decodable_text").await;
        let tb = phonics(&a).await;
        seed_answer_key(&a.k, &tb, &[("1.1", "ZEBRA-42")]).await;
        let before = a.live_counts().await;
        let req = json!({ "textbookId": tb, "patterns": ["-ck"], "sightWords": ["the", " is ", "the"] });
        let out = a.run(&a.k.guardian, "decodable_text", req).await.unwrap();
        assert_eq!(out["summary"], "Decodable story: Sam and the Cap (June)");
        let drafts = a.pending("decodable_text").await;
        assert_eq!(drafts.len(), 1);
        let d = &drafts[0];
        assert!(d["source"] == "ai" && d["promptVersion"] == "decodable_text@1");
        assert_eq!((d["targetType"].as_str(), d["targetId"].as_str()), (Some("documents"), Some(tb.as_str())));
        assert_eq!(
            d["payload"]["data"],
            json!({
                "kind": "decodable_text",
                "title": "Sam and the Cap",
                "body": "Sam has a cap. The cap is red. Sam sits on a mat with his cap. Sam is glad.",
                "studentIds": [a.k.june],
                "sections": [{ "heading": "Questions", "body": "1. What does Sam have?\n2. What color is the cap?" }],
            })
        );
        let meta = &d["payload"]["meta"];
        assert_eq!(meta["patterns"], json!(["Short a", "Digraph sh", "-ck"]));
        assert_eq!(meta["warnings"], json!([CHECK_DECODABLE]));
        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");

        let sent = a.sent();
        for want in ["Short a", "Digraph sh", "-ck", "for a school-age reader", "This is story 1", "a short story"] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }
        assert!(sent.contains(r#"\"the\",\n  \"is\"\n]"#), "sight words trimmed and deduped: {sent}");
        for never in ["Vowel team ee", "June", "Eli", a.k.june.as_str(), tb.as_str(), "ZEBRA-42", "Sample Phonics"] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        assert_eq!(data_classes(&a).await, ["D1"]);

        a.k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap();
        assert_eq!(a.live_counts().await, before, "accepting a story changes no record");

        // After a discard, the next story is a new one (a new prompt, a real model call).
        let again = a.run(&a.k.guardian, "decodable_text", json!({ "textbookId": tb })).await.unwrap();
        a.k.guardian("draft.discard", json!({ "id": again["draftIds"][0] })).await.unwrap();
        a.run(&a.k.guardian, "decodable_text", json!({ "textbookId": tb })).await.unwrap();
        let last = serde_json::to_string(a.requests().last().unwrap()).unwrap();
        assert!(last.contains("This is story 2"), "{last}");
    }

    /// Typed patterns for a student, with no textbook: the story is about the student.
    #[tokio::test]
    async fn decodable_text_from_typed_patterns() {
        let a = AiKit::new("decodable_text").await;
        let req = json!({ "studentId": a.k.june, "patterns": ["short a", "Short A", "-at"], "length": "medium" });
        a.run(&a.k.guardian, "decodable_text", req).await.unwrap();
        let d = &a.pending("decodable_text").await[0];
        assert_eq!(d["targetId"], json!(a.k.june));
        assert_eq!(d["payload"]["meta"]["patterns"], json!(["short a", "-at"]));
        assert!(a.sent().contains("a medium story"));
    }

    /// Nothing taught and nothing typed is refused before any model call, as are both ids, neither,
    /// too many patterns and an unknown field.
    #[tokio::test]
    async fn decodable_text_without_patterns_is_refused() {
        let a = AiKit::new("decodable_text").await;
        let bad = [
            (json!({ "textbookId": a.k.eli_textbook }), "patterns"),
            (json!({ "studentId": a.k.june }), "patterns"),
            (json!({ "studentId": a.k.june, "patterns": ["  "] }), "patterns"),
            (json!({ "studentId": a.k.june, "textbookId": a.k.eli_textbook, "patterns": ["-at"] }), "textbookId"),
            (json!({ "patterns": ["-at"] }), "textbookId"),
            (json!({ "studentId": a.k.june, "patterns": vec!["-at"; TYPED_PATTERNS + 1] }), "patterns"),
            (json!({ "studentId": a.k.june, "patterns": ["x".repeat(61)] }), "patterns[0]"),
            (json!({ "studentId": a.k.june, "patterns": ["-at"], "length": "long" }), "payload"),
            (json!({ "studentId": a.k.june, "patterns": ["-at"], "bookText": "…" }), "payload"),
        ];
        for (req, want) in bad {
            let e = a.run(&a.k.guardian, "decodable_text", req.clone()).await.unwrap_err();
            assert!(matches!(&e, CoreError::Invalid { field, .. } if field == want), "{req}: {e:?}");
        }
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// A story that uses a placeholder name is refused whole (the child would see it).
    #[tokio::test]
    async fn decodable_text_refuses_placeholder_names() {
        let mut a = AiKit::new("decodable_text").await;
        a.mock_with(|m| {
            m.on(
                "decodable_text@1",
                [MockReply::Json(json!({
                    "title": "The Cap", "body": "Student A has a cap.", "glossary": [], "questions": [],
                }))],
            )
        });
        let e = a.run(&a.k.guardian, "decodable_text", json!({ "studentId": a.k.june, "patterns": ["-ap"] })).await;
        let msg = e.unwrap_err().to_string();
        assert!(msg.contains("output.body") && msg.contains("Student A"), "{msg}");
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// Another household's textbook or student is NotFound before anything is sent, and stores no
    /// draft.
    #[tokio::test]
    async fn decodable_text_refuses_another_households_ids() {
        let mut a = AiKit::new("decodable_text").await;
        let tb = phonics(&a).await;
        let b = a.other_household("decodable_text").await;
        for req in [json!({ "textbookId": tb }), json!({ "studentId": a.k.june, "patterns": ["-at"] })] {
            let e = a.run(&b, "decodable_text", req.clone()).await.unwrap_err();
            assert!(matches!(e, CoreError::NotFound(_)), "{req}: {e:?}");
        }
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);
    }

    #[test]
    fn copying_is_a_long_run_of_the_passages_words() {
        let p = passage();
        assert!(
            copies(&p, &format!("Intro. {} When, fog rolled in!", SENTINEL.to_uppercase())),
            "case and punctuation don't hide it"
        );
        assert!(!copies(&p, SENTINEL), "one sentence of 15 words is not a copy");
        assert!(!copies(&p, "The keeper polished the lamp each evening."));
        let short = "The cat sat on the mat by the warm red door.";
        assert!(copies(short, "Here: the cat sat on the mat, by the warm red door!"), "all of a short passage");
        assert!(!copies(short, "A cat sat on a mat by a warm red door."));
        assert!(!copies("", "anything"));
    }
}
