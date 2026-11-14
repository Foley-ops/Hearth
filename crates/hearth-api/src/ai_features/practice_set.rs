//! S327 · Practice sets (`practice_set`, D1, small tier, adult): "Practice like this (AI)" on a
//! chapter, section or lesson step of the Structure page. The model writes 3 to 15 original
//! problems on the same skill, at the difficulty the parent picks, each with a short answer.
//!
//! The model sees only structure: the book's title, the chapter and the part as the family typed
//! them, the student's grade label (never a name, an age or the date of birth), the difficulty,
//! the count, which set this is (`materials::round`) and the parent's optional note as data. Hearth
//! stores no book text or problems, so none can be sent; the guardian's private key is never read.
//!
//! Every problem must be original (`materials::original`: never a structure title, the book's
//! title or the request word for word, and never twice) and use no placeholder name
//! (`materials::no_labels`); one failing problem refuses the whole answer and nothing is stored.
//! The answer becomes one group of two pending drafts (`materials::practice_drafts`): the
//! assignment (problems as items, graded by the parent, no structure node) and a guardian-only
//! answer sheet. Nothing changes until the guardian accepts.

use std::sync::LazyLock;

use async_trait::async_trait;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::{CoreError, CoreResult};
use serde::Deserialize;
use serde_json::{Value, json};

use super::materials::{self, PracticeKeep, PracticeOut};
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::Proposal;
use crate::registry::parse;

pub struct PracticeSet;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("practice_set").expect("practice_set is in FEATURES"));

/// How many problems a set may have (the output schema's `maxItems` is the upper bound).
pub const MIN_COUNT: u8 = 3;
pub const MAX_COUNT: u8 = 15;
pub const DEFAULT_COUNT: u8 = 8;
/// The longest note the parent may add (the input schema's `maxLength`).
const NOTE_MAX: usize = 300;

#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Difficulty {
    Easier,
    #[default]
    Same,
    Harder,
}

impl Difficulty {
    /// How the prompt says it ("Make them … the book's own work on it").
    fn phrase(self) -> &'static str {
        match self {
            Difficulty::Easier => "easier than",
            Difficulty::Same => "about as hard as",
            Difficulty::Harder => "a little harder than",
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    /// A chapter, section or lesson step of one of the household's textbooks.
    node_id: String,
    #[serde(default)]
    difficulty: Difficulty,
    /// 3 to 15 problems (8 when left out).
    count: Option<u8>,
    /// What the parent wants the practice to focus on (up to 300 characters).
    note: Option<String>,
}

#[async_trait]
impl AiFeature for PracticeSet {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        let count = req.count.unwrap_or(DEFAULT_COUNT);
        if !(MIN_COUNT..=MAX_COUNT).contains(&count) {
            return Err(CoreError::invalid("count", format!("Ask for {MIN_COUNT} to {MAX_COUNT} problems")));
        }
        let note = req.note.as_deref().unwrap_or_default().trim().to_string();
        if note.chars().count() > NOTE_MAX {
            return Err(CoreError::invalid("note", format!("Keep the note to {NOTE_MAX} characters")));
        }
        let skill = materials::skill_from_node(ctx, &req.node_id).await?;
        let course_id = skill
            .course_id
            .clone()
            .ok_or_else(|| CoreError::invalid("nodeId", "Link this textbook to a course first"))?;
        if !skill.titled && note.is_empty() {
            return Err(CoreError::invalid(
                "nodeId",
                "Give this part of the book a title first (or add a note), so the AI knows what to practise",
            ));
        }
        let round = materials::round(ctx, self.key(), &skill.node_id).await?;
        let mut forbidden = skill.forbidden.clone();
        if !note.is_empty() {
            forbidden.push(note.clone());
        }
        let prompt = json!({
            "book": skill.book,
            "chapter": skill.chapter,
            "section": skill.label,
            "level": materials::level(&skill.student),
            "difficulty": req.difficulty.phrase(),
            "count": count.to_string(),
            "round": round.to_string(),
            "note": note,
        });
        let keep = json!({
            "studentId": skill.student.id,
            "courseId": course_id,
            "nodeId": skill.node_id,
            "section": skill.label,
            "count": count,
            "forbidden": forbidden,
        });
        Ok(Context::new(prompt, DataClass::D1, vec![skill.student.id.clone()], Refs::default()).with_keep(keep))
    }

