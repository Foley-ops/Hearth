//! S333 · Interest-based word problems (`word_problems`, D1, small tier, adult): "Word problems (AI)"
//! on a chapter, section or lesson step of the Structure page, or for a topic the guardian types on
//! the Gradebook's selected course. The model writes 3 to 12 original word problems on the skill,
//! each built around one of the interests the guardian set for the student in Settings → AI →
//! Students, with a short answer and the interest it used.
//!
//! The model sees the skill (the part's label, its chapter and the book's title as the family typed
//! them, or the typed topic, fenced as data), the student's grade label (never an age or the date of
//! birth), the student's first name (the gateway masks it to a label and restores it, so a problem
//! may say "Eli's horse"), the interests (fenced as data), the count, the difficulty and which set
//! this is (`materials::round`). Hearth stores no book text or problems, so none can be sent; the
//! guardian's private key is never read. A student with no interests set is refused before any call.
//!
//! Every problem must be original (`materials::original`) and use no other placeholder name
//! (`materials::no_labels`, after the gateway restored the student's); one failing problem refuses
//! the whole answer and nothing is stored. A problem whose interest isn't one of the student's adds
//! the inbox warning `off_interest` (it never blocks). The answer becomes one group of two pending
//! drafts (`materials::practice_drafts`): the assignment (problems as items, graded by the parent,
//! no structure node) and a guardian-only answer sheet. Nothing changes until the guardian accepts.

use std::sync::LazyLock;

use async_trait::async_trait;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::ai::pseudo::leftover_label;
use hearth_core::ai::settings as ai_settings;
use hearth_core::students::Student;
use hearth_core::{CoreError, CoreResult};
use serde::Deserialize;
use serde_json::{Value, json};

use super::common::cut;
use super::materials::{self, PracticeKeep, PracticeOut, Problem, normalize};
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::Proposal;
use crate::registry::parse;

pub struct WordProblems;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("word_problems").expect("word_problems is in FEATURES"));

/// How many problems a set may have (the output schema's `maxItems` is the upper bound).
pub const MIN_COUNT: u8 = 3;
pub const MAX_COUNT: u8 = 12;
pub const DEFAULT_COUNT: u8 = 6;
/// The longest skill a prompt carries (input schema `maxLength`).
const SKILL_MAX: usize = 300;
/// What the gateway sends for a name word it can't give a label (one two people share).
const UNNAMED: &str = "[name]";

#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Difficulty {
    Easier,
    #[default]
    Same,
    Harder,
}

impl Difficulty {
    /// How the prompt says it ("Make them … typical work on that skill").
    fn phrase(self) -> &'static str {
        match self {
            Difficulty::Easier => "easier than",
            Difficulty::Same => "about as hard as",
            Difficulty::Harder => "a little harder than",
        }
    }
}

/// `{nodeId}` (a part of one of the household's textbooks) or `{studentId, courseId, topic}`:
/// exactly one of `nodeId` and `topic`, checked in code. `count` 3 to 12 (6), `difficulty`
/// easier, same (the default) or harder.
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
    difficulty: Difficulty,
}

/// The answer as the output schema shapes it.
#[derive(Deserialize)]
struct WordOut {
    title: String,
    problems: Vec<WordProblem>,
}

#[derive(Deserialize)]
struct WordProblem {
    text: String,
    answer: String,
    interest: String,
}

/// What the problems are about, resolved before any model call.
struct About {
    student: Student,
    course_id: String,
    /// The prompt's `skill`: the part of the book, or the typed topic.
    skill: String,
    /// What the drafts are about (`target_id`, never applied): the part, or the course.
    target_id: String,
    /// The part's label or the topic, for the inbox (`meta.section`).
    section: String,
    /// The typed topic, kept in the drafts' `meta.topic` (the round counts by it).
    topic: Option<String>,
    forbidden: Vec<String>,
    round: i64,
}

