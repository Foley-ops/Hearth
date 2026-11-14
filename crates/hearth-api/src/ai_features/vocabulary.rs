//! S332 · Vocabulary and flashcards (`vocabulary`, D0, small tier, adult): "Vocabulary and
//! flashcards (AI)" on a chapter, section or lesson step of the Structure page, or for a topic the
//! guardian types on the Gradebook's selected course. The model lists words to learn, each with a
//! plain meaning and one new example sentence; code turns them into a printable card list and, by
//! default, four review assignments on a spaced schedule.
//!
//! The model sees only what the words are for (the part's label, its chapter and the book's title as
//! the family typed them, or the typed topic, fenced as data), the level, how many words and which
//! set this is (`materials::round`). For a part of a book the level is the student's grade label
//! (never a name, an age or the date of birth) and the call is D1 (household structure); for a typed
//! topic the level is the guardian's option or "school-age", nothing about the student is sent and
//! the call stays D0. Hearth stores no book text or problems, so none can be sent; the guardian's
//! private key is never read.
//!
//! **The review dates are code** (`spacing::VOCAB_SPACING`: 1, 3, 7 and 14 days after the list is
//! made, each moved onto a school day by the household's terms and breaks), computed in the context
//! before any model call (materials C16), so a household with no school day ahead learns it without
//! spending a call. The model never chooses a date.
//!
//! The answer's terms are deduped (ignoring case and punctuation) and cut to the count asked for;
//! fewer than 3 different words, a blank field or a placeholder name (the prompt has no name to
//! restore, so the child would see "Student A") refuses the whole answer and nothing is stored. The
//! rest becomes one group of pending drafts about the part (or the course, for a topic): a
//! `vocabulary` document (the cards, printable) and, unless the guardian turned the schedule off, one
//! self-checked `assignments`/`create` per review date whose items are the words, checked when
//! proposed as `assignment.create` will check them. Nothing changes until the guardian accepts.

use std::sync::LazyLock;

use async_trait::async_trait;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::ai::pseudo::leftover_label;
use hearth_core::{CoreError, CoreResult, time};
use serde::Deserialize;
use serde_json::{Value, json};

use super::common::{self, cut};
use super::materials::{self, normalize};
use super::spacing::VOCAB_SPACING;
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::{self, Proposal, required_text};
use crate::registry::parse;

pub struct Vocabulary;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("vocabulary").expect("vocabulary is in FEATURES"));

/// How many words a list may have (the output schema's `maxItems` is the upper bound).
pub const MIN_COUNT: u8 = 5;
pub const MAX_COUNT: u8 = 20;
pub const DEFAULT_COUNT: u8 = 10;
/// Fewer different words than this is not a list worth reviewing: the answer is refused.
pub const MIN_CARDS: usize = 3;
/// The longest level option (input schema `maxLength`).
const LEVEL_MAX: usize = 40;
/// The longest source a prompt carries (input schema `maxLength`).
const SOURCE_MAX: usize = 300;
/// The one step of every review assignment.
pub const REVIEW_STEP: &str = "Say what each word means, then check your card. Tick the ones you knew.";

/// `{nodeId}` (a part of one of the household's textbooks) or `{studentId, courseId, topic}`:
/// exactly one of `nodeId` and `topic`, checked in code. `count` 5 to 20 (10), `level` up to 40
/// characters, `schedule` (true) adds the review assignments.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    #[serde(default)]
    node_id: Option<String>,
    #[serde(default)]
    student_id: Option<String>,
    #[serde(default)]
    course_id: Option<String>,
    #[serde(default)]
    topic: Option<String>,
    #[serde(default)]
    count: Option<u8>,
    #[serde(default)]
    level: Option<String>,
    #[serde(default)]
    schedule: Option<bool>,
}

/// The answer as the output schema shapes it.
#[derive(Deserialize)]
struct VocabOut {
    title: String,
    cards: Vec<Card>,
}

#[derive(Deserialize)]
struct Card {
    term: String,
    meaning: String,
    #[serde(default)]
    example: String,
}

/// A text a child reads never carries a placeholder label.
fn no_label(field: String, s: &str) -> CoreResult<()> {
    match leftover_label(s) {
        Some(l) => Err(CoreError::invalid(field, format!("The AI used a placeholder name ({l})"))),
        None => Ok(()),
    }
}