    /// The first `count` problems, each original and free of placeholder names, then the
    /// assignment and the answer sheet. The student, course, part, points and modes come from code;
    /// the model's words are only the title, the problems and the answers.
    async fn drafts(&self, ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let k = &c.keep;
        let mut answer: PracticeOut = serde_json::from_value(out.clone())
            .map_err(|_| CoreError::invalid("problems", "The answer isn't a practice set"))?;
        answer.problems.truncate(k["count"].as_u64().unwrap_or(DEFAULT_COUNT as u64) as usize);
        let texts: Vec<&str> = answer.problems.iter().map(|p| p.text.as_str()).collect();
        let forbidden: Vec<String> = serde_json::from_value(k["forbidden"].clone()).unwrap_or_default();
        materials::original("problems", &texts, &forbidden)?;
        materials::no_labels("problems", &texts)?;
        if let Some(l) = hearth_core::ai::pseudo::leftover_label(&answer.title) {
            return Err(CoreError::invalid("title", format!("The AI used a placeholder name ({l})")));
        }
        let str_of = |key: &str| k[key].as_str().unwrap_or_default().to_string();
        let (student_id, course_id, node_id, section) =
            (str_of("studentId"), str_of("courseId"), str_of("nodeId"), str_of("section"));
        let keep = PracticeKeep {
            student_id: &student_id,
            course_id: &course_id,
            category: "practice",
            due: None,
            target_id: &node_id,
            section: &section,
        };
        materials::practice_drafts(ctx, &answer, &keep).await
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;
    use hearth_core::books::structure;

    use super::*;
    use crate::ai_features::testing::{AiKit, seed_answer_key};

    /// Kit's `eli_node` is section 1.1 of "Sample Math 5", untitled; the fixture fits it titled.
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

    async fn kit() -> AiKit {
        let a = AiKit::new("practice_set").await;
        title_node(&a, "Adding unlike denominators").await;
        a
    }

    fn reply(problems: &[&str]) -> MockReply {
        let list: Vec<Value> = problems.iter().map(|p| json!({ "text": p, "answer": "1/2" })).collect();
        MockReply::Json(json!({ "title": "Extra practice", "problems": list }))
    }

    fn input(a: &AiKit) -> Value {
        json!({ "nodeId": a.k.eli_node, "count": 3 })
    }

    /// The template check: a practice set lands in the guardian's drafts inbox as one group of two
    /// pending drafts (the assignment and the answer sheet), nothing changes until the guardian
    /// accepts, and accepting the assignment creates it through `assignment.create`.
    #[tokio::test]
    async fn practice_set_lands_in_the_drafts_inbox() {
        let a = kit().await;
        let before = a.live_counts().await;
        let out = a.run(&a.k.guardian, "practice_set", input(&a)).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"], "the one model call is in the AI log");
        let drafts = a.pending("practice_set").await;
        assert_eq!(drafts.len(), 2, "{drafts:#?}");
        let ids: Vec<Value> = drafts.iter().map(|d| d["id"].clone()).collect();
        assert_eq!(out["draftIds"], json!(ids));
        assert_eq!(out["summary"], "Extra practice: unlike denominators");
        assert!(drafts.iter().all(|d| d["source"] == "ai" && d["promptVersion"] == "practice_set@1"));
        let group = &drafts[0]["payload"]["meta"]["groupId"];
        assert!(group.is_string() && drafts.iter().all(|d| &d["payload"]["meta"]["groupId"] == group));
        assert!(drafts.iter().all(|d| d["targetId"] == json!(a.k.eli_node)));
        assert!(drafts.iter().all(|d| d["payload"]["meta"]["warnings"].is_null()), "{drafts:#?}");

        // The assignment: the problems as items, graded by the parent, no structure node, no answers.
        let asg = &drafts[0];
        assert_eq!((asg["targetType"].as_str(), asg["payload"]["op"].as_str()), (Some("assignments"), Some("create")));
        let data = &asg["payload"]["data"];
        let labels: Vec<&str> =
            data["items"].as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap()).collect();
        assert_eq!(
            labels,
            [
                "You pour 1/3 cup of milk and then 1/6 cup more. How much milk is that?",
                "Find 2/5 + 1/10.",
                "A trail is 3/4 mile long. You have walked 1/8 mile. How far is left?",
            ]
        );
        assert_eq!((data["gradingMode"].as_str(), data["answerMode"].as_str()), (Some("parent"), Some("answer")));
        assert_eq!((data["category"].as_str(), data["pointsPossible"].as_i64()), (Some("practice"), Some(3)));
        assert_eq!((data["courseId"].clone(), data["studentId"].clone()), (json!(a.k.course), json!(a.k.eli)));
        assert!(data.get("structureNodeId").is_none() && data.get("dueDate").is_none(), "{data}");
        assert!(!data.to_string().contains("1/2 cup"), "answers never go on the assignment");
        assert_eq!(asg["payload"]["meta"]["section"]["label"], "1.1 Adding unlike denominators");

        // The answer sheet: a guardian-only document with each problem and its answer.
        let sheet = &drafts[1];
        assert_eq!(
            (sheet["targetType"].as_str(), sheet["payload"]["op"].as_str()),
            (Some("documents"), Some("create"))
        );
        let doc = &sheet["payload"]["data"];
        assert_eq!(doc["kind"], "answer_sheet");
        assert_eq!(doc["title"], "Answers: Extra practice: unlike denominators");
        assert_eq!(doc["studentIds"], json!([a.k.eli]));
        let body = doc["body"].as_str().unwrap();
        assert!(body.starts_with("Written by AI for you. Check each answer before marking."), "{body}");
        assert!(body.contains("1. You pour 1/3 cup") && body.contains("Answer: 1/2 cup"), "{body}");
        assert!(body.contains("3. A trail") && body.contains("Answer: 5/8 mile"), "{body}");

        // A pending draft changes nothing.
        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");

        // The model saw structure titles, the level and the options; never a name or an id.
        let sent = a.sent();
        for never in ["Eli", a.k.eli.as_str(), a.k.eli_node.as_str(), a.k.eli_textbook.as_str(), a.k.course.as_str()] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        for want in [
            "Sample Math 5",
            "1.1 Adding unlike denominators",
            "Chapter 1",
            "Write 3 NEW problems",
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
        let made = &r["result"];
        assert_eq!(made["title"], "Extra practice: unlike denominators");
        assert_eq!(made["structureNodeId"], Value::Null);
        assert_eq!(made["items"].as_array().unwrap().len(), 3);
        assert_eq!((a.count("assignment").await, a.count("assignment_item").await), (assignments + 1, items + 3));
        let after = a.live_counts().await;
        a.k.guardian("draft.accept", json!({ "id": sheet["id"] })).await.unwrap();
        assert_eq!(a.live_counts().await, after);
        assert!(a.pending("practice_set").await.is_empty());
    }

    /// The S327 Check: no generated problem may repeat the book's structure titles, the book's
    /// title or the request word for word, or another problem, and none may use a placeholder name.
    /// Any one refuses the whole answer, with the problem named, and nothing is stored.
    #[tokio::test]
    async fn practice_set_refuses_copied_titles() {
        let mut a = kit().await;
        let note = "Use pizza slices to show every fraction please";
        a.mock_with(|m| {
            m.on(
                "practice_set@1",
                [
                    // (a) a section title, as the item
                    reply(&["Find 1/2 + 1/3.", "Adding Unlike Denominators", "Find 1/4 + 1/8."]),
                    // (b) the parent's note (6+ words), inside an item
                    reply(&["Find 1/2 + 1/3.", "use pizza slices to show every fraction, please!", "Find 1/4 + 1/8."]),
                    // (c) the same problem twice
                    reply(&["Find 1/2 + 1/3.", "Find 1/4 + 1/8.", "find 1/2 + 1/3"]),
                    // (d) the book's title
                    reply(&["Sample Math 5", "Find 1/4 + 1/8.", "Find 1/3 + 1/6."]),
                    // (e) a placeholder name the child would see
                    reply(&["Find 1/2 + 1/3.", "Student A eats 1/4 of a pizza. How much is left?", "Find 1/3 + 1/6."]),
                ],
            )
        });
        let cases: [(Value, &str, &str); 5] = [
            (input(&a), "output.problems[1].text", "word for word"),
            (json!({ "nodeId": a.k.eli_node, "count": 3, "note": note }), "output.problems[1].text", "word for word"),
            (input(&a), "output.problems[2].text", "repeats another problem"),
            (input(&a), "output.problems[0].text", "word for word"),
            (input(&a), "output.problems[1].text", "placeholder name (Student A)"),
        ];
        for (i, (req, field, words)) in cases.into_iter().enumerate() {
            let e = a.run(&a.k.guardian, "practice_set", req).await.unwrap_err();
            let msg = e.to_string();
            assert!(matches!(e, CoreError::Unavailable(_)), "case {i}: {e:?}");
            assert!(msg.contains(field) && msg.contains(words), "case {i}: {msg}");
            assert_eq!(a.count("ai_draft").await, 0, "case {i}: nothing stored");
        }
        // Each refused answer was forgotten, so every case was a real model call.
        assert_eq!(a.requests().len(), 5);
        assert_eq!(a.count("ai_cache").await, 0);
        assert!(a.sent().contains(note), "the note went in, as data");
    }

    /// Answers stay with the guardian: the textbook's answer key is never read or sent.
    #[tokio::test]
    async fn practice_set_never_sends_answer_keys() {
        let a = kit().await;
        seed_answer_key(&a.k, &a.k.eli_textbook, &[("1.1.1", "ZEBRA-42"), ("1.1.2", "QUOKKA-7")]).await;
        a.run(&a.k.guardian, "practice_set", input(&a)).await.unwrap();
        let sent = a.sent();
        assert!(!sent.contains("ZEBRA-42") && !sent.contains("QUOKKA-7"), "{sent}");
        assert_eq!(a.pending("practice_set").await.len(), 2);
    }

    /// Asking again while the set is pending is a cache hit that returns the same drafts; after
    /// the guardian discards it, the next request is set 2: a new prompt, a real model call and new
    /// drafts.
    #[tokio::test]
    async fn practice_set_round_changes_after_decision() {
        let a = kit().await;
        let first = a.run(&a.k.guardian, "practice_set", input(&a)).await.unwrap();
        let again = a.run(&a.k.guardian, "practice_set", input(&a)).await.unwrap();
        assert_eq!(again["draftIds"], first["draftIds"]);
        assert_eq!(a.outcomes().await, ["ok", "cache_hit"]);
        assert_eq!(a.pending("practice_set").await.len(), 2);

        for id in first["draftIds"].as_array().unwrap() {
            a.k.guardian("draft.discard", json!({ "id": id })).await.unwrap();
        }
        let next = a.run(&a.k.guardian, "practice_set", input(&a)).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok", "cache_hit", "ok"], "a new prompt, not the cached set");
        assert_eq!(a.requests().len(), 2);
        assert!(a.sent().contains("This is set 2"));
        assert_ne!(next["draftIds"], first["draftIds"]);
        assert_eq!(a.pending("practice_set").await.len(), 2);
    }

    /// Another household's node is NotFound before anything is read or sent; a co-teacher (an
    /// adult feature) may ask, and learns only that drafts wait in the guardian's inbox.
    #[tokio::test]
    async fn practice_set_refuses_another_households_ids() {
        let mut a = kit().await;
        let b = a.other_household("practice_set").await;
        let e = a.run(&b, "practice_set", input(&a)).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);

        let out = a.run(&a.k.coteacher, "practice_set", input(&a)).await.unwrap();
        assert_eq!(out, json!({ "status": "pending", "where": crate::commands::proposals::INBOX, "count": 2 }));
        assert_eq!(a.pending("practice_set").await.len(), 2);
    }