/// The skill, from the structure: `"1.1 Fractions" in "Chapter 1" of "Sample Math 5"`.
fn book_skill(label: &str, chapter: &str, book: &str) -> String {
    let s = if chapter.is_empty() || chapter == label {
        format!("\"{label}\" of \"{book}\"")
    } else {
        format!("\"{label}\" in \"{chapter}\" of \"{book}\"")
    };
    cut(&s, SKILL_MAX)
}

impl WordProblems {
    /// A part of one of the household's textbooks (`materials::skill_from_node`: another
    /// household's node is NotFound), titled, whose textbook has a course.
    async fn about_node(&self, ctx: &Ctx, node: &str) -> CoreResult<About> {
        let skill = materials::skill_from_node(ctx, node).await?;
        let course_id = skill
            .course_id
            .clone()
            .ok_or_else(|| CoreError::invalid("nodeId", "Link this textbook to a course first"))?;
        if !skill.titled {
            return Err(CoreError::invalid(
                "nodeId",
                "Give this part of the book a title first, so the AI knows what to practise",
            ));
        }
        let round = materials::round(ctx, self.key(), &skill.node_id).await?;
        Ok(About {
            course_id,
            skill: book_skill(&skill.label, &skill.chapter, &skill.book),
            target_id: skill.node_id.clone(),
            section: skill.label.clone(),
            topic: None,
            forbidden: skill.forbidden.clone(),
            round,
            student: skill.student,
        })
    }

    /// A topic the guardian typed for one of the household's students in one of its courses
    /// (`materials::skill_from_topic`).
    async fn about_topic(&self, ctx: &Ctx, student: &str, course: &str, topic: &str) -> CoreResult<About> {
        let t = materials::skill_from_topic(ctx, student, course, topic).await?;
        // Only a discarded set on this topic in this course makes the next one a new set.
        let key = normalize(&t.topic);
        let round = materials::round_where(ctx, self.key(), &t.course_id, |m| {
            m["topic"].as_str().is_some_and(|x| normalize(x) == key)
        })
        .await?;
        Ok(About {
            skill: cut(&t.topic, SKILL_MAX),
            target_id: t.course_id.clone(),
            section: t.topic.clone(),
            forbidden: vec![t.topic.clone()],
            topic: Some(t.topic),
            course_id: t.course_id,
            round,
            student: t.student,
        })
    }
}

#[async_trait]
impl AiFeature for WordProblems {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let r: Req = parse(input)?;
        let count = r.count.unwrap_or(DEFAULT_COUNT);
        if !(MIN_COUNT..=MAX_COUNT).contains(&count) {
            return Err(CoreError::invalid("count", format!("Ask for {MIN_COUNT} to {MAX_COUNT} problems")));
        }
        let a = match (&r.node_id, &r.topic) {
            (Some(node), None) => {
                if r.student_id.is_some() || r.course_id.is_some() {
                    return Err(CoreError::invalid(
                        "nodeId",
                        "Pick a part of a book or type a topic for a student, not both",
                    ));
                }
                self.about_node(ctx, node).await?
            }
            (None, Some(topic)) => {
                let student =
                    r.student_id.as_deref().ok_or_else(|| CoreError::invalid("studentId", "Pick a student"))?;
                let course = r.course_id.as_deref().ok_or_else(|| CoreError::invalid("courseId", "Pick a course"))?;
                self.about_topic(ctx, student, course, topic).await?
            }
            _ => return Err(CoreError::invalid("nodeId", "Pick a part of a book, or type a topic")),
        };

