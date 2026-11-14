//! S337 · Misconception finder (`misconceptions`, D2, small tier, adult): "Look for a pattern
//! (AI)" on the review page's answers card, for work made from a textbook section. Code gathers
//! the student's auto-checked **wrong** final answers in that section (`submissions::
//! wrong_in_section`: the problem's label and what the student wrote, newest work first) and
//! only a count of the right ones. The model names up to three patterns that at least two of
//! those answers share, cites them by ref, says how sure it is and suggests one thing to try.
//!
//! The model never sees a problem's text (Hearth stores none), the guardian's answer key, or a
//! right answer (its value equals the key), and never the student's name: only the grade label,
//! the section's label and the course title. The examples in the draft are rebuilt here from the
//! refs, so they are always answers the student really gave; a ref Hearth didn't give, or the same
//! one twice in a pattern, refuses the whole answer (and, with no text fallback, nothing is
//! stored).
//!
//! The pattern's explanation and "try this" are the model's words, so `numbers_from_evidence` is
//! on: the student's answers, the problem labels and the right-answer count are in the prompt and
//! never warn, but a count or rate the model makes up ("7 of the 9 problems, 78%") adds "Check
//! numbers" to the draft (IDEA_ADDENDUM 15). It never blocks.
//!
//! The answer becomes one pending `documents`/`create` draft of kind `misconceptions`.
//! Accepting it writes nothing (`command_for("documents", _)` is None): it is a note for the
//! parent, who decides. Grades, answers and the work are never touched.

use std::sync::LazyLock;

use async_trait::async_trait;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::{CoreError, CoreResult, students, submissions};
use serde::Deserialize;
use serde_json::{Value, json};

use super::common::cut;
use super::materials;
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::{Proposal, at, required_text};
use crate::registry::parse;

pub struct Misconceptions;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("misconceptions").expect("misconceptions is in FEATURES"));

/// The feature-local ref kind of a wrong answer (FC16: two letters, never a record letter).
const WRONG: &str = "wa";
/// Wrong answers sent at most (the input schema's `maxItems`), newest work first.
const MAX_WRONG: i64 = 30;
/// A pattern needs at least this many wrong answers to be looked for.
pub const MIN_WRONG: usize = 2;
/// The longest problem label and answer sent (the input schema's `maxLength`s).
const PROBLEM_MAX: usize = 40;
const ANSWER_MAX: usize = 80;
/// The longest section label and course title sent.
const TITLE_MAX: usize = 200;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    /// One of the household's submissions, on an assignment made from a textbook section.
    submission_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PatternOut {
    name: String,
    explanation: String,
    examples: Vec<String>,
    sure: String,
    try_this: String,
}

#[derive(Deserialize)]
struct Answer {
    patterns: Vec<PatternOut>,
    #[serde(default)]
    none: String,
}

#[async_trait]
impl AiFeature for Misconceptions {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        let actor = ctx.actor()?;
        let pool = ctx.pool();
        // Household-scoped: another household's submission is NotFound before anything is read.
        let d = submissions::get(pool, actor, &req.submission_id).await?;
        let node = d
            .assignment
            .row
            .structure_node_id
            .clone()
            .ok_or_else(|| CoreError::invalid("submissionId", "This work isn't linked to a textbook section"))?;
        let student = students::get_in(pool, actor, &d.submission.student_id).await?;
        let w = submissions::wrong_in_section(pool, actor, &student.id, &node, MAX_WRONG).await?;
        let section = match cut(w.label.trim(), TITLE_MAX) {
            l if l.is_empty() => "this section".to_string(),
            l => l,
        };
        if w.wrong.len() < MIN_WRONG {
            return Err(CoreError::invalid(
                "submissionId",
                format!("Hearth needs at least {MIN_WRONG} wrong answers in {section} to look for a pattern"),
            ));
        }

