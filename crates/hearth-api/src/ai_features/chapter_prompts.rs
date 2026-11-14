//! S329 · Comprehension questions and narration prompts (`comprehension_questions`, D1, and
//! `narration_prompts`, D0 raised to D1; small tier, adult): "Chapter questions (AI)" and
//! "Narration prompts (AI)" on a reading-now card of the Books → Reading tab, for one chapter of the
//! book a student is reading.
//!
//! The model sees only the book's title (and author, when the family recorded one), the chapter
//! number and the title the parent typed (through a data fence), the reader's grade label (never a
//! name, an age or the date of birth), oral or written, and which set this is
//! (`materials::round_where`, counted per chapter). Never an id, a reading log, a minute or a note.
//! Hearth stores no book text, so none can be sent, and the template forbids quoting the book.
//!
//! No student name is in the prompt, so two children of the same grade label reading the same
//! chapter send the same prompt and share one cache entry (AI_INTEGRATION §4.4's own example); the
//! framework's dedupe compares the mapped drafts, so each child still gets a draft for their own
//! reading entry. A repeat while the draft is pending, or after it was accepted, is a cache hit and
//! returns the same draft (the S329 Check); after a discard, that chapter's next set is a new prompt.
//!
//! The answer becomes one pending `reading_checks`/`create` draft on the entry, checked now as
//! `reading.addCheck` checks it (`proposals::reading_check`), with the check's prompt built in code
//! from the model's questions. Nothing changes until the guardian accepts; then the student sees
//! the check on their reading entry.

use std::sync::LazyLock;

use async_trait::async_trait;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::books::{self, reading};
use hearth_core::{CoreError, CoreResult, students};
use serde::Deserialize;
use serde_json::{Value, json};

use super::common::cut;
use super::materials;
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::{self, Proposal, at, required_text};
use crate::registry::parse;

pub struct ComprehensionQuestions;
pub struct NarrationPrompts;

static QUESTIONS: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("comprehension_questions").expect("comprehension_questions is in FEATURES"));
static NARRATION: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("narration_prompts").expect("narration_prompts is in FEATURES"));

/// The highest chapter number a request may name.
pub const MAX_CHAPTER: u32 = 500;
/// The longest chapter title the parent may type (input schemas: `"maxLength": 120`).
const CHAPTER_TITLE_MAX: usize = 120;
/// The longest "title by authors" a prompt carries (input schemas: `"maxLength": 300`).
const BOOK_MAX: usize = 300;
/// Set in `meta.warnings` when the model said it doesn't know the chapter ("General questions").
pub const GENERAL: &str = "general_questions";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct QuestionsReq {
    /// One of the household's reading entries.
    entry_id: String,
    chapter: u32,
    #[serde(default)]
    chapter_title: Option<String>,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Oral,
    Written,
}

