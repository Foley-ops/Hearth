//! S340 · Ask Hearth (`ask_hearth`, D2, guardian, needs tools): a question about the household's
//! own records, typed at the top of the drafts inbox. The model gets today's date, the current
//! term and the students with their courses and textbooks (refs and titles only), and looks the
//! rest up with Hearth's read tools (`tools::specs`): the MCP read tools, run in-process as the
//! guardian, plus Hearth's own time totals. Each lookup is its own logged gateway call; ids never
//! reach the model (`tools::run` turns refs into ids and ids into refs, fail-closed).
//!
//! The answer must cite the records it used, by ref; a ref Hearth never handed out refuses the
//! answer. It becomes one pending `documents` draft (`kind: "ask_hearth"`) with the question and
//! its citations (record kind, local id and title). Accepting it writes nothing. Numbers in the
//! answer must be ones the prompt or a tool result held, or the inbox says "Check numbers".

use std::sync::LazyLock;

use async_trait::async_trait;
use chrono::Utc;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::books::textbooks;
use hearth_core::{CoreError, CoreResult, courses, students};
use serde::Deserialize;
use serde_json::{Value, json};

use super::common::{self, cut};
use super::{AiFeature, Context, Refs, kind_name, records};
use crate::Ctx;
use crate::commands::mcp;
use crate::commands::proposals::Proposal;
use crate::registry::parse;

pub struct AskHearth;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("ask_hearth").expect("ask_hearth is in FEATURES"));

/// The question's length limits (the form's too).
const MIN_QUESTION: usize = 3;
const MAX_QUESTION: usize = 500;
/// The most students, courses per student and textbooks per student the prompt carries (input
/// schema `maxItems`).
const MAX_STUDENTS: usize = 12;
const MAX_COURSES: usize = 20;
const MAX_TEXTBOOKS: usize = 8;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    question: String,
}

impl AskHearth {
    async fn build(&self, ctx: &Ctx, req: Req) -> CoreResult<Context> {
        let question = req.question.trim().to_string();
        let n = question.chars().count();
        if n < MIN_QUESTION {
            return Err(CoreError::invalid("question", "Ask a question about your records"));
        }
        if n > MAX_QUESTION {
            return Err(CoreError::invalid("question", "Keep the question to 500 characters"));
        }
        let actor = ctx.actor()?.clone();
        let pool = ctx.pool();
        let today = common::local_today(ctx, Utc::now()).await?;
        let term = match records::term_scope(ctx, None).await {
            Ok(t) => t.brief(),
            Err(CoreError::Invalid { .. }) => json!({ "included": false }),
            Err(e) => return Err(e),
        };

        let mut refs = Refs::default();
        let mut subjects = vec![];
        let mut list = vec![];
        for s in students::list(pool, &actor.household_id, false).await?.into_iter().take(MAX_STUDENTS) {
            let (mut brief, s) = records::student_brief(ctx, &s.id, &mut refs).await?;
            let sref = brief["ref"].as_str().unwrap_or_default().to_string();
            refs.set_title(&sref, &s.display_name);
            let mut course_list = vec![];
            for c in courses::list(pool, &actor.household_id, Some(&s.id)).await?.into_iter().take(MAX_COURSES) {
                let r = refs.add("c", &c.row.id);
                refs.set_title(&r, &c.row.title);
                course_list.push(json!({ "ref": r, "title": cut(c.row.title.trim(), 120) }));
            }
            let mut books = vec![];
            for t in textbooks::list(pool, &actor, Some(&s.id)).await?.into_iter().take(MAX_TEXTBOOKS) {
                let r = refs.add("x", &t.row.id);
                refs.set_title(&r, &t.book.title);
                books.push(json!({ "ref": r, "title": cut(t.book.title.trim(), 120) }));
            }
            brief["courses"] = json!(course_list);
            brief["textbooks"] = json!(books);
            subjects.push(s.id.clone());
            list.push(brief);
        }
        let prompt = json!({
            "today": today.format("%Y-%m-%d").to_string(),
            "term": term,
            "students": list,
            "question": question,
        });
        let keep = json!({ "question": question, "evidence": [] });
        // Tool results may hold any student's records, so every student is a subject.
        Ok(Context::new(prompt, DataClass::D2, subjects, refs).with_keep(keep))
    }
}

