//! S330 · Rubrics (`rubric`, D1, small tier, adult): "Rubric (AI)" on an assignment's row of the
//! Gradebook. The model writes 2 to 8 criteria with exactly the number of levels the parent asked
//! for (3 to 5, 4 by default), best first, each level a short label and a descriptor.
//!
//! The model sees only the assignment's title, how it is turned in, its category, its step labels
//! and how many items it has, the course's title, the student's grade label (never a name, an age
//! or the date of birth), the number of levels, which version this is (`materials::round`) and the
//! parent's optional focus as data. Never the student's work, a grade, a comment, an item's text or
//! any book text (Hearth stores none).
//!
//! Points come from code, never the model: the level at position j of L gets L − j points (4-3-2-1).
//! The answer becomes one pending `rubrics`/`create` draft on the assignment, checked now as
//! `rubric.save` checks it (`proposals::rubric_save`). Accepting saves a reusable rubric through
//! `rubric.save` and attaches it to the assignment; it can then be attached to other assignments
//! (`rubric.attach`). No grade or score is touched, before or after accept.

use std::sync::LazyLock;

use async_trait::async_trait;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::grading::rubrics;
use hearth_core::{CoreError, CoreResult, assignments, students};
use serde::Deserialize;
use serde_json::{Value, json};

use super::common::cut;
use super::materials;
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::{self, Proposal, at, required_text};
use crate::registry::parse;

pub struct Rubric;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("rubric").expect("rubric is in FEATURES"));

/// How many levels a criterion may have (the output schema's `minItems`/`maxItems`).
pub const MIN_LEVELS: u8 = 3;
pub const MAX_LEVELS: u8 = 5;
pub const DEFAULT_LEVELS: u8 = 4;
/// The longest focus the parent may type (the input schema's `maxLength`).
const FOCUS_MAX: usize = 200;
/// The longest assignment or course title, and step label, a prompt carries.
const TITLE_MAX: usize = 200;
/// How many step labels a prompt carries.
const STEPS_MAX: usize = 10;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    /// One of the household's assignments.
    assignment_id: String,
    /// 3 to 5 levels per criterion (4 when left out).
    levels: Option<u8>,
    /// What the parent wants the rubric to focus on (up to 200 characters).
    focus: Option<String>,
}

#[derive(Deserialize)]
struct LevelOut {
    label: String,
    descriptor: String,
}

#[derive(Deserialize)]
struct CriterionOut {
    label: String,
    levels: Vec<LevelOut>,
}

#[derive(Deserialize)]
struct RubricOut {
    title: String,
    criteria: Vec<CriterionOut>,
}