        let mut refs = Refs::default();
        let mut wrong = Vec::with_capacity(w.wrong.len());
        let mut kept = serde_json::Map::new();
        for (i, x) in w.wrong.iter().enumerate() {
            let r = refs.add(WRONG, &i.to_string());
            let problem = match cut(x.problem.trim(), PROBLEM_MAX) {
                p if p.is_empty() => format!("{}", i + 1),
                p => p,
            };
            let given = cut(x.given.trim(), ANSWER_MAX);
            wrong.push(json!({ "ref": r, "problem": problem, "answer": given }));
            kept.insert(r, json!({ "problem": problem, "given": given }));
        }
        let course = match cut(d.assignment.course_title.trim(), TITLE_MAX) {
            c if c.is_empty() => "the course".to_string(),
            c => c,
        };
        let prompt = json!({
            "grade": materials::level(&student),
            "section": section,
            "course": course,
            "rightCount": w.correct.to_string(),
            "wrong": wrong,
        });
        let keep = json!({
            "studentId": student.id,
            "submissionId": d.submission.id,
            "label": section,
            "wrong": kept,
        });
        Ok(Context::new(prompt, DataClass::D2, vec![student.id.clone()], refs).with_keep(keep))
    }

    /// One document: a section per pattern, its examples rebuilt from the refs ("problem 1: 2/5"),
    /// or the model's "none" when it found no clear pattern. Every example must be a ref Hearth
    /// gave, at most once per pattern.
    async fn drafts(&self, _ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let k = &c.keep;
        let answer: Answer = serde_json::from_value(out.clone())
            .map_err(|_| CoreError::invalid("patterns", "The answer isn't a list of patterns"))?;
        let mut names: Vec<String> = vec![];
        let mut sections: Vec<Value> = vec![];
        for (i, p) in answer.patterns.iter().enumerate() {
            let name = required_text("name", &p.name).map_err(|e| at("patterns", i, e))?;
            let explanation = required_text("explanation", &p.explanation).map_err(|e| at("patterns", i, e))?;
            let try_this = required_text("tryThis", &p.try_this).map_err(|e| at("patterns", i, e))?;
            if p.examples.len() < MIN_WRONG {
                return Err(CoreError::invalid(
                    format!("patterns[{i}].examples"),
                    "A pattern needs at least two of the answers",
                ));
            }
            let mut seen: Vec<&str> = vec![];
            let mut examples: Vec<String> = vec![];
            for (j, r) in p.examples.iter().enumerate() {
                let field = format!("patterns[{i}].examples[{j}]");
                let r = r.trim();
                c.refs.id(WRONG, r, &field)?;
                if seen.contains(&r) {
                    return Err(CoreError::invalid(field, "That answer is already an example of this pattern"));
                }
                seen.push(r);
                let x = &k["wrong"][r];
                examples.push(format!(
                    "problem {}: {}",
                    x["problem"].as_str().unwrap_or_default(),
                    x["given"].as_str().unwrap_or_default()
                ));
            }
            let sure = match p.sure.as_str() {
                s @ ("low" | "medium" | "high") => s,
                _ => return Err(CoreError::invalid(format!("patterns[{i}].sure"), "Say low, medium or high")),
            };
            sections.push(json!({
                "heading": format!("{name} ({sure})"),
                "body": format!("{explanation}\nExamples: {}\nTry: {try_this}", examples.join("; ")),
            }));
            names.push(name);
        }
        let body = if names.is_empty() { required_text("none", &answer.none)? } else { names.join("; ") };
        let title = format!("Possible patterns: {}", k["label"].as_str().unwrap_or("this section"));
        Ok(vec![Proposal::document(
            "misconceptions",
            &title,
            &body,
            json!({ "sections": sections, "studentIds": [k["studentId"]], "submissionId": k["submissionId"] }),
        )])
    }

    /// A count or rate in the model's prose must be one Hearth sent (gate 24, q14).
    fn numbers_from_evidence(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;

    use super::*;
    use crate::ai_features::testing::{AiKit, seed_answer_key};

    /// The guardian's key for section 1.1's problems 1–3. Problem 3's key equals problem 1's, so
    /// a right answer to 3 ("5/6") is the key's value too: it must never be sent either.
    const KEY: [(&str, &str); 3] = [("1", "5/6"), ("2", "13/12"), ("3", "5/6")];

    /// Eli's auto-checked work on section 1.1 of "Sample Math 5" (problems 1–3), answered with
    /// `values` and turned in; the key is set first. Returns (assignment id, submission id).
    async fn section_work(a: &AiKit, values: [&str; 3]) -> (String, String) {
        seed_answer_key(&a.k, &a.k.eli_textbook, &KEY).await;
        let made =
            a.k.guardian(
                "assignment.create",
                json!({
                    "courseId": a.k.course,
                    "studentId": a.k.eli,
                    "structureNodeId": a.k.eli_node,
                    "title": "Adding fractions",
                    "answerMode": "answer",
                    "gradingMode": "auto",
                    "items": [{ "label": "1" }, { "label": "2" }, { "label": "3" }],
                }),
            )
            .await
            .unwrap();
        let assignment = made["id"].as_str().unwrap().to_string();
        let d = a.k.as_student(&a.k.eli, "submission.getOrCreateDraft", json!({ "assignmentId": assignment })).await;
        let d = d.unwrap();
        let sub = d["id"].as_str().unwrap().to_string();
        let answers: Vec<Value> = d["assignment"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .zip(values)
            .map(|(i, v)| json!({ "itemId": i["id"], "value": v }))
            .collect();
        a.k.as_student(&a.k.eli, "submission.saveDraft", json!({ "id": sub, "answers": answers })).await.unwrap();
        let done = a.k.as_student(&a.k.eli, "submission.submit", json!({ "id": sub })).await.unwrap();
        assert_eq!(done["status"], "submitted");
        (assignment, sub)
    }

    async fn submission(a: &AiKit, id: &str) -> Value {
        a.k.guardian("submission.get", json!({ "id": id })).await.unwrap()
    }

    async fn grade(a: &AiKit, assignment: &str) -> Option<hearth_core::grading::store::Grade> {
        hearth_core::grading::store::get(&a.k.app.pool, assignment).await.unwrap()
    }

    fn reply(examples: &[&str]) -> MockReply {
        MockReply::Json(json!({
            "patterns": [{
                "name": "Adds the denominators",
                "explanation": "The bottoms were added.",
                "examples": examples,
                "sure": "low",
                "tryThis": "Use fraction bars.",
            }],
            "none": "",
        }))
    }

    /// The S337 Check: two wrong answers in a section become one pending document in the drafts
    /// inbox, naming the pattern with examples rebuilt by code from the refs; the model saw the
    /// wrong answers in a data fence and never the key, a right answer, a name or an id; nothing
    /// changes before (or after) the guardian accepts.
    #[tokio::test]
    async fn misconceptions_lands_in_the_drafts_inbox() {
        let a = AiKit::new("misconceptions").await;
        let (assignment, sub) = section_work(&a, ["2/5", "3/7", "5/6"]).await;
        let before = a.live_counts().await;
        let work = submission(&a, &sub).await;
        assert!(grade(&a, &assignment).await.is_none());

        let out = a.run(&a.k.guardian, "misconceptions", json!({ "submissionId": sub })).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"], "the one model call is in the AI log");
        let drafts = a.pending("misconceptions").await;
        assert_eq!(drafts.len(), 1, "{drafts:#?}");
        let d = &drafts[0];
        assert_eq!(out["draftIds"], json!([d["id"]]));
        assert_eq!(out["status"], "pending");
        assert_eq!((d["source"].as_str(), d["promptVersion"].as_str()), (Some("ai"), Some("misconceptions@1")));
        assert_eq!((d["targetType"].as_str(), d["payload"]["op"].as_str()), (Some("documents"), Some("create")));
        let data = &d["payload"]["data"];
        assert_eq!(
            (data["kind"].as_str(), data["title"].as_str(), data["body"].as_str()),
            (
                Some("misconceptions"),
                Some("Possible patterns: 1.1"),
                Some("Adds the denominators when adding fractions")
            )
        );
        assert_eq!((data["studentIds"].clone(), data["submissionId"].clone()), (json!([a.k.eli]), json!(sub)));
        assert_eq!(data["sections"].as_array().unwrap().len(), 1);
        assert_eq!(data["sections"][0]["heading"], "Adds the denominators when adding fractions (medium)");
        assert_eq!(
            data["sections"][0]["body"],
            "Both answers look like the tops and the bottoms were added separately.\n\
             Examples: problem 1: 2/5; problem 2: 3/7\n\
             Try: Draw both fractions as pieces of the same-size bar before adding."
        );

        // A pending draft changes nothing: no record, the grade still empty, the work as it was.
        assert_eq!(a.live_counts().await, before);
        assert!(grade(&a, &assignment).await.is_none());
        assert_eq!(submission(&a, &sub).await, work);

        // The model saw the wrong answers (fenced) and the count of right ones; never the key, a
        // right answer, a name or an id.
        let sent = a.sent();
        for want in ["2/5", "3/7", "<data>", "\\\"ref\\\": \\\"wa1\\\"", "right in this section: 1", "1.1", "Math 5"] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }
        for never in ["5/6", "13/12", "Eli", &a.k.eli, &sub, &assignment, &a.k.eli_node, &a.k.eli_textbook, &a.k.course]
        {
            assert!(!sent.contains(never), "{never} was sent");
        }

        // Accepting keeps the note and writes nothing else.
        a.k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap();
        assert!(a.pending("misconceptions").await.is_empty());
        assert_eq!(a.live_counts().await, before);
        assert!(grade(&a, &assignment).await.is_none());
        assert_eq!(submission(&a, &sub).await, work);
    }

    /// With fewer than two wrong answers in the section, or work not made from a section, the run
    /// is refused before the model is called, and nothing is stored.
    #[tokio::test]
    async fn misconceptions_needs_two_wrong_answers() {
        let a = AiKit::new("misconceptions").await;
        let (_, sub) = section_work(&a, ["2/5", "13/12", "5/6"]).await;
        let e = a.run(&a.k.guardian, "misconceptions", json!({ "submissionId": sub })).await.unwrap_err();
        assert!(
            matches!(&e, CoreError::Invalid { field, message }
                if field == "submissionId" && message == "Hearth needs at least 2 wrong answers in 1.1 to look for a pattern"),
            "{e:?}"
        );

        // The Kit's "Section 4.3" work isn't made from a textbook section.
        let e =
            a.run(&a.k.guardian, "misconceptions", json!({ "submissionId": a.k.eli_submission })).await.unwrap_err();
        assert!(
            matches!(&e, CoreError::Invalid { field, message } if field == "submissionId" && message.contains("isn't linked to a textbook section")),
            "{e:?}"
        );
        assert!(a.requests().is_empty(), "the model is not called");
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// Every example must be an answer Hearth sent, once per pattern; otherwise the whole answer
    /// is refused and nothing is stored (no text fallback for this feature).
    #[tokio::test]
    async fn misconception_examples_must_be_given_refs() {
        let mut a = AiKit::new("misconceptions").await;
        let (_, sub) = section_work(&a, ["2/5", "3/7", "5/6"]).await;
        for examples in [["wa1", "wa9"], ["wa1", "wa1"]] {
            a.mock_with(|m| m.on("misconceptions@1", [reply(&examples)]));
            let e = a.run(&a.k.guardian, "misconceptions", json!({ "submissionId": sub })).await.unwrap_err();
            assert!(e.to_string().contains("output.patterns[0].examples[1]"), "{examples:?}: {e:?}");
        }
        assert_eq!(a.count("ai_draft").await, 0, "all or nothing");
    }

    fn warnings(d: &Value) -> Vec<String> {
        d["payload"]["meta"]["warnings"]
            .as_array()
            .map(|a| a.iter().filter_map(|w| w.as_str().map(String::from)).collect())
            .unwrap_or_default()
    }

    /// Gate 24, q14: a count or rate the model makes up about the child's work is marked "Check
    /// numbers" (never blocked); quoting the student's own answers is not.
    #[tokio::test]
    async fn misconceptions_flags_made_up_numbers() {
        let mut a = AiKit::new("misconceptions").await;
        let (_, sub) = section_work(&a, ["2/5", "3/7", "5/6"]).await;
        let pattern = |explanation: &str| {
            MockReply::Json(json!({
                "patterns": [{
                    "name": "Adds the denominators",
                    "explanation": explanation,
                    "examples": ["wa1", "wa2"],
                    "sure": "low",
                    "tryThis": "Use fraction bars.",
                }],
                "none": "",
            }))
        };
        a.mock_with(|m| m.on("misconceptions@1", [pattern("Adds denominators in 8 of the 9 problems (89%).")]));
        a.run(&a.k.guardian, "misconceptions", json!({ "submissionId": sub })).await.unwrap();
        let d = a.pending("misconceptions").await.pop().unwrap();
        assert!(warnings(&d).contains(&"number_not_in_evidence".to_string()), "{d}");
        assert_eq!(d["payload"]["meta"]["unsourced"], json!(["8", "9", "89"]));
        a.k.guardian("draft.discard", json!({ "id": d["id"] })).await.unwrap();

        // The student's answers, the problem labels and the right count were sent: no warning.
        a.mock_with(|m| {
            m.on("misconceptions@1", [pattern("Problems 1 and 2 (2/5 and 3/7) add the bottoms; 1 was right.")])
        });
        a.run(&a.k.guardian, "misconceptions", json!({ "submissionId": sub })).await.unwrap();
        let d = a.pending("misconceptions").await.pop().unwrap();
        assert!(!warnings(&d).contains(&"number_not_in_evidence".to_string()), "{d}");
        assert!(d["payload"]["meta"].get("unsourced").is_none(), "{d}");
    }

    /// No clear pattern is a valid answer: the note says so and lists no examples.
    #[tokio::test]
    async fn misconceptions_can_find_no_pattern() {
        let mut a = AiKit::new("misconceptions").await;
        let (_, sub) = section_work(&a, ["2/5", "3/7", "5/6"]).await;
        let none = json!({ "patterns": [], "none": "These two answers don't share a clear pattern yet." });
        a.mock_with(|m| m.on("misconceptions@1", [MockReply::Json(none)]));
        a.run(&a.k.guardian, "misconceptions", json!({ "submissionId": sub })).await.unwrap();
        let drafts = a.pending("misconceptions").await;
        let data = &drafts[0]["payload"]["data"];
        assert_eq!(data["body"], "These two answers don't share a clear pattern yet.");
        assert_eq!(data["sections"], json!([]));
    }

    /// Adult audience: a co-teacher runs it and the draft waits in the guardian's inbox (the
    /// co-teacher gets only where it went); nothing changes.
    #[tokio::test]
    async fn misconceptions_runs_for_a_coteacher() {
        let a = AiKit::new("misconceptions").await;
        let (_, sub) = section_work(&a, ["2/5", "3/7", "5/6"]).await;
        let before = a.live_counts().await;
        let out = a.run(&a.k.coteacher, "misconceptions", json!({ "submissionId": sub })).await.unwrap();
        assert_eq!((out["status"].as_str(), out["count"].as_u64()), (Some("pending"), Some(1)));
        assert!(out.get("draftIds").is_none() && out.get("summary").is_none(), "{out}");
        assert_eq!(a.pending("misconceptions").await.len(), 1, "pending in the guardian's draft.list");
        assert_eq!(a.live_counts().await, before);
    }

    /// Another household's submission is NotFound before anything is read or sent; a student is
    /// refused (the feature is never theirs).
    #[tokio::test]
    async fn misconceptions_refuses_another_households_ids() {
        let mut a = AiKit::new("misconceptions").await;
        let (_, sub) = section_work(&a, ["2/5", "3/7", "5/6"]).await;
        let b = a.other_household("misconceptions").await;
        let e = a.run(&b, "misconceptions", json!({ "submissionId": sub })).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        let input = json!({ "feature": "misconceptions", "input": { "submissionId": sub } });
        let e = a.k.as_student(&a.k.eli, "ai.run", input).await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);
    }
}