/// What the words are for, resolved before any model call.
struct About {
    /// The prompt's `source`: the part of the book, or the typed topic.
    source: String,
    level: String,
    class: DataClass,
    subjects: Vec<String>,
    student_id: String,
    /// The course the reviews go into (a textbook part may have none when not scheduled).
    course_id: Option<String>,
    /// What the drafts are about (`target_id`, never applied): the part, or the course.
    target_id: String,
    /// The typed topic, kept in the drafts' `meta.topic` (the round counts by it).
    topic: Option<String>,
    round: i64,
}

/// What the words are for, from the structure: `"1.1 Cells" in "Chapter 1 Life" of "Science 4"`.
fn book_source(label: &str, chapter: &str, book: &str) -> String {
    let s = if chapter.is_empty() || chapter == label {
        format!("\"{label}\" of \"{book}\"")
    } else {
        format!("\"{label}\" in \"{chapter}\" of \"{book}\"")
    };
    cut(&s, SOURCE_MAX)
}

impl Vocabulary {
    async fn build(&self, ctx: &Ctx, r: Req) -> CoreResult<Context> {
        let count = r.count.unwrap_or(DEFAULT_COUNT);
        if !(MIN_COUNT..=MAX_COUNT).contains(&count) {
            return Err(CoreError::invalid("count", format!("Ask for {MIN_COUNT} to {MAX_COUNT} words")));
        }
        let level = r.level.as_deref().map(str::trim).unwrap_or_default().to_string();
        if level.chars().count() > LEVEL_MAX {
            return Err(CoreError::invalid("level", format!("Keep the level to {LEVEL_MAX} characters")));
        }
        let schedule = r.schedule.unwrap_or(true);

        let a = match (&r.node_id, &r.topic) {
            (Some(node), None) => {
                if r.student_id.is_some() || r.course_id.is_some() {
                    return Err(CoreError::invalid(
                        "nodeId",
                        "Pick a part of a book or type a topic for a student, not both",
                    ));
                }
                self.about_node(ctx, node, level, schedule).await?
            }
            (None, Some(topic)) => {
                let student =
                    r.student_id.as_deref().ok_or_else(|| CoreError::invalid("studentId", "Pick a student"))?;
                let course = r.course_id.as_deref().ok_or_else(|| CoreError::invalid("courseId", "Pick a course"))?;
                self.about_topic(ctx, student, course, topic, level).await?
            }
            _ => return Err(CoreError::invalid("nodeId", "Pick a part of a book, or type a topic")),
        };

        // The review dates (code, before any model call): refused here when no school day is ahead.
        let dates: Vec<String> = if schedule {
            common::school_days_after(ctx, &VOCAB_SPACING).await?.into_iter().map(time::format_date).collect()
        } else {
            vec![]
        };
        let prompt = json!({
            "source": a.source,
            "level": a.level,
            "count": count.to_string(),
            "round": a.round.to_string(),
        });
        let keep = json!({
            "studentId": a.student_id,
            "courseId": a.course_id,
            "targetId": a.target_id,
            "topic": a.topic,
            "about": a.topic.clone().unwrap_or_else(|| a.source.clone()),
            "count": count,
            "dates": dates,
        });
        Ok(Context::new(prompt, a.class, a.subjects, Refs::default()).with_keep(keep))
    }

    /// A part of one of the household's textbooks (`materials::skill_from_node`: another
    /// household's node is NotFound). It must have a title (a bare "1.1" tells the model nothing),
    /// and its textbook a course when the reviews are scheduled.
    async fn about_node(&self, ctx: &Ctx, node: &str, level: String, schedule: bool) -> CoreResult<About> {
        let skill = materials::skill_from_node(ctx, node).await?;
        if !skill.titled {
            return Err(CoreError::invalid(
                "nodeId",
                "Give this part of the book a title first, so the AI knows which words to pick",
            ));
        }
        if schedule && skill.course_id.is_none() {
            return Err(CoreError::invalid(
                "nodeId",
                "Link this textbook to a course first, or ask without the review schedule",
            ));
        }
        let round = materials::round(ctx, self.key(), &skill.node_id).await?;
        Ok(About {
            source: book_source(&skill.label, &skill.chapter, &skill.book),
            level: if level.is_empty() { materials::level(&skill.student) } else { level },
            // Household structure (the book's and its parts' titles) raises the call to D1.
            class: DataClass::D1,
            subjects: vec![skill.student.id.clone()],
            student_id: skill.student.id,
            course_id: skill.course_id,
            target_id: skill.node_id,
            topic: None,
            round,
        })
    }