#[async_trait]
impl AiFeature for Rubric {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        let levels = req.levels.unwrap_or(DEFAULT_LEVELS);
        if !(MIN_LEVELS..=MAX_LEVELS).contains(&levels) {
            return Err(CoreError::invalid("levels", format!("Ask for {MIN_LEVELS} to {MAX_LEVELS} levels")));
        }
        let focus = req.focus.as_deref().unwrap_or_default().trim().to_string();
        if focus.chars().count() > FOCUS_MAX {
            return Err(CoreError::invalid("focus", format!("Keep the focus to {FOCUS_MAX} characters")));
        }
        let actor = ctx.actor()?;
        let pool = ctx.pool();
        // Household-scoped: another household's assignment is NotFound before anything else is read.
        let a = assignments::get(pool, &actor.household_id, &req.assignment_id).await?;
        let student = students::get_in(pool, actor, &a.row.student_id).await?;
        let before = match &a.row.rubric_id {
            Some(id) => Some(rubrics::get(pool, &actor.household_id, id).await?.title),
            None => None,
        };
        let steps: Vec<String> = a
            .steps
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| s["label"].as_str())
            .map(|l| cut(l.trim(), TITLE_MAX))
            .filter(|l| !l.is_empty())
            .take(STEPS_MAX)
            .collect();
        let title = cut(a.row.title.trim(), TITLE_MAX);
        let round = materials::round(ctx, self.key(), &a.row.id).await?;
        let prompt = json!({
            "assignment": {
                "title": title,
                "answerMode": a.row.answer_mode,
                "category": cut(a.row.category.as_deref().unwrap_or_default().trim(), 60),
                "steps": steps,
                "items": a.items.len(),
            },
            "course": cut(a.course_title.trim(), TITLE_MAX),
            "level": materials::level(&student),
            "levels": levels.to_string(),
            "focus": focus,
            "round": round.to_string(),
        });
        let keep = json!({
            "assignmentId": a.row.id,
            "assignment": title,
            "levels": levels,
            "before": before,
        });
        Ok(Context::new(prompt, DataClass::D1, vec![student.id.clone()], Refs::default()).with_keep(keep))
    }

    /// Every criterion must have exactly the levels asked for; points are set here from the order
    /// (best first). The assignment comes from code; the model's words are only the title, the
    /// criteria's labels and the levels' labels and descriptors.
    async fn drafts(&self, ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let k = &c.keep;
        let answer: RubricOut = serde_json::from_value(out.clone())
            .map_err(|_| CoreError::invalid("criteria", "The answer isn't a rubric"))?;
        let want = k["levels"].as_u64().unwrap_or(DEFAULT_LEVELS as u64) as usize;
        let mut criteria = Vec::with_capacity(answer.criteria.len());
        for (i, cr) in answer.criteria.iter().enumerate() {
            if cr.levels.len() != want {
                return Err(CoreError::invalid(format!("criteria[{i}].levels"), format!("Expected {want} levels")));
            }
            let label = required_text("label", &cr.label).map_err(|e| at("criteria", i, e))?;
            let mut levels = Vec::with_capacity(want);
            for (j, l) in cr.levels.iter().enumerate() {
                let field = format!("criteria[{i}].levels");
                let name = required_text("label", &l.label).map_err(|e| at(&field, j, e))?;
                let descriptor = required_text("descriptor", &l.descriptor).map_err(|e| at(&field, j, e))?;
                levels.push(json!({ "label": name, "points": (want - j) as i64, "descriptor": descriptor }));
            }
            criteria.push(json!({ "label": label, "levels": levels }));
        }
        let title = required_text("title", &answer.title)?;
        let assignment = k["assignment"].as_str().unwrap_or_default();
        let data = json!({ "title": title, "criteria": criteria, "assignmentId": k["assignmentId"] });
        let mut meta = json!({ "summary": format!("Rubric for {assignment}") });
        if let Some(old) = k["before"].as_str() {
            meta["before"] = json!({ "rubric": old });
        }
        Ok(vec![proposals::rubric_save(ctx, data, meta).await?])
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;

    use super::*;
    use crate::ai_features::testing::AiKit;

    fn input(a: &AiKit) -> Value {
        json!({ "assignmentId": a.k.eli_assignment })
    }

    fn reply(levels: &[&[&str]]) -> MockReply {
        let criteria: Vec<Value> = levels
            .iter()
            .enumerate()
            .map(|(i, ls)| {
                let ls: Vec<Value> =
                    ls.iter().map(|l| json!({ "label": l, "descriptor": format!("{l} work") })).collect();
                json!({ "label": format!("Criterion {}", i + 1), "levels": ls })
            })
            .collect();
        MockReply::Json(json!({ "title": "Quick rubric", "criteria": criteria }))
    }

    /// A second assignment of Eli's in the same course: "Section 4.4".
    async fn second_assignment(a: &AiKit) -> String {
        let r =
            a.k.guardian(
                "assignment.create",
                json!({ "courseId": a.k.course, "studentId": a.k.eli, "title": "Section 4.4", "answerMode": "answer" }),
            )
            .await
            .unwrap();
        r["id"].as_str().unwrap().to_string()
    }

    /// The template check: a rubric lands in the guardian's drafts inbox as one pending
    /// `rubrics`/`create` draft on the assignment, with points set in code (4-3-2-1); nothing
    /// changes until the guardian accepts.
    #[tokio::test]
    async fn rubric_lands_in_the_drafts_inbox() {
        let a = AiKit::new("rubric").await;
        let before = a.live_counts().await;
        let out = a.run(&a.k.guardian, "rubric", input(&a)).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"]);
        let drafts = a.pending("rubric").await;
        assert_eq!(drafts.len(), 1, "{drafts:#?}");
        let d = &drafts[0];
        assert_eq!(out["draftIds"], json!([d["id"]]));
        assert_eq!(out["summary"], "Rubric for Section 4.3");
        assert!(d["source"] == "ai" && d["promptVersion"] == "rubric@1");
        assert_eq!((d["targetType"].as_str(), d["payload"]["op"].as_str()), (Some("rubrics"), Some("create")));
        assert_eq!(d["targetId"], json!(a.k.eli_assignment));
        let data = &d["payload"]["data"];
        assert_eq!(data["title"], "Section 4.3 rubric");
        assert_eq!(data["assignmentId"], json!(a.k.eli_assignment));
        let criteria = data["criteria"].as_array().unwrap();
        assert_eq!(
            criteria.iter().map(|c| c["label"].as_str().unwrap()).collect::<Vec<_>>(),
            ["Ideas", "Organization"]
        );
        for c in criteria {
            let levels = c["levels"].as_array().unwrap();
            let points: Vec<i64> = levels.iter().map(|l| l["points"].as_i64().unwrap()).collect();
            assert_eq!(points, [4, 3, 2, 1], "points come from code, best first");
            let labels: Vec<&str> = levels.iter().map(|l| l["label"].as_str().unwrap()).collect();
            assert_eq!(labels, ["Strong", "Good", "Developing", "Beginning"]);
            assert!(levels.iter().all(|l| l["descriptor"].as_str().is_some_and(|s| !s.is_empty())));
        }
        let meta = &d["payload"]["meta"];
        assert!(meta["warnings"].is_null() && meta["before"].is_null() && meta["groupId"].is_null(), "{meta}");

        // A pending draft changes nothing: no rubric, no attachment, no grade.
        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");
        assert_eq!(a.count("rubric").await, 0);

        // The model saw the assignment's title, course, mode and size, the level and the options;
        // never a name, an id, an item's text or a grade.
        let sent = a.sent();
        for never in ["Eli", a.k.eli.as_str(), a.k.eli_assignment.as_str(), a.k.course.as_str(), "4.3.1"] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        for want in [
            "Section 4.3",
            "Math 5",
            "exactly 4 levels",
            "a school-age student",
            "This is version 1",
            r#"\"items\": 6"#,
        ] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }
        let log: Vec<String> =
            sqlx::query_scalar("SELECT data_class FROM ai_call_log").fetch_all(&a.k.app.pool).await.unwrap();
        assert_eq!(log, ["D1"]);
    }

    /// The S330 Check: accepting saves a reusable rubric through `rubric.save` and attaches it to
    /// the assignment; it can then be attached to a second assignment, and no grade is touched.
    #[tokio::test]
    async fn accepted_rubric_is_saved_and_reusable() {
        let a = AiKit::new("rubric").await;
        let out = a.run(&a.k.guardian, "rubric", input(&a)).await.unwrap();
        let grades = a.count("grade").await;
        let r = a.k.guardian("draft.accept", json!({ "id": out["draftIds"][0] })).await.unwrap();
        let saved = &r["result"];
        let id = saved["id"].as_str().unwrap().to_string();
        assert_eq!(saved["title"], "Section 4.3 rubric");
        assert_eq!(
            saved["criteria"][0]["levels"][0],
            json!({ "label": "Strong", "points": 4, "descriptor": "Every answer shows a clear method that fits the problem." })
        );

        let list = a.k.guardian("rubric.list", json!({})).await.unwrap();
        assert_eq!(list.as_array().unwrap().len(), 1);
        assert_eq!(list[0]["id"], json!(id));
        let got = a.k.guardian("assignment.get", json!({ "id": a.k.eli_assignment })).await.unwrap();
        assert_eq!(got["rubricId"], json!(id), "attached to the assignment it was written for");

        // Reusable: the same rubric on another assignment, without AI.
        let other = second_assignment(&a).await;
        let attached = a.k.guardian("rubric.attach", json!({ "assignmentId": other, "rubricId": id })).await.unwrap();
        assert_eq!(attached["rubricId"], json!(id));
        let got = a.k.guardian("assignment.get", json!({ "id": other })).await.unwrap();
        assert_eq!(got["rubricId"], json!(id));
        assert_eq!(a.count("rubric").await, 1, "one rubric, used twice");
        // A co-teacher sees it (they grade too).
        let co = a.k.as_actor(&a.k.coteacher, "rubric.list", json!({})).await.unwrap();
        assert_eq!(co.as_array().unwrap().len(), 1);

        assert_eq!(a.count("grade").await, grades, "no grade is touched");
        assert!(a.pending("rubric").await.is_empty());

        // Asking again for the assignment now names the attached rubric as the one it replaces.
        let mut a = a;
        a.mock_with(|m| m.on("rubric@1", [reply(&[&["A", "B", "C", "D"], &["A", "B", "C", "D"]])]));
        a.run(&a.k.guardian, "rubric", json!({ "assignmentId": a.k.eli_assignment, "focus": "neatness" }))
            .await
            .unwrap();
        let d = &a.pending("rubric").await[0];
        assert_eq!(d["payload"]["meta"]["before"], json!({ "rubric": "Section 4.3 rubric" }));
    }

    /// Each criterion must have exactly the levels asked for; one that doesn't refuses the whole
    /// answer, nothing is stored and the refused answer isn't cached. Three levels give 3-2-1.
    #[tokio::test]
    async fn rubric_level_mismatch_stores_nothing() {
        let mut a = AiKit::new("rubric").await;
        a.mock_with(|m| {
            m.on(
                "rubric@1",
                [
                    reply(&[&["A", "B", "C", "D"], &["A", "B", "C"]]),
                    reply(&[&["A", "B", "C", "D"], &["A", "B", "C", "D"]]),
                    reply(&[&["Strong", "Fair", "Weak"], &["Strong", "Fair", "Weak"]]),
                ],
            )
        });
        let e = a.run(&a.k.guardian, "rubric", input(&a)).await.unwrap_err();
        let msg = e.to_string();
        assert!(matches!(e, CoreError::Unavailable(_)), "{e:?}");
        assert!(msg.contains("output.criteria[1].levels") && msg.contains("Expected 4 levels"), "{msg}");
        assert_eq!(a.count("ai_draft").await, 0, "nothing stored");
        assert_eq!(a.count("ai_cache").await, 0, "the refused answer was forgotten");

        // Four levels when three were asked for: refused too.
        let three = json!({ "assignmentId": a.k.eli_assignment, "levels": 3 });
        let e = a.run(&a.k.guardian, "rubric", three.clone()).await.unwrap_err();
        assert!(e.to_string().contains("output.criteria[0].levels"), "{e}");
        assert_eq!(a.count("ai_draft").await, 0);

        a.run(&a.k.guardian, "rubric", three).await.unwrap();
        let d = &a.pending("rubric").await[0];
        let points: Vec<i64> = d["payload"]["data"]["criteria"][0]["levels"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["points"].as_i64().unwrap())
            .collect();
        assert_eq!(points, [3, 2, 1]);
        assert!(a.sent().contains("exactly 3 levels"));
        assert_eq!(a.requests().len(), 3, "every refused answer was a real model call");
    }

    /// The parent's focus travels inside a data fence; the request is checked before any model
    /// call; a repeat while the draft is pending is a cache hit with the same draft.
    #[tokio::test]
    async fn rubric_checks_the_request_and_fences_the_focus() {
        let a = AiKit::new("rubric").await;
        let id = a.k.eli_assignment.clone();
        let bad = [
            (json!({ "assignmentId": id, "levels": 2 }), "levels"),
            (json!({ "assignmentId": id, "levels": 6 }), "levels"),
            (json!({ "assignmentId": id, "focus": "x".repeat(201) }), "focus"),
            (json!({ "assignmentId": id, "points": [4, 3, 2, 1] }), "payload"),
        ];
        for (req, want) in bad {
            let e = a.run(&a.k.guardian, "rubric", req.clone()).await.unwrap_err();
            assert!(matches!(&e, CoreError::Invalid { field, .. } if field == want), "{req}: {e:?}");
        }
        assert!(a.requests().is_empty(), "nothing was sent");

        let req = json!({ "assignmentId": id, "focus": "  Showing the work  " });
        let first = a.run(&a.k.guardian, "rubric", req.clone()).await.unwrap();
        assert!(a.sent().contains(r"<data>\nShowing the work\n</data>"), "{}", a.sent());
        let again = a.run(&a.k.guardian, "rubric", req).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok", "cache_hit"]);
        assert_eq!(again["draftIds"], first["draftIds"]);
        assert_eq!(a.pending("rubric").await.len(), 1);
    }

    /// Another household's assignment is NotFound before anything is sent; a co-teacher (an adult
    /// feature) may ask and learns only that a draft waits; a student never reaches it.
    #[tokio::test]
    async fn rubric_refuses_another_households_ids() {
        let mut a = AiKit::new("rubric").await;
        let b = a.other_household("rubric").await;
        let e = a.run(&b, "rubric", input(&a)).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);

        let out = a.run(&a.k.coteacher, "rubric", input(&a)).await.unwrap();
        assert_eq!(out, json!({ "status": "pending", "where": proposals::INBOX, "count": 1 }));
        // Only a guardian can accept it.
        let d = &a.pending("rubric").await[0];
        let e = a.k.as_actor(&a.k.coteacher, "draft.accept", json!({ "id": d["id"] })).await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
        assert_eq!(a.count("rubric").await, 0);

        let student = a.k.student_actor(&a.k.eli);
        let e = a.run(&student, "rubric", input(&a)).await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    }
}
