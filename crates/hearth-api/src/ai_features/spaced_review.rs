//! S328 · Spaced review quizzes (`spaced_review`, D1, small tier, adult): "Spaced review quiz (AI)"
//! on a textbook's Structure page. Code picks the finished sections due for review today on a
//! fixed spacing schedule (`spacing::review_picks`: 2, 7, 21, 45 and 90 days after each was marked
//! done), and the model writes two original problems for each, which code mixes into one quiz.
//!
//! The model sees only structure: the book's title, each chosen section's label as the family typed
//! it (behind a ref, never an id), the student's grade label (never a name, an age or the date of
//! birth), how many problems per section and which quiz this is (`materials::round`). Never a done
//! date, a minute, a first-try result or a mastery band: the schedule alone chooses, so the prompt
//! stays D1. Hearth stores no book text or problems, so none can be sent; the guardian's private
//! key is never read.
//!
//! Every problem must name one of the sections it was given, be original (`materials::original`)
//! and use no placeholder name (`materials::no_labels`); every section needs a problem. One failure
//! refuses the whole answer and nothing is stored. The answer becomes one group of two pending
//! drafts (`materials::practice_drafts`): a review assignment due on the next school day (code, not
//! the model) and a guardian-only answer sheet. Nothing changes until the guardian accepts.

use std::sync::LazyLock;

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::analytics::textbooks as metrics;
use hearth_core::books::{structure, textbooks};
use hearth_core::{CoreError, CoreResult, household, students, time};
use serde::Deserialize;
use serde_json::{Value, json};

use super::common::{self, cut};
use super::materials::{self, PracticeKeep, PracticeOut, Problem};
use super::spacing;
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::{Proposal, at};
use crate::registry::parse;

pub struct SpacedReview;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("spaced_review").expect("spaced_review is in FEATURES"));

/// Problems per chosen section (the quiz has at most `MAX_PICKS * PER_SECTION`, within the output
/// schema's `maxItems`).
pub const PER_SECTION: usize = 2;
/// The longest section label or book title a prompt carries (input schema `maxLength`).
const TITLE_MAX: usize = 200;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    /// One of the household's textbooks, linked to a course.
    textbook_id: String,
}

/// The answer as the output schema shapes it.
#[derive(Deserialize)]
struct ReviewOut {
    title: String,
    problems: Vec<Tagged>,
}

#[derive(Deserialize)]
struct Tagged {
    section: String,
    text: String,
    answer: String,
}

impl SpacedReview {
    async fn build(&self, ctx: &Ctx, req: Req, now: DateTime<Utc>) -> CoreResult<Context> {
        let actor = ctx.actor()?;
        let pool = ctx.pool();
        // Household- and student-scoped: another household's textbook is NotFound.
        let tb = textbooks::get(pool, actor, &req.textbook_id).await?;
        let course_id = tb
            .row
            .course_id
            .clone()
            .ok_or_else(|| CoreError::invalid("textbookId", "Link this textbook to a course first"))?;
        let student = students::get_in(pool, actor, &tb.row.student_id).await?;
        let tz = household::get(pool, &actor.household_id).await?.tz();
        let today = time::local_date(now, tz);

        // The schedule (code): finished sections whose review day fell this week. Only titled
        // sections can be reviewed: a bare "1.2" tells the model nothing to practise.
        let book = metrics::load(pool, &tb.row.id, tz).await?;
        let all = structure::nodes(pool, &tb.row.id).await?;
        let titled =
            |id: &str| all.iter().any(|n| n.id == id && n.title.as_deref().is_some_and(|t| !t.trim().is_empty()));
        if !book.sections.iter().any(|s| s.done) {
            return Err(CoreError::invalid(
                "textbookId",
                "Mark a section done first. Review comes from finished sections",
            ));
        }
        let candidates: Vec<metrics::Section> =
            book.sections.iter().filter(|s| s.done && titled(&s.node_id)).cloned().collect();
        let picks = spacing::review_picks(&candidates, today);
        if picks.is_empty() {
            return Err(CoreError::invalid(
                "textbookId",
                "Give the finished sections titles first, so the AI knows what to review",
            ));
        }

        // The due date (code, before any model call): the next school day after today.
        let (cal, has_terms, days) = common::school_days(ctx, today).await?;
        let due = common::next_school_days(&cal, has_terms, today + Duration::days(1), &days, 1)?[0];
        let round = materials::round(ctx, self.key(), &tb.row.id).await?;

        let mut refs = Refs::default();
        let mut sections: Vec<Value> = vec![];
        let mut chosen: Vec<Value> = vec![];
        for p in &picks {
            let r = refs.add("n", &p.node_id);
            let label = cut(p.label.trim(), TITLE_MAX);
            sections.push(json!({ "ref": r, "label": label }));
            chosen.push(json!({ "ref": r, "label": label, "interval": p.interval }));
        }
        let prompt = json!({
            "book": cut(tb.book.title.trim(), TITLE_MAX),
            "level": materials::level(&student),
            "sections": sections,
            "perSection": PER_SECTION.to_string(),
            "round": round.to_string(),
        });
        let keep = json!({
            "studentId": student.id,
            "courseId": course_id,
            "textbookId": tb.row.id,
            "due": time::format_date(due),
            "picks": chosen,
            "forbidden": materials::originality_list(&tb.book.title, &all),
        });
        Ok(Context::new(prompt, DataClass::D1, vec![student.id.clone()], refs).with_keep(keep))
    }
}