    /// A topic the guardian typed for one of the household's students in one of its courses
    /// (`materials::skill_from_topic`). Nothing about the student is sent: the level is the
    /// guardian's option or "school-age", so the call stays D0 with no subjects.
    async fn about_topic(
        &self,
        ctx: &Ctx,
        student: &str,
        course: &str,
        topic: &str,
        level: String,
    ) -> CoreResult<About> {
        let t = materials::skill_from_topic(ctx, student, course, topic).await?;
        // Only a discarded list of this topic in this course makes the next one a new set.
        let key = normalize(&t.topic);
        let round = materials::round_where(ctx, self.key(), &t.course_id, |m| {
            m["topic"].as_str().is_some_and(|x| normalize(x) == key)
        })
        .await?;
        Ok(About {
            source: cut(&t.topic, SOURCE_MAX),
            level: if level.is_empty() { "school-age".to_string() } else { level },
            class: DataClass::D0,
            subjects: vec![],
            student_id: t.student.id,
            course_id: Some(t.course_id.clone()),
            target_id: t.course_id,
            topic: Some(t.topic),
            round,
        })
    }
}

#[async_trait]
impl AiFeature for Vocabulary {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let r: Req = parse(input)?;
        self.build(ctx, r).await
    }

    /// The deduped words (at most the count asked for, at least [`MIN_CARDS`]) → the card list and,
    /// when scheduled, one review assignment per code-computed date. The student, course, dates,
    /// modes and step come from code; the model's words are only the title and the cards.
    async fn drafts(&self, ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let k = &c.keep;
        let answer: VocabOut = serde_json::from_value(out.clone())
            .map_err(|_| CoreError::invalid("cards", "The answer isn't a word list"))?;
        let title = cut(&required_text("title", &answer.title)?, 120);
        no_label("title".into(), &title)?;

        // Every card is checked (so an error names the model's own index), then deduped.
        let mut cards: Vec<(String, String, String)> = vec![];
        let mut seen: Vec<String> = vec![];
        for (i, card) in answer.cards.iter().enumerate() {
            let term = required_text(&format!("cards[{i}].term"), &card.term)?;
            let meaning = required_text(&format!("cards[{i}].meaning"), &card.meaning)?;
            let example = card.example.trim().to_string();
            no_label(format!("cards[{i}].term"), &term)?;
            no_label(format!("cards[{i}].meaning"), &meaning)?;
            no_label(format!("cards[{i}].example"), &example)?;
            let key = normalize(&term);
            if key.is_empty() {
                return Err(CoreError::invalid(format!("cards[{i}].term"), "This can't be blank"));
            }
            if !seen.contains(&key) {
                seen.push(key);
                cards.push((term, meaning, example));
            }
        }
        cards.truncate(k["count"].as_u64().unwrap_or(DEFAULT_COUNT as u64) as usize);
        if cards.len() < MIN_CARDS {
            return Err(CoreError::invalid(
                "cards",
                format!("Expected at least {MIN_CARDS} different words; got {}", cards.len()),
            ));
        }

        let str_of = |key: &str| k[key].as_str().unwrap_or_default().to_string();
        let (student_id, target, about) = (str_of("studentId"), str_of("targetId"), str_of("about"));
        let course_id = k["courseId"].as_str().map(String::from);
        let mut meta = json!({ "about": about });
        if let Some(t) = k["topic"].as_str() {
            meta["topic"] = json!(t);
        }

        // (1) The cards: a document the guardian keeps and prints (accepting it writes nothing).
        let body = cards.iter().map(|(t, m, _)| format!("{t} — {m}")).collect::<Vec<_>>().join("\n");
        let list: Vec<Value> = cards.iter().map(|(t, m, e)| json!({ "term": t, "meaning": m, "example": e })).collect();
        let mut extra = json!({ "cards": list, "studentIds": [student_id] });
        if let Some(c) = &course_id {
            extra["courseId"] = json!(c);
        }
        let mut doc = Proposal::document("vocabulary", &title, &body, extra);
        doc.target_id = Some(target.clone());
        doc.meta = meta.clone();
        let mut out = vec![doc];

        // (2) The reviews: one self-checked assignment per date code chose, the words as check-off
        // items, no structure node (the book's own analytics stay about the book's own work).
        let dates: Vec<String> = serde_json::from_value(k["dates"].clone()).unwrap_or_default();
        let items: Vec<Value> = cards.iter().map(|(t, _, _)| json!({ "label": t, "answerMode": "checkoff" })).collect();
        for (i, date) in dates.iter().enumerate() {
            let data = json!({
                "courseId": course_id,
                "studentId": student_id,
                "title": format!("Word review {} of {}: {title}", i + 1, dates.len()),
                "steps": [{ "id": "cards", "label": REVIEW_STEP }],
                "answerMode": "checkoff",
                "gradingMode": "self",
                "category": "review",
                "dueDate": date,
                "items": items,
            });
            let mut m = meta.clone();
            m["review"] = json!(i + 1);
            m["dueDates"] = json!([date]);
            let mut p = proposals::assignment_create(ctx, data, m).await?;
            p.target_id = Some(target.clone());
            out.push(p);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use chrono::{Datelike, Duration, NaiveDate, Weekday};
    use hearth_core::ai::mock::MockReply;
    use hearth_core::books::structure;
    use hearth_core::terms::{self, SchoolCalendar};

    use super::*;
    use crate::ai_features::testing::{AiKit, local_today, seed_answer_key};

    /// Kit's `eli_node` (section 1.1 of "Sample Math 5", course "Math 5") gets a title.
    async fn title_node(a: &AiKit, title: &str) {
        let pool = &a.k.app.pool;
        let n = structure::get_node(pool, &a.k.guardian, &a.k.eli_node).await.unwrap();
        structure::upsert(
            pool,
            &a.k.guardian,
            structure::NodeInput {
                id: Some(n.id.clone()),
                textbook_id: n.textbook_id.clone(),
                parent_id: n.parent_id.clone(),
                kind: n.kind.clone(),
                position: Some(n.position),
                number: n.number.clone(),
                title: Some(title.into()),
                numbering: n.numbering.clone(),
                problem_count: n.problem_count,
                page_from: n.page_from,
                page_to: n.page_to,
                status: Some(n.status.clone()),
            },
        )
        .await
        .unwrap();
    }

    /// A Monday-to-Friday term around today with a break from today + 5 to today + 10, so the
    /// 7-day review (and maybe the 3-day one) must move past it. Returns the break.
    async fn term_with_break(a: &AiKit) -> (NaiveDate, NaiveDate) {
        let today = local_today(&a.k).await;
        let f = |d: NaiveDate| time::format_date(d);
        let t = terms::create(
            &a.k.app.pool,
            &a.k.guardian,
            terms::NewTerm {
                name: "Fall".into(),
                start_date: f(today - Duration::days(30)),
                end_date: f(today + Duration::days(60)),
                school_days: Some("MO,TU,WE,TH,FR".into()),
            },
        )
        .await
        .unwrap();
        let (from, to) = (today + Duration::days(5), today + Duration::days(10));
        terms::add_break(&a.k.app.pool, &a.k.guardian, &t.id, "Thanksgiving", &f(from), &f(to)).await.unwrap();
        (from, to)
    }

    async fn kit() -> AiKit {
        let a = AiKit::new("vocabulary").await;
        title_node(&a, "Cells").await;
        a
    }

    fn ctx(a: &AiKit) -> Ctx {
        Ctx::new(a.k.app.clone(), Some(a.k.guardian.clone()), None)
    }

    fn reply(title: &str, terms: &[&str]) -> MockReply {
        let cards: Vec<Value> = terms
            .iter()
            .map(|t| json!({ "term": t, "meaning": "A short meaning.", "example": "You can use it in a sentence." }))
            .collect();
        MockReply::Json(json!({ "title": title, "cards": cards }))
    }

    fn topic_input(a: &AiKit) -> Value {
        json!({ "studentId": a.k.eli, "courseId": a.k.course, "topic": "Cells" })
    }

    async fn log_classes(a: &AiKit) -> Vec<String> {
        sqlx::query_scalar("SELECT data_class FROM ai_call_log ORDER BY rowid").fetch_all(&a.k.app.pool).await.unwrap()
    }

    /// The template check and the S332 Check: a word list for a part of a book lands in the
    /// guardian's drafts inbox as one group (the cards and four review assignments on school days
    /// code chose, 1, 3, 7 and 14 days out, around a break); nothing changes until the guardian
    /// accepts, and accepting the first review creates it through `assignment.create`.
    #[tokio::test]
    async fn vocabulary_lands_in_the_drafts_inbox() {
        let a = kit().await;
        let (break_from, break_to) = term_with_break(&a).await;
        let before = a.live_counts().await;
        let out = a.run(&a.k.guardian, "vocabulary", json!({ "nodeId": a.k.eli_node })).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"], "the one model call is in the AI log");
        let drafts = a.pending("vocabulary").await;
        assert_eq!(drafts.len(), 5, "{drafts:#?}");
        let ids: Vec<Value> = drafts.iter().map(|d| d["id"].clone()).collect();
        assert_eq!(out["draftIds"], json!(ids));
        assert_eq!(out["summary"], "Words for cells");
        assert!(drafts.iter().all(|d| d["source"] == "ai" && d["promptVersion"] == "vocabulary@1"));
        let group = &drafts[0]["payload"]["meta"]["groupId"];
        assert!(group.is_string() && drafts.iter().all(|d| &d["payload"]["meta"]["groupId"] == group));
        assert!(drafts.iter().all(|d| d["targetId"] == json!(a.k.eli_node)), "about the part of the book");
        let kinds: Vec<&str> = drafts.iter().map(|d| d["targetType"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["documents", "assignments", "assignments", "assignments", "assignments"]);
        assert!(drafts.iter().all(|d| d["payload"]["op"] == "create"));

        // (1) The cards: a printable document with each word, its meaning and an example.
        let doc = &drafts[0]["payload"]["data"];
        assert_eq!((doc["kind"].as_str(), doc["title"].as_str()), (Some("vocabulary"), Some("Words for cells")));
        let terms: Vec<&str> = doc["cards"].as_array().unwrap().iter().map(|c| c["term"].as_str().unwrap()).collect();
        assert_eq!(terms, ["cell", "nucleus", "membrane"]);
        assert!(doc["cards"][1]["example"].as_str().unwrap().contains("control room"));
        let body = doc["body"].as_str().unwrap();
        assert!(body.starts_with("cell — The smallest living part") && body.lines().count() == 3, "{body}");
        assert_eq!((doc["studentIds"].clone(), doc["courseId"].clone()), (json!([a.k.eli]), json!(a.k.course)));
        assert!(drafts[0]["payload"]["meta"]["dueDates"].is_null(), "the cards aren't dated");

        // (2) The reviews: due on the school days code computed (recomputed here), strictly
        // increasing, never on a weekend or in the break; self-checked words, no structure node.
        let dates = common::school_days_after(&ctx(&a), &VOCAB_SPACING).await.unwrap();
        let cal = SchoolCalendar::load(&a.k.app.pool, &a.k.guardian.household_id).await.unwrap();
        assert!(dates.windows(2).all(|w| w[0] < w[1]), "{dates:?}");
        for d in &dates {
            assert!(cal.is_school_day(*d) && !matches!(d.weekday(), Weekday::Sat | Weekday::Sun), "{d}");
            assert!(*d < break_from || *d > break_to, "{d} is in the break");
        }
        assert!(dates[2] > break_to, "the 7-day review moved past the break: {dates:?}");
        for (i, d) in drafts[1..].iter().enumerate() {
            let data = &d["payload"]["data"];
            let due = time::format_date(dates[i]);
            assert_eq!(data["dueDate"], due);
            assert_eq!(d["payload"]["meta"]["dueDates"], json!([due]), "the date shows in the inbox");
            assert_eq!(data["title"], format!("Word review {} of 4: Words for cells", i + 1));
            assert_eq!(
                (data["answerMode"].as_str(), data["gradingMode"].as_str(), data["category"].as_str()),
                (Some("checkoff"), Some("self"), Some("review"))
            );
            assert_eq!(data["steps"], json!([{ "id": "cards", "label": REVIEW_STEP }]));
            assert_eq!(
                data["items"],
                json!([
                    { "label": "cell", "answerMode": "checkoff" },
                    { "label": "nucleus", "answerMode": "checkoff" },
                    { "label": "membrane", "answerMode": "checkoff" },
                ])
            );
            assert!(data.get("structureNodeId").is_none() && data.get("pointsPossible").is_none(), "{data}");
        }

        // A pending draft changes nothing.
        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");

        // The model saw the part, its chapter and the book as the family typed them, the level and
        // the options; never a name, an id or a date.
        let sent = a.sent();
        for never in [
            "Eli",
            a.k.eli.as_str(),
            a.k.eli_node.as_str(),
            a.k.eli_textbook.as_str(),
            a.k.course.as_str(),
            &time::format_date(dates[0]),
        ] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        for want in [r#"\"1.1 Cells\" in \"Chapter 1\" of \"Sample Math 5\""#, "List 10 words", "school-age", "set 1"] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }
        assert_eq!(log_classes(&a).await, ["D1"], "a book's structure makes the call D1");

        // Accepting the first review creates it (3 check-off items, self-checked, due as drafted)
        // through `assignment.create`; accepting the cards writes nothing.
        let (assignments, items) = (a.count("assignment").await, a.count("assignment_item").await);
        let r = a.k.guardian("draft.accept", json!({ "id": drafts[1]["id"] })).await.unwrap();
        let made = &r["result"];
        assert_eq!(made["title"], "Word review 1 of 4: Words for cells");
        assert_eq!((made["gradingMode"].as_str(), made["category"].as_str()), (Some("self"), Some("review")));
        assert_eq!(made["dueDate"], time::format_date(dates[0]));
        assert_eq!(made["structureNodeId"], Value::Null);
        let made_items = made["items"].as_array().unwrap();
        assert_eq!(made_items.len(), 3);
        assert!(made_items.iter().all(|i| i["answerMode"] == "checkoff"), "{made_items:?}");
        assert_eq!((a.count("assignment").await, a.count("assignment_item").await), (assignments + 1, items + 3));
        a.k.guardian("draft.accept", json!({ "id": drafts[0]["id"] })).await.unwrap();
        assert_eq!(a.count("assignment").await, assignments + 1, "the cards write nothing");
        assert_eq!(a.pending("vocabulary").await.len(), 3, "the other reviews still wait");
    }

    /// A typed topic sends nothing about the student and logs D0; a part of a book logs D1. The
    /// topic's drafts are about the course, and only a discarded list of that topic makes a new set.
    #[tokio::test]
    async fn vocabulary_topic_is_d0() {
        let a = kit().await;
        let input = json!({ "studentId": a.k.eli, "courseId": a.k.course, "topic": "  Cells  ", "count": 5 });
        a.run(&a.k.guardian, "vocabulary", input).await.unwrap();
        a.run(&a.k.guardian, "vocabulary", json!({ "nodeId": a.k.eli_node, "schedule": false })).await.unwrap();
        assert_eq!(log_classes(&a).await, ["D0", "D1"]);
        let first = a.requests()[0].clone();
        let text = serde_json::to_string(&first).unwrap();
        assert!(text.contains("Cells") && text.contains("List 5 words") && text.contains("school-age"), "{text}");
        assert!(!text.contains("Sample Math 5") && !text.contains("Eli") && !text.contains(&a.k.eli), "{text}");

        // The context itself: D0, no subjects; the guardian's level option is sent as given.
        let c = Vocabulary
            .context(
                &ctx(&a),
                json!({ "studentId": a.k.eli, "courseId": a.k.course, "topic": "Cells", "level": "4th grade" }),
            )
            .await
            .unwrap();
        assert_eq!(c.class, DataClass::D0);
        assert!(c.subjects.is_empty());
        assert_eq!(c.prompt, json!({ "source": "Cells", "level": "4th grade", "count": "10", "round": "1" }));

        // The topic's drafts are about the course and remember the topic; discarding them makes
        // the next "Cells" list set 2, while another topic stays set 1.
        let drafts: Vec<Value> =
            a.pending("vocabulary").await.into_iter().filter(|d| d["targetId"] == json!(a.k.course)).collect();
        assert_eq!(drafts.len(), 5);
        assert!(drafts.iter().all(|d| d["payload"]["meta"]["topic"] == "Cells"));
        for d in &drafts {
            a.k.guardian("draft.discard", json!({ "id": d["id"] })).await.unwrap();
        }
        let again = Vocabulary.context(&ctx(&a), topic_input(&a)).await.unwrap();
        assert_eq!(again.prompt["round"], "2");
        let other = json!({ "studentId": a.k.eli, "courseId": a.k.course, "topic": "Weather" });
        assert_eq!(Vocabulary.context(&ctx(&a), other).await.unwrap().prompt["round"], "1");
    }

    /// With the schedule off, the list is the cards alone: one document, no assignment.
    #[tokio::test]
    async fn vocabulary_without_schedule_is_one_document() {
        let a = kit().await;
        let out =
            a.run(&a.k.guardian, "vocabulary", json!({ "nodeId": a.k.eli_node, "schedule": false })).await.unwrap();
        let drafts = a.pending("vocabulary").await;
        assert_eq!(drafts.len(), 1);
        assert_eq!(out["draftIds"], json!([drafts[0]["id"]]));
        assert_eq!(drafts[0]["targetType"], "documents");
        assert_eq!(drafts[0]["payload"]["data"]["kind"], "vocabulary");
        assert!(drafts[0]["payload"]["meta"]["groupId"].is_null(), "one draft, no group");
        let before = a.count("assignment").await;
        a.k.guardian("draft.accept", json!({ "id": drafts[0]["id"] })).await.unwrap();
        assert_eq!(a.count("assignment").await, before);
    }

    /// Terms are deduped ignoring case and punctuation and cut to the count; fewer than 3 different
    /// words, or a placeholder name anywhere, refuses the whole answer and nothing is stored.
    #[tokio::test]
    async fn vocabulary_dedupes_and_refuses_bad_lists() {
        let mut a = kit().await;
        let placeholder = MockReply::Json(json!({ "title": "Words", "cards": [
            { "term": "cell", "meaning": "A tiny part.", "example": "You have many." },
            { "term": "nucleus", "meaning": "The center.", "example": "Student A looks at it." },
            { "term": "membrane", "meaning": "The skin.", "example": "" },
        ] }));
        a.mock_with(|m| {
            m.on(
                "vocabulary@1",
                [
                    reply("Words", &["Cell", "cell.", "nucleus"]),
                    placeholder,
                    reply("Words", &["cell", "Nucleus", "NUCLEUS", "membrane", "wall", "organ", "tissue"]),
                ],
            )
        });
        let schedule_off = |a: &AiKit| json!({ "nodeId": a.k.eli_node, "schedule": false, "count": 5 });
        let e = a.run(&a.k.guardian, "vocabulary", schedule_off(&a)).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(_)), "{e:?}");
        assert!(
            e.to_string().contains("output.cards") && e.to_string().contains("at least 3 different words; got 2"),
            "{e}"
        );
        let e = a.run(&a.k.guardian, "vocabulary", schedule_off(&a)).await.unwrap_err();
        assert!(e.to_string().contains("output.cards[1].example") && e.to_string().contains("Student A"), "{e}");
        assert_eq!(a.count("ai_draft").await, 0, "nothing stored");

        // Seven terms, one repeated: six different, cut to the five asked for.
        a.run(&a.k.guardian, "vocabulary", schedule_off(&a)).await.unwrap();
        let drafts = a.pending("vocabulary").await;
        let terms: Vec<&str> = drafts[0]["payload"]["data"]["cards"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["term"].as_str().unwrap())
            .collect();
        assert_eq!(terms, ["cell", "Nucleus", "membrane", "wall", "organ"]);
        assert_eq!(a.requests().len(), 3, "each refused answer was forgotten, so each case asked again");
    }

    /// Refused before any model call: an unknown field, both or neither of nodeId and topic, a
    /// count out of range, an untitled part, a student outside the course, and no school day ahead
    /// for the reviews. The answer key is never read or sent.
    #[tokio::test]
    async fn vocabulary_checks_the_request_first() {
        let a = AiKit::new("vocabulary").await;
        let run = |input: Value| a.run(&a.k.guardian, "vocabulary", input);
        let invalid = |r: CoreResult<Value>, want: &str| match r {
            Err(CoreError::Invalid { field, .. }) => assert_eq!(field, want),
            other => panic!("expected Invalid({want}), got {other:?}"),
        };
        invalid(run(json!({ "nodeId": a.k.eli_node, "bookText": "…" })).await, "payload");
        invalid(run(json!({ "nodeId": a.k.eli_node, "topic": "Cells" })).await, "nodeId");
        invalid(run(json!({ "count": 10 })).await, "nodeId");
        invalid(run(json!({ "nodeId": a.k.eli_node, "studentId": a.k.eli })).await, "nodeId");
        invalid(run(json!({ "topic": "Cells", "courseId": a.k.course })).await, "studentId");
        invalid(run(json!({ "topic": "Cells", "studentId": a.k.eli })).await, "courseId");
        invalid(run(json!({ "studentId": a.k.eli, "courseId": a.k.course, "topic": "  " })).await, "topic");
        invalid(run(json!({ "nodeId": a.k.eli_node, "count": 4 })).await, "count");
        invalid(run(json!({ "nodeId": a.k.eli_node, "count": 21 })).await, "count");
        invalid(run(json!({ "nodeId": a.k.eli_node, "level": "x".repeat(41) })).await, "level");
        invalid(run(json!({ "nodeId": a.k.eli_node })).await, "nodeId"); // untitled
        // A course Eli isn't in.
        let art = hearth_core::courses::create(
            &a.k.app.pool,
            &a.k.guardian,
            hearth_core::courses::CourseInput {
                title: "Art".into(),
                grading_scheme: "points".into(),
                student_ids: vec![a.k.june.clone()],
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .row
        .id;
        let e = run(json!({ "studentId": a.k.eli, "courseId": art, "topic": "Cells" })).await.unwrap_err();
        assert!(
            matches!(&e, CoreError::Invalid { field, message } if field == "courseId" && message.contains("Eli isn't in")),
            "{e:?}"
        );
        // Every term has ended: the reviews have no school day, so it is refused before the call;
        // without the schedule the cards alone are still made.
        title_node(&a, "Cells").await;
        let today = local_today(&a.k).await;
        terms::create(
            &a.k.app.pool,
            &a.k.guardian,
            terms::NewTerm {
                name: "Spring".into(),
                start_date: time::format_date(today - Duration::days(120)),
                end_date: time::format_date(today - Duration::days(30)),
                school_days: None,
            },
        )
        .await
        .unwrap();
        invalid(run(json!({ "nodeId": a.k.eli_node })).await, "days");
        assert!(a.requests().is_empty(), "nothing was sent");
        seed_answer_key(&a.k, &a.k.eli_textbook, &[("1.1.1", "ZEBRA-42")]).await;
        run(json!({ "nodeId": a.k.eli_node, "schedule": false })).await.unwrap();
        assert!(!a.sent().contains("ZEBRA-42"));
    }

    /// Another household's part, student or course is NotFound before anything is read or sent; a
    /// co-teacher (an adult feature) may ask, and learns only that drafts wait in the inbox.
    #[tokio::test]
    async fn vocabulary_refuses_another_households_ids() {
        let mut a = kit().await;
        let b = a.other_household("vocabulary").await;
        let e = a.run(&b, "vocabulary", json!({ "nodeId": a.k.eli_node })).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        let e = a.run(&b, "vocabulary", topic_input(&a)).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);

        let out = a.run(&a.k.coteacher, "vocabulary", topic_input(&a)).await.unwrap();
        assert_eq!(out, json!({ "status": "pending", "where": crate::commands::proposals::INBOX, "count": 5 }));
        assert_eq!(a.pending("vocabulary").await.len(), 5);
    }
}