        // The interests the guardian set (Settings → AI → Students), read for this household only.
        let name = a.student.display_name.split_whitespace().next().map(|n| cut(n, 40)).unwrap_or_default();
        let interests = ai_settings::interests(ctx.pool(), &ctx.actor()?.household_id, &a.student.id).await?;
        if interests.is_empty() {
            let who = if name.is_empty() { "this student".to_string() } else { name.clone() };
            return Err(CoreError::invalid(
                "studentId",
                format!("Add {who}'s interests in Settings → AI → Students first"),
            ));
        }
        let prompt = json!({
            "skill": a.skill,
            "level": materials::level(&a.student),
            "name": if name.is_empty() { "the student".to_string() } else { name },
            "interests": interests,
            "count": count.to_string(),
            "difficulty": r.difficulty.phrase(),
            "round": a.round.to_string(),
        });
        let keep = json!({
            "studentId": a.student.id,
            "courseId": a.course_id,
            "targetId": a.target_id,
            "section": a.section,
            "topic": a.topic,
            "count": count,
            "forbidden": a.forbidden,
            "interests": interests,
        });
        Ok(Context::new(prompt, DataClass::D1, vec![a.student.id.clone()], Refs::default()).with_keep(keep))
    }

    /// The first `count` problems, each original and free of other placeholder names, then the
    /// assignment and the answer sheet. A problem built around something other than the student's
    /// interests is flagged for the guardian (`off_interest`, `meta.offInterest` its numbers). The
    /// student, course, points and modes come from code; the model's words are only the title,
    /// the problems, the answers and the interest each used.
    async fn drafts(&self, ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let k = &c.keep;
        let mut answer: WordOut = serde_json::from_value(out.clone())
            .map_err(|_| CoreError::invalid("problems", "The answer isn't a set of word problems"))?;
        answer.problems.truncate(k["count"].as_u64().unwrap_or(DEFAULT_COUNT as u64) as usize);
        let texts: Vec<&str> = answer.problems.iter().map(|p| p.text.as_str()).collect();
        let forbidden: Vec<String> = serde_json::from_value(k["forbidden"].clone()).unwrap_or_default();
        materials::original("problems", &texts, &forbidden)?;
        materials::no_labels("problems", &texts)?;
        if let Some(l) = leftover_label(&answer.title) {
            return Err(CoreError::invalid("title", format!("The AI used a placeholder name ({l})")));
        }
        // A first name another person in the household shares goes out as "[name]", which is never
        // restored; the child must never read it.
        if let Some(i) = texts.iter().position(|t| t.contains(UNNAMED)) {
            return Err(CoreError::invalid(
                format!("problems[{i}].text"),
                format!("The AI used a placeholder name ({UNNAMED})"),
            ));
        }
        if answer.title.contains(UNNAMED) {
            return Err(CoreError::invalid("title", format!("The AI used a placeholder name ({UNNAMED})")));
        }

        let interests: Vec<String> = serde_json::from_value::<Vec<String>>(k["interests"].clone())
            .unwrap_or_default()
            .iter()
            .map(|i| normalize(i))
            .collect();
        let off: Vec<usize> = answer
            .problems
            .iter()
            .enumerate()
            .filter(|(_, p)| !interests.contains(&normalize(&p.interest)))
            .map(|(i, _)| i + 1)
            .collect();

        let practice = PracticeOut {
            title: answer.title.clone(),
            problems: answer
                .problems
                .iter()
                .map(|p| Problem { text: p.text.clone(), answer: p.answer.clone() })
                .collect(),
        };
        let str_of = |key: &str| k[key].as_str().unwrap_or_default().to_string();
        let (student_id, course_id, target_id, section) =
            (str_of("studentId"), str_of("courseId"), str_of("targetId"), str_of("section"));
        let keep = PracticeKeep {
            student_id: &student_id,
            course_id: &course_id,
            category: "practice",
            due: None,
            target_id: &target_id,
            section: &section,
        };
        let mut drafts = materials::practice_drafts(ctx, &practice, &keep).await?;
        for d in &mut drafts {
            if let Some(t) = k["topic"].as_str() {
                d.meta["topic"] = json!(t);
            }
            if !off.is_empty() {
                d.meta["warnings"] = json!(["off_interest"]);
                d.meta["offInterest"] = json!(off);
            }
        }
        Ok(drafts)
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;
    use hearth_core::books::structure;

    use super::*;
    use crate::ai_features::testing::{AiKit, seed_answer_key};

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

    async fn set_interests(a: &AiKit, student: &str, list: &[&str]) {
        a.k.guardian("ai.student.setInterests", json!({ "studentId": student, "interests": list })).await.unwrap();
    }

    /// The fixture's household: Eli's section titled, Eli into horses and baking.
    async fn kit() -> AiKit {
        let a = AiKit::new("word_problems").await;
        title_node(&a, "Adding unlike denominators").await;
        set_interests(&a, &a.k.eli, &["horses", "baking"]).await;
        a
    }

    fn input(a: &AiKit) -> Value {
        json!({ "nodeId": a.k.eli_node, "count": 3 })
    }

    fn topic_input(a: &AiKit) -> Value {
        json!({ "studentId": a.k.eli, "courseId": a.k.course, "topic": "Adding fractions", "count": 3 })
    }

    fn reply(problems: &[(&str, &str)]) -> MockReply {
        let list: Vec<Value> =
            problems.iter().map(|(t, i)| json!({ "text": t, "answer": "1/2", "interest": i })).collect();
        MockReply::Json(json!({ "title": "Fun fractions", "problems": list }))
    }

    /// The template check: word problems built on Eli's interests land in the guardian's drafts
    /// inbox as one group (the assignment and the answer sheet); the model saw the interests and a
    /// label for Eli's name, never the name itself; the label is restored in what Eli will read;
    /// nothing changes until the guardian accepts, and accepting creates the assignment through
    /// `assignment.create`.
    #[tokio::test]
    async fn word_problems_lands_in_the_drafts_inbox() {
        let a = kit().await;
        let before = a.live_counts().await;
        let out = a.run(&a.k.guardian, "word_problems", input(&a)).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"], "the one model call is in the AI log");
        let drafts = a.pending("word_problems").await;
        assert_eq!(drafts.len(), 2, "{drafts:#?}");
        let ids: Vec<Value> = drafts.iter().map(|d| d["id"].clone()).collect();
        assert_eq!(out["draftIds"], json!(ids));
        assert_eq!(out["summary"], "Horse and baking fractions");
        assert!(drafts.iter().all(|d| d["source"] == "ai" && d["promptVersion"] == "word_problems@1"));
        let group = &drafts[0]["payload"]["meta"]["groupId"];
        assert!(group.is_string() && drafts.iter().all(|d| &d["payload"]["meta"]["groupId"] == group));
        assert!(drafts.iter().all(|d| d["targetId"] == json!(a.k.eli_node)));
        assert!(drafts.iter().all(|d| d["payload"]["meta"]["warnings"].is_null()), "{drafts:#?}");

        // The assignment: the problems as items, Eli's name restored, graded by the parent, no
        // structure node, no answers.
        let asg = &drafts[0];
        assert_eq!((asg["targetType"].as_str(), asg["payload"]["op"].as_str()), (Some("assignments"), Some("create")));
        let data = &asg["payload"]["data"];
        let labels: Vec<&str> =
            data["items"].as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap()).collect();
        assert_eq!(
            labels,
            [
                "Eli's horse eats 1/3 bale of hay in the morning and 1/6 bale at night. How much hay is that each day?",
                "A cake needs 3/4 cup of sugar. You have added 1/8 cup. How much more sugar do you need?",
                "Eli rides 2/5 mile, rests, then rides 1/10 mile more. How far is that in all?",
            ]
        );
        assert!(!data.to_string().contains("Student A"), "no label reaches the child");
        assert_eq!((data["gradingMode"].as_str(), data["category"].as_str()), (Some("parent"), Some("practice")));
        assert_eq!(data["pointsPossible"], 3);
        assert_eq!((data["courseId"].clone(), data["studentId"].clone()), (json!(a.k.course), json!(a.k.eli)));
        assert!(data.get("structureNodeId").is_none(), "{data}");
        assert!(!data.to_string().contains("1/2 bale"), "answers never go on the assignment");

        // The answer sheet: guardian-only, each problem with its answer.
        let doc = &drafts[1]["payload"]["data"];
        assert_eq!((drafts[1]["targetType"].as_str(), doc["kind"].as_str()), (Some("documents"), Some("answer_sheet")));
        let body = doc["body"].as_str().unwrap();
        assert!(body.contains("1. Eli's horse") && body.contains("Answer: 1/2 bale"), "{body}");

        // A pending draft changes nothing.
        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");

        // The model saw the skill, the interests and a label for Eli; never a name or an id.
        let sent = a.sent();
        for never in ["Eli", a.k.eli.as_str(), a.k.eli_node.as_str(), a.k.eli_textbook.as_str(), a.k.course.as_str()] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        for want in [
            "Student A",
            "horses",
            "baking",
            r#"\"1.1 Adding unlike denominators\" in \"Chapter 1\" of \"Sample Math 5\""#,
            "Write 3 NEW word problems",
            "about as hard as",
            "This is set 1",
        ] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }
        let log: Vec<String> =
            sqlx::query_scalar("SELECT data_class FROM ai_call_log").fetch_all(&a.k.app.pool).await.unwrap();
        assert_eq!(log, ["D1"]);

        // Accepting the assignment creates it (3 items) through `assignment.create`; accepting the
        // answer sheet writes nothing.
        let (assignments, items) = (a.count("assignment").await, a.count("assignment_item").await);
        let r = a.k.guardian("draft.accept", json!({ "id": asg["id"] })).await.unwrap();
        assert_eq!(r["result"]["title"], "Horse and baking fractions");
        assert_eq!((a.count("assignment").await, a.count("assignment_item").await), (assignments + 1, items + 3));
        let after = a.live_counts().await;
        a.k.guardian("draft.accept", json!({ "id": drafts[1]["id"] })).await.unwrap();
        assert_eq!(a.live_counts().await, after);
    }

    /// A student with no interests set is refused before any model call, naming where to set them.
    #[tokio::test]
    async fn word_problems_needs_interests() {
        let a = AiKit::new("word_problems").await;
        title_node(&a, "Adding unlike denominators").await;
        for req in [input(&a), topic_input(&a)] {
            let e = a.run(&a.k.guardian, "word_problems", req).await.unwrap_err();
            assert!(
                matches!(&e, CoreError::Invalid { field, message } if field == "studentId"
                    && message == "Add Eli's interests in Settings → AI → Students first"),
                "{e:?}"
            );
        }
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_call_log").await, 0);
        // June's interests don't count for Eli.
        set_interests(&a, &a.k.june, &["dance"]).await;
        assert!(a.run(&a.k.guardian, "word_problems", input(&a)).await.is_err());
        set_interests(&a, &a.k.eli, &["horses"]).await;
        a.run(&a.k.guardian, "word_problems", input(&a)).await.unwrap();
        assert!(a.sent().contains("horses") && !a.sent().contains("dance"));
    }

    /// A problem about something that isn't one of the student's interests is flagged (on every
    /// draft of the group, with its number), not refused. A typed topic's drafts are about the
    /// course and remember the topic.
    #[tokio::test]
    async fn off_interest_is_flagged() {
        let mut a = kit().await;
        a.mock_with(|m| {
            m.on(
                "word_problems@1",
                [reply(&[
                    ("Your horse eats 1/3 bale, then 1/6 more. How much?", "Horses"),
                    ("A dragon flies 3/4 mile, then 1/8 mile back. How far from home?", "dragons"),
                    ("You bake 2/5 of the cookies, then 1/10 more. How much is baked?", " baking "),
                ])],
            )
        });
        a.run(&a.k.guardian, "word_problems", topic_input(&a)).await.unwrap();
        let drafts = a.pending("word_problems").await;
        assert_eq!(drafts.len(), 2);
        for d in &drafts {
            let meta = &d["payload"]["meta"];
            assert_eq!(meta["warnings"], json!(["off_interest"]), "{meta}");
            assert_eq!(meta["offInterest"], json!([2]), "matching ignores case and spaces");
            assert_eq!(meta["topic"], "Adding fractions");
            assert_eq!(d["targetId"], json!(a.k.course));
        }
        let sent = a.sent();
        assert!(sent.contains("Adding fractions") && !sent.contains("Sample Math 5"), "{sent}");
    }

    /// No problem may repeat the book's structure titles or the typed topic word for word, or use
    /// a placeholder name other than the student's (which the gateway restores): the whole answer
    /// is refused and nothing is stored. The answer key is never read or sent.
    #[tokio::test]
    async fn word_problems_refuses_copies_and_other_labels() {
        let mut a = kit().await;
        a.mock_with(|m| {
            m.on(
                "word_problems@1",
                [
                    reply(&[("Find 1/2 + 1/3 of a hay bale.", "horses"), ("Adding Unlike Denominators", "horses")]),
                    reply(&[("Find 1/2 + 1/3 of a hay bale.", "horses"), ("Student B bakes 1/4 of a cake.", "baking")]),
                    reply(&[("Find 1/2 + 1/3 of a hay bale.", "horses"), ("[name] bakes 1/4 of a cake.", "baking")]),
                ],
            )
        });
        seed_answer_key(&a.k, &a.k.eli_textbook, &[("1.1.1", "ZEBRA-42")]).await;
        for (i, (field, words)) in [
            ("output.problems[1].text", "word for word"),
            ("output.problems[1].text", "Student B"),
            ("output.problems[1].text", "[name]"),
        ]
        .iter()
        .enumerate()
        {
            let e = a.run(&a.k.guardian, "word_problems", input(&a)).await.unwrap_err();
            let msg = e.to_string();
            assert!(matches!(e, CoreError::Unavailable(_)), "case {i}: {e:?}");
            assert!(msg.contains(field) && msg.contains(words), "case {i}: {msg}");
            assert_eq!(a.count("ai_draft").await, 0, "case {i}: nothing stored");
        }
        assert!(!a.sent().contains("ZEBRA-42"));
    }

    /// Refused before any model call: both or neither of nodeId and topic, a count out of range, an
    /// unknown field, an untitled part.
    #[tokio::test]
    async fn word_problems_checks_the_request_first() {
        let a = AiKit::new("word_problems").await;
        set_interests(&a, &a.k.eli, &["horses"]).await;
        let node = a.k.eli_node.clone();
        let refused = [
            (json!({ "nodeId": node, "count": 2 }), "count"),
            (json!({ "nodeId": node, "count": 13 }), "count"),
            (json!({ "nodeId": node, "difficulty": "hardest" }), "payload"),
            (json!({ "nodeId": node, "bookText": "…" }), "payload"),
            (json!({ "nodeId": node, "topic": "Fractions" }), "nodeId"),
            (json!({ "count": 5 }), "nodeId"),
            (json!({ "nodeId": node, "studentId": a.k.eli }), "nodeId"),
            (json!({ "topic": "Fractions", "studentId": a.k.eli }), "courseId"),
            (json!({ "nodeId": node }), "nodeId"),
        ];
        for (req, want) in refused {
            let e = a.run(&a.k.guardian, "word_problems", req.clone()).await.unwrap_err();
            assert!(matches!(&e, CoreError::Invalid { field, .. } if field == want), "{req}: {e:?}");
        }
        assert!(a.requests().is_empty());
    }

    /// Another household's part, student or course is NotFound before anything is read or sent; a
    /// co-teacher (an adult feature) may ask, and learns only that drafts wait in the inbox.
    #[tokio::test]
    async fn word_problems_refuses_another_households_ids() {
        let mut a = kit().await;
        let b = a.other_household("word_problems").await;
        for req in [input(&a), topic_input(&a)] {
            let e = a.run(&b, "word_problems", req).await.unwrap_err();
            assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        }
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);

        let out = a.run(&a.k.coteacher, "word_problems", input(&a)).await.unwrap();
        assert_eq!(out, json!({ "status": "pending", "where": crate::commands::proposals::INBOX, "count": 2 }));
    }
}