#[async_trait]
impl AiFeature for SpacedReview {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        self.build(ctx, req, Utc::now()).await
    }

    /// Every problem's section resolved through the refs Hearth gave, every problem original and
    /// free of placeholder names, every section with a problem; then up to [`PER_SECTION`] per
    /// section, mixed one from each section in turn, become the review assignment (due on the
    /// day code chose) and the answer sheet. The student, course, textbook, due date, points and
    /// modes come from code; the model's words are only the title, the problems and the answers.
    async fn drafts(&self, ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let k = &c.keep;
        let answer: ReviewOut = serde_json::from_value(out.clone())
            .map_err(|_| CoreError::invalid("problems", "The answer isn't a review quiz"))?;
        let picks = k["picks"].as_array().cloned().unwrap_or_default();
        let mut by_pick: Vec<Vec<&Tagged>> = vec![vec![]; picks.len()];
        for (i, p) in answer.problems.iter().enumerate() {
            c.refs.id("n", &p.section, "section").map_err(|e| at("problems", i, e))?;
            let slot = picks.iter().position(|x| x["ref"].as_str() == Some(p.section.trim()));
            // Every ref Hearth gave is a pick, so a resolved ref always has its slot.
            if let Some(s) = slot {
                by_pick[s].push(p);
            }
        }
        // The whole answer is checked, so a field named in an error is the model's own index.
        let texts: Vec<&str> = answer.problems.iter().map(|p| p.text.as_str()).collect();
        let forbidden: Vec<String> = serde_json::from_value(k["forbidden"].clone()).unwrap_or_default();
        materials::original("problems", &texts, &forbidden)?;
        materials::no_labels("problems", &texts)?;
        if let Some(l) = hearth_core::ai::pseudo::leftover_label(&answer.title) {
            return Err(CoreError::invalid("title", format!("The AI used a placeholder name ({l})")));
        }
        if let Some(s) = by_pick.iter().position(Vec::is_empty) {
            let label = picks[s]["label"].as_str().unwrap_or_default();
            return Err(CoreError::invalid("problems", format!("Each section needs a problem; none for {label}")));
        }

        // Mixed: one problem from each section in turn (book order), at most PER_SECTION each.
        let mut problems: Vec<Problem> = vec![];
        for round in 0..PER_SECTION {
            for list in &by_pick {
                if let Some(p) = list.get(round) {
                    problems.push(Problem { text: p.text.clone(), answer: p.answer.clone() });
                }
            }
        }
        let quiz = PracticeOut { title: answer.title.clone(), problems };
        let str_of = |key: &str| k[key].as_str().unwrap_or_default().to_string();
        let (student_id, course_id, textbook_id, due) =
            (str_of("studentId"), str_of("courseId"), str_of("textbookId"), str_of("due"));
        let labels: Vec<Value> = picks.iter().map(|p| p["label"].clone()).collect();
        let joined = labels.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("; ");
        let keep = PracticeKeep {
            student_id: &student_id,
            course_id: &course_id,
            category: "review",
            due: Some(due.clone()),
            target_id: &textbook_id,
            section: &joined,
        };
        let mut list = materials::practice_drafts(ctx, &quiz, &keep).await?;
        // Why these sections: their labels and the spacing interval that made each due (null for a
        // top-up), for the inbox. The dated draft (the assignment) also carries its code-computed
        // due date (materials C16).
        let spacing: Vec<Value> = picks.iter().map(|p| p["interval"].clone()).collect();
        for p in &mut list {
            p.meta = json!({ "sections": labels, "spacing": spacing });
            if p.target_type == "assignments" {
                p.meta["dueDates"] = json!([due]);
            }
        }
        Ok(list)
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;
    use hearth_core::books::structure;

    use super::*;
    use crate::ai_features::testing::{AiKit, local_today, seed_answer_key, seed_first_tries};

    /// Kit's "Sample Math 5" has chapter 1 with sections 1.1 (`eli_node`) and 1.2, untitled.
    async fn sections(a: &AiKit) -> (String, String) {
        let tree = structure::tree(&a.k.app.pool, &a.k.guardian, &a.k.eli_textbook).await.unwrap();
        (tree[0].children[0].node.id.clone(), tree[0].children[1].node.id.clone())
    }

    async fn retitle(a: &AiKit, id: &str, title: &str) {
        let pool = &a.k.app.pool;
        let n = structure::get_node(pool, &a.k.guardian, id).await.unwrap();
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

    /// Marks `id` done, `ago` days before today (household time; noon in Chicago).
    async fn done_ago(a: &AiKit, id: &str, ago: i64) {
        structure::set_status(&a.k.app.pool, &a.k.guardian, id, "done").await.unwrap();
        let day = local_today(&a.k).await - Duration::days(ago);
        sqlx::query("UPDATE structure_event SET at = ? WHERE node_id = ? AND kind = 'done'")
            .bind(format!("{}T18:00:00Z", time::format_date(day)))
            .bind(id)
            .execute(&a.k.app.pool)
            .await
            .unwrap();
    }

    /// The fixture's household: 1.1 and 1.2 titled, done 7 and 2 days ago (both due).
    async fn kit() -> (AiKit, String, String) {
        let a = AiKit::new("spaced_review").await;
        let (s1, s2) = sections(&a).await;
        retitle(&a, &s1, "Adding unlike denominators").await;
        retitle(&a, &s2, "Subtracting unlike denominators").await;
        done_ago(&a, &s1, 7).await;
        done_ago(&a, &s2, 2).await;
        (a, s1, s2)
    }

    fn input(a: &AiKit) -> Value {
        json!({ "textbookId": a.k.eli_textbook })
    }

    fn reply(problems: &[(&str, &str)]) -> MockReply {
        let list: Vec<Value> =
            problems.iter().map(|(s, t)| json!({ "section": s, "text": t, "answer": "1/2" })).collect();
        MockReply::Json(json!({ "title": "Review quiz", "problems": list }))
    }

    /// The template check and the S328 Check: a mixed review of the sections the spacing schedule
    /// chose lands in the guardian's drafts inbox as one group of two pending drafts (the review
    /// assignment, due on the next school day, and the answer sheet); nothing changes until the
    /// guardian accepts, and accepting the assignment creates it through `assignment.create`.
    #[tokio::test]
    async fn spaced_review_lands_in_the_drafts_inbox() {
        let (a, s1, s2) = kit().await;
        let before = a.live_counts().await;
        let out = a.run(&a.k.guardian, "spaced_review", input(&a)).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"], "the one model call is in the AI log");
        let drafts = a.pending("spaced_review").await;
        assert_eq!(drafts.len(), 2, "{drafts:#?}");
        let ids: Vec<Value> = drafts.iter().map(|d| d["id"].clone()).collect();
        assert_eq!(out["draftIds"], json!(ids));
        assert_eq!(out["summary"], "Review quiz: fractions");
        assert!(drafts.iter().all(|d| d["source"] == "ai" && d["promptVersion"] == "spaced_review@1"));
        let group = &drafts[0]["payload"]["meta"]["groupId"];
        assert!(group.is_string() && drafts.iter().all(|d| &d["payload"]["meta"]["groupId"] == group));
        assert!(drafts.iter().all(|d| d["targetId"] == json!(a.k.eli_textbook)));
        for d in &drafts {
            let meta = &d["payload"]["meta"];
            assert_eq!(
                meta["sections"],
                json!(["1.1 Adding unlike denominators", "1.2 Subtracting unlike denominators"])
            );
            assert_eq!(meta["spacing"], json!([7, 2]), "why each section is due: 7 and 2 days after done");
            assert!(meta["warnings"].is_null(), "{meta}");
        }

        // The review assignment: mixed (one problem from each section in turn), due on the next
        // school day, graded by the parent, no structure node, no answers.
        let asg = &drafts[0];
        assert_eq!((asg["targetType"].as_str(), asg["payload"]["op"].as_str()), (Some("assignments"), Some("create")));
        let data = &asg["payload"]["data"];
        let labels: Vec<&str> =
            data["items"].as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap()).collect();
        assert_eq!(
            labels,
            [
                "You pour 1/4 cup of juice and then 1/8 cup more. How much juice is that?",
                "Find 5/6 - 1/3.",
                "Find 1/3 + 1/6.",
                "A ribbon is 7/8 yard long. You cut off 1/4 yard. How much is left?",
            ]
        );
        let ctx = Ctx::new(a.k.app.clone(), Some(a.k.guardian.clone()), None);
        let due = common::school_days_after(&ctx, &[1]).await.unwrap()[0];
        assert_eq!(data["dueDate"], time::format_date(due));
        assert_eq!(asg["payload"]["meta"]["dueDates"], json!([time::format_date(due)]), "the date shows in the inbox");
        assert!(drafts[1]["payload"]["meta"]["dueDates"].is_null(), "the answer sheet isn't dated");
        assert_eq!((data["category"].as_str(), data["pointsPossible"].as_i64()), (Some("review"), Some(4)));
        assert_eq!((data["gradingMode"].as_str(), data["answerMode"].as_str()), (Some("parent"), Some("answer")));
        assert_eq!((data["courseId"].clone(), data["studentId"].clone()), (json!(a.k.course), json!(a.k.eli)));
        assert!(data.get("structureNodeId").is_none(), "{data}");
        assert!(!data.to_string().contains("3/8 cup"), "answers never go on the assignment");

        // The answer sheet: a guardian-only document with each problem and its answer.
        let sheet = &drafts[1];
        assert_eq!(
            (sheet["targetType"].as_str(), sheet["payload"]["op"].as_str()),
            (Some("documents"), Some("create"))
        );
        let doc = &sheet["payload"]["data"];
        assert_eq!(
            (doc["kind"].as_str(), doc["title"].as_str()),
            (Some("answer_sheet"), Some("Answers: Review quiz: fractions"))
        );
        let body = doc["body"].as_str().unwrap();
        assert!(body.contains("1. You pour 1/4 cup") && body.contains("Answer: 3/8 cup"), "{body}");
        assert!(body.contains("4. A ribbon") && body.contains("Answer: 5/8 yard"), "{body}");

        // A pending draft changes nothing.
        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");

        // The model saw titles behind refs, the level and the options; never a name, an id, a date
        // or a progress number.
        let sent = a.sent();
        let today = local_today(&a.k).await;
        for never in [
            "Eli",
            a.k.eli.as_str(),
            s1.as_str(),
            s2.as_str(),
            a.k.eli_textbook.as_str(),
            a.k.course.as_str(),
            &time::format_date(today - Duration::days(7)),
            &time::format_date(due),
            "%",
            "firstTry",
            "band",
            "minutes",
        ] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        for want in [
            "Sample Math 5",
            r#"\"ref\": \"n1\""#,
            "1.1 Adding unlike denominators",
            r#"\"ref\": \"n2\""#,
            "1.2 Subtracting unlike denominators",
            "Write 2 NEW problems",
            "This is quiz 1",
        ] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }
        let log: Vec<String> =
            sqlx::query_scalar("SELECT data_class FROM ai_call_log").fetch_all(&a.k.app.pool).await.unwrap();
        assert_eq!(log, ["D1"]);

        // Accepting the assignment creates it (4 items, due as drafted) through `assignment.create`.
        let (assignments, items) = (a.count("assignment").await, a.count("assignment_item").await);
        let r = a.k.guardian("draft.accept", json!({ "id": asg["id"] })).await.unwrap();
        let made = &r["result"];
        assert_eq!(
            (made["title"].as_str(), made["category"].as_str()),
            (Some("Review quiz: fractions"), Some("review"))
        );
        assert_eq!(made["dueDate"], time::format_date(due));
        assert_eq!(made["structureNodeId"], Value::Null);
        assert_eq!((a.count("assignment").await, a.count("assignment_item").await), (assignments + 1, items + 4));
        a.k.guardian("draft.accept", json!({ "id": sheet["id"] })).await.unwrap();
        assert!(a.pending("spaced_review").await.is_empty());
    }

    /// An answer that names a section Hearth didn't give, leaves a section out, copies a title or
    /// uses a placeholder name is refused whole: the field is named and nothing is stored.
    #[tokio::test]
    async fn spaced_review_unknown_section_stores_nothing() {
        let (mut a, _, _) = kit().await;
        a.mock_with(|m| {
            m.on(
                "spaced_review@1",
                [
                    reply(&[("n9", "Find 1/2 + 1/3."), ("n2", "Find 3/4 - 1/8.")]),
                    reply(&[("n1", "Find 1/2 + 1/3."), ("n1", "Find 1/4 + 1/8.")]),
                    reply(&[("n1", "Find 1/2 + 1/3."), ("n2", "Subtracting Unlike Denominators")]),
                    reply(&[("n1", "Student A has 1/2 of a pie. Add 1/3."), ("n2", "Find 3/4 - 1/8.")]),
                ],
            )
        });
        let cases = [
            ("output.problems[0].section", "isn't one of the records"),
            ("output.problems", "Each section needs a problem; none for 1.2 Subtracting unlike denominators"),
            ("output.problems[1].text", "word for word"),
            ("output.problems[0].text", "placeholder name (Student A)"),
        ];
        for (i, (field, words)) in cases.into_iter().enumerate() {
            let e = a.run(&a.k.guardian, "spaced_review", input(&a)).await.unwrap_err();
            let msg = e.to_string();
            assert!(matches!(e, CoreError::Unavailable(_)), "case {i}: {e:?}");
            assert!(msg.contains(field) && msg.contains(words), "case {i}: {msg}");
            assert_eq!(a.count("ai_draft").await, 0, "case {i}: nothing stored");
        }
        assert_eq!(a.requests().len(), 4, "each refused answer was forgotten, so each case asked again");
    }

    /// The schedule alone chooses: first-try results never change what is sent (the same prompt,
    /// so a cache hit returning the same drafts), and the answer key is never read or sent.
    #[tokio::test]
    async fn spaced_review_sends_no_progress_data() {
        let (a, s1, _) = kit().await;
        let first = a.run(&a.k.guardian, "spaced_review", input(&a)).await.unwrap();
        seed_first_tries(&a.k, &s1, &[("1.1.1", false), ("1.1.2", false), ("1.1.3", false), ("1.1.4", true)]).await;
        seed_answer_key(&a.k, &a.k.eli_textbook, &[("1.1.1", "ZEBRA-42")]).await;
        let again = a.run(&a.k.guardian, "spaced_review", input(&a)).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok", "cache_hit"], "the same prompt after first tries were recorded");
        assert_eq!(again["draftIds"], first["draftIds"]);
        let sent = a.sent();
        assert!(!sent.contains("ZEBRA-42") && !sent.contains("25") && !sent.contains("weak"), "{sent}");
    }

    /// Another household's textbook is NotFound before anything is read or sent; a co-teacher (an
    /// adult feature) may ask, and learns only that drafts wait in the guardian's inbox.
    #[tokio::test]
    async fn spaced_review_refuses_another_households_ids() {
        let (mut a, _, _) = kit().await;
        let b = a.other_household("spaced_review").await;
        let e = a.run(&b, "spaced_review", input(&a)).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);

        let out = a.run(&a.k.coteacher, "spaced_review", input(&a)).await.unwrap();
        assert_eq!(out, json!({ "status": "pending", "where": crate::commands::proposals::INBOX, "count": 2 }));
        assert_eq!(a.pending("spaced_review").await.len(), 2);
    }

    /// Refused before any model call: an unknown field, a book with nothing done, and finished
    /// sections with no titles. A section done long ago still makes a quiz (a top-up).
    #[tokio::test]
    async fn spaced_review_checks_the_request_first() {
        let a = AiKit::new("spaced_review").await;
        let (s1, s2) = sections(&a).await;
        let e = a.run(&a.k.guardian, "spaced_review", json!({ "textbookId": a.k.eli_textbook, "bookText": "…" })).await;
        assert!(matches!(&e, Err(CoreError::Invalid { field, .. }) if field == "payload"), "{e:?}");
        let e = a.run(&a.k.guardian, "spaced_review", input(&a)).await.unwrap_err();
        assert!(
            matches!(&e, CoreError::Invalid { field, message } if field == "textbookId" && message.contains("Mark a section done")),
            "{e:?}"
        );
        done_ago(&a, &s1, 40).await;
        let e = a.run(&a.k.guardian, "spaced_review", input(&a)).await.unwrap_err();
        assert!(
            matches!(&e, CoreError::Invalid { field, message } if field == "textbookId" && message.contains("titles")),
            "{e:?}"
        );
        assert!(a.requests().is_empty());

        // 1.1 titled and done 40 days ago (not due): topped up, it alone is the quiz.
        retitle(&a, &s1, "Adding unlike denominators").await;
        let mut a = a;
        a.mock_with(|m| m.on("spaced_review@1", [reply(&[("n1", "Find 1/2 + 1/3."), ("n1", "Find 1/4 + 1/8.")])]));
        a.run(&a.k.guardian, "spaced_review", input(&a)).await.unwrap();
        let drafts = a.pending("spaced_review").await;
        assert_eq!(drafts[0]["payload"]["meta"]["spacing"], json!([null]));
        assert_eq!(drafts[0]["payload"]["data"]["items"].as_array().unwrap().len(), 2);
        assert!(!a.sent().contains(&s2));
    }
}