#[async_trait]
impl AiFeature for AskHearth {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        self.build(ctx, req).await
    }

    /// One `documents` draft: the answer, with each record it cites (kind, local id, title). A ref
    /// Hearth never handed out, or an answer that cites nothing, is refused.
    async fn drafts(&self, _ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let answered = out["answered"].as_bool().unwrap_or(false);
        let answer = out["answer"].as_str().unwrap_or("").trim();
        if answer.is_empty() {
            return Err(CoreError::invalid("answer", "The answer is empty"));
        }
        let mut citations: Vec<Value> = vec![];
        let mut seen: Vec<String> = vec![];
        for (i, cite) in out["citations"].as_array().into_iter().flatten().enumerate() {
            let r = cite["ref"].as_str().unwrap_or("").trim().to_string();
            let (kind, id) = c.refs.get(&r).ok_or_else(|| {
                CoreError::invalid(format!("citations[{i}].ref"), "That isn't one of the records Hearth gave the AI")
            })?;
            if seen.contains(&r) {
                continue;
            }
            seen.push(r.clone());
            let mut item = json!({ "type": kind_name(kind), "id": id });
            if let Some(t) = c.refs.title(&r) {
                item["title"] = json!(t);
            }
            if let Some(n) = cite["note"].as_str().map(str::trim).filter(|n| !n.is_empty()) {
                item["note"] = json!(n);
            }
            citations.push(item);
        }
        if answered && citations.is_empty() {
            return Err(CoreError::invalid("citations", "An answer must cite the records it used"));
        }
        let question = c.keep["question"].as_str().unwrap_or_default();
        let title = format!("Ask Hearth: {}", cut(question, 80));
        let mut p = Proposal::document(
            "ask_hearth",
            &title,
            answer,
            json!({ "question": question, "answered": answered, "citations": citations }),
        );
        p.meta = json!({ "summary": title });
        Ok(vec![p])
    }

    fn numbers_from_evidence(&self) -> bool {
        true
    }

    fn tools(&self) -> &'static [&'static str] {
        &mcp::ASK_TOOLS
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hearth_core::ai::mock::MockReply;
    use hearth_core::ai::types::{ChatRequest, Part};

    use super::*;
    use crate::ai_features::testing::AiKit;
    use crate::ai_features::tools;

    const KEY: &str = "ask_hearth@1";

    fn input() -> Value {
        json!({ "question": "What does Eli still have to do in Math 5?" })
    }

    fn fixture() -> MockReply {
        let text =
            std::fs::read_to_string(crate::ai_features::testing::fixtures("ask_hearth").join("ask_hearth_1.json"))
                .unwrap();
        serde_json::from_str(&text).unwrap()
    }

    fn tool(name: &str, args: Value) -> MockReply {
        MockReply::ToolCall { name: name.into(), args }
    }

    fn answer(v: Value) -> MockReply {
        MockReply::Json(v)
    }

    /// The Kit plus a Fall term (so `{{term}}` is real), with ask_hearth on.
    async fn kit() -> AiKit {
        let a = AiKit::new("ask_hearth").await;
        a.k.guardian("term.create", json!({ "name": "Fall term", "startDate": "2026-08-17", "endDate": "2026-12-18" }))
            .await
            .unwrap();
        a
    }

    /// The tool results sent back to the model in one request: (content, is_error).
    fn results(r: &ChatRequest) -> Vec<(String, bool)> {
        r.messages
            .iter()
            .flat_map(|m| &m.parts)
            .filter_map(|p| match p {
                Part::ToolResult { content, is_error, .. } => Some((content.clone(), *is_error)),
                _ => None,
            })
            .collect()
    }

    fn last_result(r: &ChatRequest) -> (String, bool) {
        match r.messages.last().and_then(|m| m.parts.last()) {
            Some(Part::ToolResult { content, is_error, .. }) => (content.clone(), *is_error),
            other => panic!("the last part is not a tool result: {other:?}"),
        }
    }

    async fn ask_rows(a: &AiKit) -> Vec<String> {
        sqlx::query_scalar("SELECT outcome FROM ai_call_log WHERE feature_key='ask_hearth' ORDER BY rowid")
            .fetch_all(&a.k.app.pool)
            .await
            .unwrap()
    }

    /// The tables accepting an Ask Hearth draft could touch: none. (`progress_flag` is left out:
    /// reading progress refreshes flags, as opening the Progress page does, ADR-104.)
    async fn live(a: &AiKit) -> Vec<(&'static str, String)> {
        let mut v = a.live_counts().await;
        v.push(("term", a.count("term").await.to_string()));
        v.push(("structure_node", a.count("structure_node").await.to_string()));
        v
    }

    /// The Check: tool calls through the mock. Two lookups, then the answer; every turn is a logged
    /// call; ids and names never reach the model; the answer cites records by ref and lands in the
    /// drafts inbox; nothing else changes until the guardian accepts, and accepting writes nothing.
    #[tokio::test]
    async fn ask_hearth_answers_with_tool_calls_and_cites_records() {
        let mut a = kit().await;
        a.mock_with(|m| {
            m.on(
                KEY,
                [
                    tool("hearth_list_assignments", json!({ "studentId": "s1", "status": "in_progress" })),
                    tool("hearth_get_gradebook", json!({ "studentId": "s1", "courseId": "c1" })),
                    fixture(),
                ],
            )
        });
        let before = live(&a).await;
        let out = a.run(&a.k.guardian, "ask_hearth", input()).await.unwrap();

        let reqs = a.requests();
        assert_eq!(reqs.len(), 3, "two lookups, then the answer");
        // Request 2 carries the model's own call (refs, as it sent them) and the masked result.
        let PromptTurns { uses, .. } = turns(&reqs[1]);
        assert_eq!(uses, vec![json!({ "studentId": "s1", "status": "in_progress" })]);
        let (content, is_error) = last_result(&reqs[1]);
        assert!(!is_error, "{content}");
        assert!(content.contains("\"a1\"") && content.contains("Math 5"), "{content}");
        assert!(!content.contains(&a.k.eli_assignment) && !content.contains(&a.k.course), "{content}");
        assert_eq!(reqs[2].messages.len(), 5, "the template's message and two tool turns each way");
        let sent = a.sent();
        for never in [&a.k.eli, &a.k.june, &a.k.eli_textbook, &a.k.course, &a.k.eli_assignment] {
            assert!(!sent.contains(never.as_str()), "an id reached the model");
        }
        assert!(!sent.contains("Eli") && !sent.contains("June"), "names are masked");
        assert!(reqs.iter().all(|r| r.tools.len() == 8), "every turn offers the read tools");

        let drafts = a.pending("ask_hearth").await;
        assert_eq!(out["draftIds"].as_array().unwrap().len(), 1);
        assert_eq!(drafts.len(), 1);
        let d = &drafts[0];
        assert_eq!((d["source"].as_str(), d["promptVersion"].as_str()), (Some("ai"), Some("ask_hearth@1")));
        assert_eq!((d["targetType"].as_str(), d["payload"]["op"].as_str()), (Some("documents"), Some("create")));
        let data = &d["payload"]["data"];
        assert_eq!(data["kind"], "ask_hearth");
        assert_eq!(data["question"], "What does Eli still have to do in Math 5?");
        assert!(data["body"].as_str().unwrap().contains("Eli has one Math 5 assignment"), "names restored");
        assert_eq!(
            data["citations"][0],
            json!({ "type": "assignment", "id": a.k.eli_assignment, "title": "Section 4.3", "note": "still to do" })
        );
        assert_eq!(data["citations"][1]["id"], json!(a.k.course));
        assert_eq!(data["citations"][1]["title"], "Math 5");
        assert!(d["payload"]["meta"]["warnings"].as_array().is_none_or(|w| w.is_empty()), "{d}");

        assert_eq!(ask_rows(&a).await, ["ok", "ok", "ok"], "every turn is a logged call");
        assert_eq!(live(&a).await, before, "a pending draft changes nothing");
        let id = d["id"].as_str().unwrap();
        let accepted = a.k.guardian("draft.accept", json!({ "id": id })).await.unwrap();
        assert_eq!(accepted["result"], Value::Null, "accepting writes nothing");
        assert_eq!(live(&a).await, before);
    }

    struct PromptTurns {
        uses: Vec<Value>,
    }

    fn turns(r: &ChatRequest) -> PromptTurns {
        let uses = r
            .messages
            .iter()
            .flat_map(|m| &m.parts)
            .filter_map(|p| match p {
                Part::ToolUse { input, .. } => Some(input.clone()),
                _ => None,
            })
            .collect();
        PromptTurns { uses }
    }

    /// A ref Hearth never handed out is the tool's error, for the model to correct; the run still
    /// ends with its answer.
    #[tokio::test]
    async fn ask_hearth_unknown_ref_is_a_tool_error() {
        let mut a = kit().await;
        a.mock_with(|m| {
            m.on(
                KEY,
                [
                    tool("hearth_list_assignments", json!({ "studentId": "s9" })),
                    tool("hearth_list_assignments", json!({ "studentId": "s1", "status": "in_progress" })),
                    fixture(),
                ],
            )
        });
        a.run(&a.k.guardian, "ask_hearth", input()).await.unwrap();
        let reqs = a.requests();
        let (content, is_error) = last_result(&reqs[1]);
        assert!(is_error && content.contains("isn't one of the records"), "{content}");
        assert_eq!(a.pending("ask_hearth").await.len(), 1);
    }

    /// The model can never pass a raw id: the tool doesn't run.
    #[tokio::test]
    async fn ask_hearth_raw_ids_are_refused() {
        let mut a = kit().await;
        let eli = a.k.eli.clone();
        a.mock_with(|m| {
            m.on(
                KEY,
                [
                    tool("hearth_get_gradebook", json!({ "studentId": eli })),
                    answer(json!({ "answered": false, "answer": "I couldn't look that up.", "citations": [] })),
                ],
            )
        });
        a.run(&a.k.guardian, "ask_hearth", input()).await.unwrap();
        let reqs = a.requests();
        assert_eq!(reqs.len(), 2);
        let (content, is_error) = last_result(&reqs[1]);
        assert!(is_error && content.contains("isn't one of the records"), "{content}");
        assert!(results(&reqs[1]).iter().all(|(c, _)| !c.contains("Math 5")), "the gradebook was never read");
        assert!(!a.sent().contains(&a.k.eli), "the raw id the model wrote is masked like any id");
        let d = a.pending("ask_hearth").await;
        assert_eq!(d.len(), 1, "\"not in the records\" is still an answer");
        assert_eq!(d[0]["payload"]["data"]["answered"], false);
    }

    /// A tool Ask Hearth doesn't offer (compliance creates tasks; drafts write) is refused.
    #[tokio::test]
    async fn ask_hearth_other_tools_are_refused() {
        let mut a = kit().await;
        a.mock_with(|m| m.on(KEY, [tool("hearth_get_compliance", json!({})), fixture()]));
        a.run(&a.k.guardian, "ask_hearth", input()).await.unwrap_err();
        let (content, is_error) = last_result(&a.requests()[1]);
        assert!(is_error && content.contains("can't use that tool"), "{content}");
    }

    /// "Answers cite records": an answer that cites nothing is refused, and nothing is stored.
    #[tokio::test]
    async fn ask_hearth_answer_must_cite() {
        let mut a = kit().await;
        a.mock_with(|m| m.on(KEY, [answer(json!({ "answered": true, "answer": "Lots.", "citations": [] }))]));
        let e = a.run(&a.k.guardian, "ask_hearth", input()).await.unwrap_err();
        assert!(e.to_string().contains("must cite the records"), "{e:?}");
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// A citation of a ref Hearth never gave refuses the answer.
    #[tokio::test]
    async fn ask_hearth_unknown_citation_is_refused() {
        let mut a = kit().await;
        a.mock_with(|m| {
            m.on(KEY, [answer(json!({ "answered": true, "answer": "Done.", "citations": [{ "ref": "a7" }] }))])
        });
        let e = a.run(&a.k.guardian, "ask_hearth", input()).await.unwrap_err();
        assert!(e.to_string().contains("citations[0].ref"), "{e:?}");
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// At most six lookups: the seventh call's tool request ends the run, and nothing is stored.
    #[tokio::test]
    async fn ask_hearth_stops_after_six_lookups() {
        let mut a = kit().await;
        a.mock_with(|m| m.on(KEY, [tool("hearth_list_students", json!({}))]));
        let e = a.run(&a.k.guardian, "ask_hearth", input()).await.unwrap_err();
        assert!(e.to_string().contains("too many lookups"), "{e:?}");
        assert_eq!(ask_rows(&a).await.len(), tools::MAX_LOOKUPS + 1);
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// A number in the answer that no prompt or tool result held is flagged "Check numbers".
    #[tokio::test]
    async fn ask_hearth_numbers_must_come_from_records() {
        let mut a = kit().await;
        a.mock_with(|m| {
            m.on(
                KEY,
                [
                    tool("hearth_list_assignments", json!({ "studentId": "s1" })),
                    answer(json!({ "answered": true, "answer": "Student A did 42 hours of math.", "citations": [{ "ref": "a1" }] })),
                ],
            )
        });
        a.run(&a.k.guardian, "ask_hearth", input()).await.unwrap();
        let d = a.pending("ask_hearth").await;
        let warnings = d[0]["payload"]["meta"]["warnings"].as_array().cloned().unwrap_or_default();
        assert!(warnings.contains(&json!("number_not_in_evidence")), "{warnings:?}");
        assert_eq!(d[0]["payload"]["meta"]["unsourced"], json!(["42"]));
    }

    /// Hours come from code (the time totals tool): the answer cites them, unflagged.
    #[tokio::test]
    async fn ask_hearth_hours_come_from_code() {
        let mut a = kit().await;
        // Eli's 45-minute Math block on Tue 2026-11-10 is done.
        hearth_core::scheduler::ops::set_status(
            &a.k.app.pool,
            &a.k.guardian,
            &a.k.eli_block,
            "2026-11-10T15:00:00Z",
            "done",
        )
        .await
        .unwrap();
        a.mock_with(|m| {
            m.on(
                KEY,
                [
                    tool(tools::TIME_TOTALS, json!({ "studentId": "s1", "from": "2026-11-09", "to": "2026-11-15" })),
                    answer(json!({ "answered": true,
                                   "answer": "Student A did 0.8 hours (45 minutes) of school from 2026-11-09 to 2026-11-15.",
                                   "citations": [{ "ref": "s1" }] })),
                ],
            )
        });
        a.run(&a.k.guardian, "ask_hearth", json!({ "question": "How many hours did Eli do this week?" }))
            .await
            .unwrap();
        let (content, is_error) = last_result(&a.requests()[1]);
        assert!(!is_error, "{content}");
        let totals: Value = serde_json::from_str(&content).unwrap();
        assert_eq!((totals["minutes"].as_i64(), totals["hours"].as_str()), (Some(45), Some("0.8")), "{totals}");
        assert_eq!(totals["studentId"], "s1");
        let d = a.pending("ask_hearth").await;
        assert!(d[0]["payload"]["meta"]["warnings"].as_array().is_none_or(|w| w.is_empty()), "{}", d[0]);
        assert_eq!(d[0]["payload"]["data"]["citations"][0]["type"], "student");
    }

    /// Long results are cut to fit, never refused for an ordinary question.
    #[tokio::test]
    async fn ask_tool_results_fit() {
        let mut a = kit().await;
        for n in 0..150 {
            hearth_core::assignments::create(
                &a.k.app.pool,
                &a.k.guardian,
                hearth_core::assignments::AssignmentInput {
                    course_id: a.k.course.clone(),
                    student_id: a.k.eli.clone(),
                    title: format!("Practice {n}"),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        }
        a.mock_with(|m| {
            m.on(
                KEY,
                [
                    tool("hearth_list_assignments", json!({ "studentId": "s1" })),
                    tool("hearth_get_progress", json!({ "studentId": "s1", "range": "term" })),
                    fixture(),
                ],
            )
        });
        a.run(&a.k.guardian, "ask_hearth", input()).await.unwrap();
        let reqs = a.requests();
        let r = results(&reqs[2]);
        assert_eq!(r.len(), 2);
        for (content, is_error) in &r {
            assert!(!is_error && content.len() <= tools::MAX_RESULT, "{}", &content[..content.len().min(300)]);
        }
        let list: Value = serde_json::from_str(&r[0].0).unwrap();
        assert_eq!(list["assignments"].as_array().unwrap().len(), tools::MAX_LIST);
        assert_eq!(list["truncated"], true);
        let progress: Value = serde_json::from_str(&r[1].0).unwrap();
        assert!(progress["summary"]["scope"].is_object(), "{progress}");
        assert!(progress["summary"].get("a3").is_none(), "chart series are left out");
    }

    /// Stop during a lookup: the turn in flight is logged as cancelled and nothing is stored.
    #[tokio::test]
    async fn ask_hearth_cancel_mid_lookup() {
        let mut a = kit().await;
        a.mock_with(|m| m.on(KEY, [tool("hearth_list_students", json!({})), MockReply::Hang]));
        let id = a.k.guardian("ai.run", json!({ "feature": "ask_hearth", "input": input() })).await.unwrap()["runId"]
            .as_str()
            .unwrap()
            .to_string();
        for _ in 0..200 {
            if ask_rows(&a).await == ["ok", "started"] {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(ask_rows(&a).await, ["ok", "started"], "the second turn is in flight");
        a.k.guardian("ai.run.cancel", json!({ "runId": id })).await.unwrap();
        let e = a.follow(&a.k.guardian, &id).await.unwrap_err();
        assert!(matches!(e, CoreError::Conflict(ref m) if m == "Cancelled"), "{e:?}");
        assert_eq!(ask_rows(&a).await, ["ok", "cancelled"]);
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// The question is checked before anything is read or sent.
    #[tokio::test]
    async fn ask_hearth_needs_a_question() {
        let a = kit().await;
        let e = a.run(&a.k.guardian, "ask_hearth", json!({ "question": " a " })).await.unwrap_err();
        assert!(matches!(e, CoreError::Invalid { ref field, .. } if field == "question"), "{e:?}");
        assert!(a.requests().is_empty());
    }

    /// Another household's guardian sees only their own records: A's ids never become refs, and the
    /// prompt holds only B's students. (A raw id from A is refused like any raw id.)
    #[tokio::test]
    async fn ask_hearth_refuses_another_households_ids() {
        let mut a = kit().await;
        let b = a.other_household("ask_hearth").await;
        let eli = a.k.eli.clone();
        a.mock_with(|m| {
            m.on(
                KEY,
                [
                    tool("hearth_get_gradebook", json!({ "studentId": eli })),
                    answer(json!({ "answered": false, "answer": "Not in your records.", "citations": [] })),
                ],
            )
        });
        a.run(&b, "ask_hearth", input()).await.unwrap();
        let reqs = a.requests();
        let (content, is_error) = last_result(&reqs[1]);
        assert!(is_error && content.contains("isn't one of the records"), "{content}");
        let sent = a.sent();
        assert!(!sent.contains("Section 4.3") && !sent.contains("Sample Math 5"), "A's records never reach B's model");
        assert!(!sent.contains(&a.k.eli), "{sent}");
        let theirs: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_draft WHERE household_id=?")
            .bind(&a.k.guardian.household_id)
            .fetch_one(&a.k.app.pool)
            .await
            .unwrap();
        assert_eq!(theirs, 0, "A's inbox is untouched");
    }

    /// The co-teacher can't ask (a guardian feature).
    #[tokio::test]
    async fn ask_hearth_is_for_guardians() {
        let a = kit().await;
        let e = a.run(&a.k.coteacher, "ask_hearth", input()).await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
        assert!(a.requests().is_empty());
    }
}