impl Mode {
    fn as_str(self) -> &'static str {
        match self {
            Mode::Oral => "oral",
            Mode::Written => "written",
        }
    }
    /// The comprehension check kind the student answers in.
    fn kind(self) -> &'static str {
        match self {
            Mode::Oral => "narration_audio",
            Mode::Written => "narration_text",
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NarrationReq {
    entry_id: String,
    chapter: u32,
    #[serde(default)]
    chapter_title: Option<String>,
    mode: Mode,
}

/// The shared context: the entry (household-scoped), its book and reader, the chapter, and this
/// chapter's set number. `prompt` has every placeholder both templates share; `keep` has what the
/// mapper needs.
async fn chapter(
    ctx: &Ctx,
    key: &str,
    entry_id: &str,
    chapter: u32,
    chapter_title: Option<&str>,
) -> CoreResult<(Value, Vec<String>, Value)> {
    if !(1..=MAX_CHAPTER).contains(&chapter) {
        return Err(CoreError::invalid("chapter", format!("Pick a chapter from 1 to {MAX_CHAPTER}")));
    }
    let title = chapter_title.map(str::trim).unwrap_or_default();
    if title.chars().count() > CHAPTER_TITLE_MAX {
        return Err(CoreError::invalid(
            "chapterTitle",
            format!("Keep the chapter title to {CHAPTER_TITLE_MAX} characters"),
        ));
    }
    let actor = ctx.actor()?;
    let pool = ctx.pool();
    // Household-scoped: another household's entry is NotFound before anything else is read.
    let e = reading::get_entry(pool, actor, entry_id).await?;
    let b = books::get(pool, &actor.household_id, &e.book_id).await?;
    let student = students::get_in(pool, actor, &e.student_id).await?;
    let authors = b.authors.as_deref().map(str::trim).filter(|a| !a.is_empty());
    let book = match authors {
        Some(a) => format!("{} by {a}", b.title.trim()),
        None => b.title.trim().to_string(),
    };
    let n = chapter as i64;
    let round = materials::round_where(ctx, key, &e.id, |meta| meta["chapter"].as_i64() == Some(n)).await?;
    let prompt = json!({
        "book": cut(&book, BOOK_MAX),
        "chapter": chapter.to_string(),
        "chapterTitle": title,
        "level": materials::level(&student),
        "round": round.to_string(),
    });
    // The reader's first name stays in Hearth (the inbox summary), so two children's drafts for the
    // same chapter can be told apart; it is never in the prompt.
    let name = student.display_name.split_whitespace().next().unwrap_or_default();
    let keep = json!({
        "entryId": e.id,
        "chapter": chapter,
        "book": cut(b.title.trim(), BOOK_MAX),
        "name": cut(name, 40),
    });
    Ok((prompt, vec![student.id.clone()], keep))
}

/// The model's items for one list: trimmed, not blank, and free of placeholder names (the prompt
/// names no student, so a "Student A" would reach the child unrestored; materials C1).
fn items(field: &str, list: &[String]) -> CoreResult<Vec<String>> {
    let out = list
        .iter()
        .enumerate()
        .map(|(i, q)| required_text("text", q).map_err(|e| at(field, i, e)))
        .collect::<CoreResult<Vec<String>>>()?;
    let refs: Vec<&str> = out.iter().map(String::as_str).collect();
    materials::no_labels(field, &refs)?;
    Ok(out)
}

/// "Heading\n1. …\n2. …"
fn numbered(heading: &str, list: &[String]) -> String {
    let lines: Vec<String> = list.iter().enumerate().map(|(i, q)| format!("{}. {q}", i + 1)).collect();
    format!("{heading}\n{}", lines.join("\n"))
}

/// One `reading_checks` draft on the entry in `keep`, with `meta.chapter`, a summary for the inbox
/// and, when the model didn't know the chapter, the "General questions" warning.
async fn check_draft(
    ctx: &Ctx,
    keep: &Value,
    kind: &str,
    prompt: String,
    what: &str,
    knows: bool,
) -> CoreResult<Vec<Proposal>> {
    let entry = keep["entryId"].as_str().unwrap_or_default();
    let chapter = keep["chapter"].as_i64().unwrap_or_default();
    let book = keep["book"].as_str().unwrap_or_default();
    let summary = match keep["name"].as_str().filter(|n| !n.is_empty()) {
        Some(name) => format!("Chapter {chapter} {what}: {book} ({name})"),
        None => format!("Chapter {chapter} {what}: {book}"),
    };
    let mut meta = json!({ "chapter": chapter, "summary": summary });
    if !knows {
        meta["warnings"] = json!([GENERAL]);
    }
    let data = json!({ "entryId": entry, "kind": kind, "prompt": prompt });
    Ok(vec![proposals::reading_check(ctx, data, meta).await?])
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QuestionsOut {
    knows_chapter: bool,
    literal: Vec<String>,
    inferential: Vec<String>,
    evaluative: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NarrationOut {
    knows_chapter: bool,
    prompts: Vec<String>,
    #[serde(default)]
    discussion: Vec<String>,
}

#[async_trait]
impl AiFeature for ComprehensionQuestions {
    fn spec(&self) -> &'static FeatureSpec {
        *QUESTIONS
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let r: QuestionsReq = parse(input)?;
        let (prompt, subjects, keep) =
            chapter(ctx, self.key(), &r.entry_id, r.chapter, r.chapter_title.as_deref()).await?;
        Ok(Context::new(prompt, DataClass::D1, subjects, Refs::default()).with_keep(keep))
    }

    /// The questions, grouped as the check's prompt: "Remember" (literal), "Think" (inferential)
    /// and "What do you think?" (evaluative), numbered. The entry and chapter come from code.
    async fn drafts(&self, ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let a: QuestionsOut = serde_json::from_value(out.clone())
            .map_err(|_| CoreError::invalid("literal", "The answer isn't a set of questions"))?;
        let parts = [
            numbered("Remember", &items("literal", &a.literal)?),
            numbered("Think", &items("inferential", &a.inferential)?),
            numbered("What do you think?", &items("evaluative", &a.evaluative)?),
        ];
        check_draft(ctx, &c.keep, "questions", parts.join("\n\n"), "questions", a.knows_chapter).await
    }
}

#[async_trait]
impl AiFeature for NarrationPrompts {
    fn spec(&self) -> &'static FeatureSpec {
        *NARRATION
    }

    /// The spec and template are D0; a household's book title is sent, so the call is D1 (the
    /// gateway takes the higher of the two).
    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let r: NarrationReq = parse(input)?;
        let (mut prompt, subjects, mut keep) =
            chapter(ctx, self.key(), &r.entry_id, r.chapter, r.chapter_title.as_deref()).await?;
        prompt["mode"] = json!(r.mode.as_str());
        keep["kind"] = json!(r.mode.kind());
        Ok(Context::new(prompt, DataClass::D1, subjects, Refs::default()).with_keep(keep))
    }

    /// "Tell it back" (the narration prompts) and, when there are any, "Talk about it" (the
    /// discussion questions), numbered. The check's kind follows the mode the parent picked.
    async fn drafts(&self, ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let a: NarrationOut = serde_json::from_value(out.clone())
            .map_err(|_| CoreError::invalid("prompts", "The answer isn't a set of narration prompts"))?;
        let mut text = numbered("Tell it back", &items("prompts", &a.prompts)?);
        let talk = items("discussion", &a.discussion)?;
        if !talk.is_empty() {
            text = format!("{text}\n\n{}", numbered("Talk about it", &talk));
        }
        let kind = c.keep["kind"].as_str().unwrap_or("narration_text");
        check_draft(ctx, &c.keep, kind, text, "narration", a.knows_chapter).await
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;

    use super::*;
    use crate::ai_features::testing::{AiKit, local_today, seed_answer_key};

    fn input(a: &AiKit, chapter: u32) -> Value {
        json!({ "entryId": a.k.eli_reading, "chapter": chapter })
    }

    /// The text of the latest request sent to the model.
    fn last_sent(a: &AiKit) -> String {
        serde_json::to_string(a.requests().last().expect("a request")).unwrap()
    }

    async fn checks_on(a: &AiKit, entry: &str) -> Vec<Value> {
        let v = a.k.guardian("reading.checks", json!({ "entryId": entry })).await.unwrap();
        v.as_array().unwrap().clone()
    }

    /// June starts Eli's book, "Treasure Island". Returns her reading entry.
    async fn june_reads_the_same_book(a: &AiKit) -> String {
        let today = hearth_core::time::format_date(local_today(&a.k).await);
        let r =
            a.k.guardian(
                "reading.start",
                json!({ "studentId": a.k.june, "bookId": a.k.book, "startedOn": today, "readTogether": false }),
            )
            .await
            .unwrap();
        r["id"].as_str().unwrap().to_string()
    }

    /// The template check: chapter questions land in the guardian's drafts inbox as one pending
    /// `reading_checks` draft on the entry; nothing changes until the guardian accepts, and
    /// accepting adds the check through `reading.addCheck`.
    #[tokio::test]
    async fn comprehension_questions_lands_in_the_drafts_inbox() {
        let a = AiKit::new("comprehension_questions").await;
        seed_answer_key(&a.k, &a.k.eli_textbook, &[("1.1.1", "ZEBRA-42")]).await;
        let before = a.live_counts().await;
        let checks = a.count("comprehension_check").await;
        let out = a.run(&a.k.guardian, "comprehension_questions", input(&a, 3)).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"]);
        let drafts = a.pending("comprehension_questions").await;
        assert_eq!(drafts.len(), 1, "{drafts:#?}");
        let d = &drafts[0];
        assert_eq!(out["draftIds"], json!([d["id"]]));
        assert_eq!(out["summary"], "Chapter 3 questions: Treasure Island (Eli)");
        assert!(d["source"] == "ai" && d["promptVersion"] == "comprehension_questions@1");
        assert_eq!((d["targetType"].as_str(), d["payload"]["op"].as_str()), (Some("reading_checks"), Some("create")));
        assert_eq!(d["targetId"], json!(a.k.eli_reading));
        let data = &d["payload"]["data"];
        assert_eq!(
            data,
            &json!({
                "entryId": a.k.eli_reading,
                "kind": "questions",
                "prompt": "Remember\n1. Who comes to stay at the inn?\n\nThink\n1. Why does the captain watch the road?\n\nWhat do you think?\n1. Would you have opened the sea chest? Why?",
            })
        );
        let meta = &d["payload"]["meta"];
        assert_eq!(meta["chapter"], 3);
        assert!(meta["warnings"].is_null() && meta["groupId"].is_null(), "{meta}");

        // A pending draft changes nothing.
        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");
        assert_eq!(a.count("comprehension_check").await, checks);

        // The model saw the book, the chapter, the level and the set; never a name, an id or a key.
        let sent = a.sent();
        for never in ["Eli", a.k.eli.as_str(), a.k.eli_reading.as_str(), "ZEBRA-42", "2026-11-01"] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        for want in ["Treasure Island", "chapter 3 of the book", "school-age reader", "This is set 1"] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }
        let log: Vec<String> =
            sqlx::query_scalar("SELECT data_class FROM ai_call_log").fetch_all(&a.k.app.pool).await.unwrap();
        assert_eq!(log, ["D1"]);

        // Accepting adds the questions check to Eli's reading entry, through `reading.addCheck`.
        let r = a.k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap();
        assert_eq!(
            (r["result"]["kind"].as_str(), r["result"]["readingEntryId"].as_str()),
            (Some("questions"), Some(a.k.eli_reading.as_str()))
        );
        assert_eq!(a.count("comprehension_check").await, checks + 1);
        let on_entry = checks_on(&a, &a.k.eli_reading).await;
        assert!(on_entry.iter().any(|c| c["kind"] == "questions" && c["prompt"] == data["prompt"]), "{on_entry:#?}");
        assert!(a.pending("comprehension_questions").await.is_empty());
    }

    /// The S329 Check: a second request for the same chapter hits the cache and returns the same
    /// pending draft. A sibling of the same grade label reading the same chapter shares the cache
    /// entry and still gets a draft for her own reading entry. After a discard, that chapter's next
    /// request is a new set (a new prompt, a real model call); other chapters keep set 1.
    #[tokio::test]
    async fn second_request_hits_the_cache() {
        let a = AiKit::new("comprehension_questions").await;
        let first = a.run(&a.k.guardian, "comprehension_questions", input(&a, 3)).await.unwrap();
        let again = a.run(&a.k.guardian, "comprehension_questions", input(&a, 3)).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok", "cache_hit"]);
        assert_eq!(again["draftIds"], first["draftIds"], "the same pending draft, not a copy");
        assert_eq!(a.pending("comprehension_questions").await.len(), 1);
        assert_eq!(a.requests().len(), 1, "one model call");

        let june = june_reads_the_same_book(&a).await;
        let hers =
            a.run(&a.k.guardian, "comprehension_questions", json!({ "entryId": june, "chapter": 3 })).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok", "cache_hit", "cache_hit"], "the same prompt: a cache hit");
        assert_eq!(a.requests().len(), 1);
        assert_ne!(hers["draftIds"], first["draftIds"]);
        let drafts = a.pending("comprehension_questions").await;
        assert_eq!(drafts.len(), 2);
        let june_draft = drafts.iter().find(|d| d["targetId"] == json!(june)).expect("June's own draft");
        assert_eq!(june_draft["payload"]["data"]["entryId"], json!(june));
        assert_eq!(june_draft["id"], hers["draftIds"][0]);
        // The inbox tells the two drafts apart by the reader's first name (never sent).
        assert_eq!(june_draft["payload"]["meta"]["summary"], "Chapter 3 questions: Treasure Island (June)");
        assert!(!a.sent().contains("June"), "{}", a.sent());

        // Eli's set is discarded: chapter 3 asks again with a new set number; chapter 9 is set 1.
        let eli_id = first["draftIds"][0].clone();
        a.k.guardian("draft.discard", json!({ "id": eli_id })).await.unwrap();
        let fresh = a.run(&a.k.guardian, "comprehension_questions", input(&a, 3)).await.unwrap();
        assert_eq!(a.requests().len(), 2, "after a discard, a real model call");
        assert!(last_sent(&a).contains("This is set 2"), "{}", last_sent(&a));
        assert_ne!(fresh["draftIds"], first["draftIds"]);
        a.run(&a.k.guardian, "comprehension_questions", input(&a, 9)).await.unwrap();
        assert!(last_sent(&a).contains("This is set 1"), "a discard on chapter 3 leaves chapter 9 alone");

        // An accepted set is a reason to return the same answer: accepting June's keeps her round.
        a.k.guardian("draft.accept", json!({ "id": hers["draftIds"][0] })).await.unwrap();
        let n = a.requests().len();
        let june_again =
            a.run(&a.k.guardian, "comprehension_questions", json!({ "entryId": june, "chapter": 3 })).await.unwrap();
        assert_eq!(a.requests().len(), n, "still the cached set 1");
        assert_ne!(june_again["draftIds"], hers["draftIds"], "a new pending draft; the accepted one is done");
    }

    /// Narration prompts: oral becomes an audio narration check, written a typed one. The spec and
    /// template are D0; the book title makes the call D1 in the AI log.
    #[tokio::test]
    async fn narration_prompts_lands_in_the_drafts_inbox() {
        let a = AiKit::new("narration_prompts").await;
        let before = a.live_counts().await;
        let checks = a.count("comprehension_check").await;
        let oral = json!({ "entryId": a.k.eli_reading, "chapter": 3, "mode": "oral" });
        let out = a.run(&a.k.guardian, "narration_prompts", oral).await.unwrap();
        let drafts = a.pending("narration_prompts").await;
        assert_eq!(drafts.len(), 1);
        let d = &drafts[0];
        assert_eq!(out["summary"], "Chapter 3 narration: Treasure Island (Eli)");
        assert!(d["source"] == "ai" && d["promptVersion"] == "narration_prompts@1");
        assert_eq!(d["targetType"], "reading_checks");
        let data = &d["payload"]["data"];
        assert_eq!(data["kind"], "narration_audio");
        assert_eq!(
            data["prompt"],
            "Tell it back\n1. Tell back what happened at the inn, in order.\n\nTalk about it\n1. How do you think Jim felt that night?"
        );
        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");
        assert_eq!(a.count("comprehension_check").await, checks);
        let sent = a.sent();
        assert!(sent.contains("narrate it oral") && !sent.contains("Eli"), "{sent}");
        let log: Vec<String> =
            sqlx::query_scalar("SELECT data_class FROM ai_call_log").fetch_all(&a.k.app.pool).await.unwrap();
        assert_eq!(log, ["D1"], "raised from the spec's D0");

        // Written: a typed narration check (another prompt, so another model call).
        let written = json!({ "entryId": a.k.eli_reading, "chapter": 3, "mode": "written" });
        a.run(&a.k.guardian, "narration_prompts", written).await.unwrap();
        let drafts = a.pending("narration_prompts").await;
        assert_eq!(drafts.len(), 2);
        let typed = drafts.iter().find(|d| d["payload"]["data"]["kind"] == "narration_text").expect("written");
        assert_eq!(a.requests().len(), 2);

        // Accepting adds the check (the student narrates in writing).
        let r = a.k.guardian("draft.accept", json!({ "id": typed["id"] })).await.unwrap();
        assert_eq!(r["result"]["kind"], "narration_text");
        assert_eq!(a.count("comprehension_check").await, checks + 1);
    }

    /// The model says it doesn't know the chapter: the draft is stored with "General questions",
    /// so the guardian knows the questions fit any chapter. With no discussion, only "Tell it back".
    #[tokio::test]
    async fn unknown_chapter_is_marked_general() {
        let mut a = AiKit::new("comprehension_questions").await;
        a.mock_with(|m| {
            m.on(
                "comprehension_questions@1",
                [MockReply::Json(json!({
                    "knowsChapter": false,
                    "literal": ["What happens first in this chapter?"],
                    "inferential": ["Why do you think the main character acts this way?"],
                    "evaluative": ["What would you have done?"],
                }))],
            )
        });
        a.run(&a.k.guardian, "comprehension_questions", input(&a, 41)).await.unwrap();
        let d = &a.pending("comprehension_questions").await[0];
        assert_eq!(d["payload"]["meta"]["warnings"], json!([GENERAL]));
        assert_eq!(d["payload"]["meta"]["chapter"], 41);

        let mut n = AiKit::new("narration_prompts").await;
        n.mock_with(|m| {
            m.on(
                "narration_prompts@1",
                [MockReply::Json(
                    json!({ "knowsChapter": true, "prompts": ["Tell what happened."], "discussion": [] }),
                )],
            )
        });
        let req = json!({ "entryId": n.k.eli_reading, "chapter": 2, "mode": "written" });
        n.run(&n.k.guardian, "narration_prompts", req).await.unwrap();
        let d = &n.pending("narration_prompts").await[0];
        assert_eq!(d["payload"]["data"]["prompt"], "Tell it back\n1. Tell what happened.");
        assert!(d["payload"]["meta"]["warnings"].is_null());
    }

    /// The parent's chapter title travels inside a data fence; a placeholder name in an answer
    /// refuses the whole answer (nothing stored, and the refused answer isn't cached).
    #[tokio::test]
    async fn chapter_title_is_data_and_placeholder_names_are_refused() {
        let mut a = AiKit::new("comprehension_questions").await;
        a.mock_with(|m| {
            m.on(
                "comprehension_questions@1",
                [
                    MockReply::Json(json!({
                        "knowsChapter": true,
                        "literal": ["Who comes to the inn?"],
                        "inferential": ["Why is Student A afraid?"],
                        "evaluative": ["Would you stay?"],
                    })),
                    MockReply::Json(json!({
                        "knowsChapter": true,
                        "literal": ["Who comes to the inn?"],
                        "inferential": ["Why is Jim afraid?"],
                        "evaluative": ["Would you stay?"],
                    })),
                ],
            )
        });
        let req = json!({ "entryId": a.k.eli_reading, "chapter": 1, "chapterTitle": "  The Old Sea-dog  " });
        let e = a.run(&a.k.guardian, "comprehension_questions", req.clone()).await.unwrap_err();
        let msg = e.to_string();
        assert!(matches!(e, CoreError::Unavailable(_)), "{e:?}");
        assert!(msg.contains("output.inferential[0].text") && msg.contains("Student A"), "{msg}");
        assert_eq!(a.count("ai_draft").await, 0);
        assert!(a.sent().contains(r"<data>\nThe Old Sea-dog\n</data>"), "{}", a.sent());

        a.run(&a.k.guardian, "comprehension_questions", req).await.unwrap();
        assert_eq!(a.requests().len(), 2, "the refused answer was forgotten, so it asked again");
        assert_eq!(a.pending("comprehension_questions").await.len(), 1);
    }

    /// Another household's entry is NotFound before anything is sent; the request is checked before
    /// any model call; a co-teacher (an adult feature) may ask and learns only that a draft waits.
    #[tokio::test]
    async fn chapter_prompts_refuse_another_households_ids() {
        let mut a = AiKit::new("comprehension_questions").await;
        let b = a.other_household("comprehension_questions").await;
        let e = a.run(&b, "comprehension_questions", input(&a, 3)).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");

        let bad = [
            (json!({ "entryId": a.k.eli_reading, "chapter": 0 }), "chapter"),
            (json!({ "entryId": a.k.eli_reading, "chapter": 501 }), "chapter"),
            (json!({ "entryId": a.k.eli_reading, "chapter": 2, "chapterTitle": "x".repeat(121) }), "chapterTitle"),
            (json!({ "entryId": a.k.eli_reading, "chapter": 2, "mode": "oral" }), "payload"),
            (json!({ "entryId": a.k.eli_reading, "chapter": 2, "bookText": "…" }), "payload"),
        ];
        for (req, want) in bad {
            let e = a.run(&a.k.guardian, "comprehension_questions", req.clone()).await.unwrap_err();
            assert!(matches!(&e, CoreError::Invalid { field, .. } if field == want), "{req}: {e:?}");
        }
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);

        let out = a.run(&a.k.coteacher, "comprehension_questions", input(&a, 3)).await.unwrap();
        assert_eq!(out, json!({ "status": "pending", "where": proposals::INBOX, "count": 1 }));
        // A student's entry id from a student never reaches here (`ai.run` is adult-only).
        let student = a.k.student_actor(&a.k.eli);
        let e = a.run(&student, "comprehension_questions", input(&a, 3)).await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    }
}