    /// Refused before any model call: a count out of range, an unknown field, a problem set (not a
    /// part to practise), and an untitled part with no note.
    #[tokio::test]
    async fn practice_set_checks_the_request_first() {
        let a = AiKit::new("practice_set").await;
        let node = a.k.eli_node.clone();
        let refused = [
            (json!({ "nodeId": node, "count": 2 }), "count"),
            (json!({ "nodeId": node, "count": 16 }), "count"),
            (json!({ "nodeId": node, "difficulty": "hardest" }), "payload"),
            (json!({ "nodeId": node, "bookText": "…" }), "payload"),
            (json!({ "nodeId": node, "note": "x".repeat(301) }), "note"),
            (json!({ "nodeId": node }), "nodeId"),
        ];
        for (req, want) in refused {
            let e = a.run(&a.k.guardian, "practice_set", req.clone()).await.unwrap_err();
            assert!(matches!(&e, CoreError::Invalid { field, .. } if field == want), "{req}: {e:?}");
        }
        let tree = structure::tree(&a.k.app.pool, &a.k.guardian, &a.k.eli_textbook).await.unwrap();
        let set = tree[0].children[0].children[0].node.id.clone();
        let e = a.run(&a.k.guardian, "practice_set", json!({ "nodeId": set })).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "nodeId"), "{e:?}");
        assert!(a.requests().is_empty());

        // An untitled section with a note is enough to go on; the note is fenced as data.
        let out = a
            .run(&a.k.guardian, "practice_set", json!({ "nodeId": node, "count": 3, "difficulty": "harder", "note": "adding fractions with unlike denominators" }))
            .await
            .unwrap();
        assert_eq!(out["draftIds"].as_array().unwrap().len(), 2);
        let sent = a.sent();
        assert!(
            sent.contains("a little harder than") && sent.contains("adding fractions with unlike denominators"),
            "{sent}"
        );
    }
}
