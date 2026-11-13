//! S320 · Mastery gap review (`mastery_review`, D2, guardian): "Make a review plan (AI)" on a
//! textbook's B3 mastery map. Code picks the weak and shaky sections (first-try share under 75%,
//! at least [`MIN_PROBLEMS`] problems tried), the problems missed on the first try (item labels
//! only), and the school days the review work falls due. The model only chooses up to six of those
//! sections, orders them and says why in one sentence each.
//!
//! The answer becomes one group of pending drafts: a document (the plan: why each section, and the
//! problems to redo) plus one `assignments`/`create` per chosen section (title "Review: <section>",
//! one item per missed problem label, due on the next school days in turn), each checked now as
//! `assignment.create` will check it. Nothing changes until the guardian accepts a draft.
//!
//! Review assignments carry **no `structureNodeId`** (the section is the draft's `target_id` and
//! `meta.section`), so redoing them never changes the book's own B1 times, B3 mastery or flags
//! (ADR-117, ADR-118). Without a node nothing is auto-checked either: they are graded by the parent, against
//! the parent's own key. The answer key is never read here, and no problem text exists to send.

use std::sync::LazyLock;

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::analytics::Range;
use hearth_core::analytics::summary;
use hearth_core::analytics::textbooks as metrics;
use hearth_core::books::textbooks;
use hearth_core::{CoreError, CoreResult, students, time};
use serde::Deserialize;
use serde_json::{Value, json};

use super::common::{self, cut};
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::{self, Proposal, at, required_text};
use crate::registry::parse;

pub struct MasteryReview;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("mastery_review").expect("mastery_review is in FEATURES"));

/// A section counts as a gap only with at least this many problems tried on the first try.
pub const MIN_PROBLEMS: i64 = 3;
/// The weakest sections sent (book order in the prompt).
const MAX_SECTIONS: usize = 8;
/// Sections the plan may review (the output schema's `maxItems`); one due date each.
const MAX_REVIEWS: usize = 6;
/// Missed problem labels kept per section (the review's items).
const MAX_MISSED: usize = 20;
/// The B3 bands that are gaps.
const GAP_BANDS: [&str; 2] = ["weak", "shaky"];

/// Review assignments' fixed fields (code, not the model).
const ANSWER_MODE: &str = "answer";
const GRADING_MODE: &str = "parent";
const CATEGORY: &str = "Practice";
const STEP: &str = "Redo the problems you missed the first time.";
/// The document's line under each section.
const REDO: &str = "Problems to redo:";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    textbook_id: String,
}

impl MasteryReview {
    async fn build(&self, ctx: &Ctx, req: Req, now: DateTime<Utc>) -> CoreResult<Context> {
        let actor = ctx.actor()?;
        let pool = ctx.pool();
        // Household- and student-scoped; then the Progress page's own guardian check.
        let tb = textbooks::get(pool, actor, &req.textbook_id).await?;
        let (_, tz) = summary::scope(pool, actor, &tb.row.student_id, Range::Term, now).await?;
        let course_id = tb
            .row
            .course_id
            .clone()
            .ok_or_else(|| CoreError::invalid("textbookId", "Link this textbook to a course first"))?;
        let s = students::get_in(pool, actor, &tb.row.student_id).await?;

        // The gaps (B3, code): weak or shaky with enough problems, weakest first, then book order.
        let book = metrics::load(pool, &tb.row.id, tz).await?;
        let cells = metrics::mastery_map(&book);
        let mut gaps: Vec<usize> = (0..cells.len())
            .filter(|i| GAP_BANDS.contains(&cells[*i].band.as_str()) && cells[*i].problems >= MIN_PROBLEMS)
            .collect();
        gaps.sort_by(|a, b| {
            let pct = |i: &usize| cells[*i].first_try_pct.unwrap_or(0.0);
            pct(a).total_cmp(&pct(b)).then(a.cmp(b))
        });
        gaps.truncate(MAX_SECTIONS);
        gaps.sort_unstable();
        if gaps.is_empty() {
            return Err(CoreError::invalid("textbookId", format!("No weak or shaky sections in {} yet", book.title)));
        }

        let misses = metrics::first_try_misses(pool, actor, &tb.row.id).await?;
        let today = time::local_date(now, tz);
        let (cal, has_terms, days) = common::school_days(ctx, today).await?;
        let due = common::next_school_days(&cal, has_terms, today + Duration::days(1), &days, MAX_REVIEWS)?;

        let mut refs = Refs::default();
        let mut sections: Vec<Value> = vec![];
        let mut nodes = serde_json::Map::new();
        for i in gaps {
            let (sec, cell) = (&book.sections[i], &cells[i]);
            let label = match cut(sec.label.trim(), 120) {
                l if l.is_empty() => format!("Section {}", i + 1),
                l => l,
            };
            let missed: Vec<String> = misses.get(&sec.node_id).cloned().unwrap_or_default();
            let r = refs.add("n", &sec.node_id);
            sections.push(json!({
                "ref": r,
                "label": label,
                "firstTryPct": cell.first_try_pct.unwrap_or(0.0).round().clamp(0.0, 100.0) as i64,
                "band": cell.band,
                "problems": cell.problems,
                "rightFirstTry": sec.first_try_correct,
                "missed": missed.len(),
            }));
            let kept: Vec<String> = missed.into_iter().take(MAX_MISSED).collect();
            nodes.insert(r, json!({ "label": label, "missed": kept }));
        }
        let title = cut(book.title.trim(), 200);
        let prompt = json!({ "student": common::student_brief(&s), "book": title, "sections": sections });
        let keep = json!({
            "studentId": s.id,
            "courseId": course_id,
            "textbookId": tb.row.id,
            "title": format!("Review plan: {title}"),
            "nodes": nodes,
            "due": due.iter().map(|d| time::format_date(*d)).collect::<Vec<_>>(),
        });
        Ok(Context::new(prompt, DataClass::D2, vec![s.id.clone()], refs).with_keep(keep))
    }
}

#[async_trait]
impl AiFeature for MasteryReview {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        self.build(ctx, req, Utc::now()).await
    }

    /// One document (the plan) and one review assignment per chosen section, in the model's
    /// order. Each section must be one Hearth sent, at most once. The course, student, items
    /// (missed labels), modes and due dates come from code; the model's words are only the
    /// summary and each "why".
    async fn drafts(&self, ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let k = &c.keep;
        let summary_text = required_text("summary", out["summary"].as_str().unwrap_or(""))?;
        let list = out["reviews"].as_array().cloned().unwrap_or_default();
        if list.is_empty() {
            return Err(CoreError::invalid("reviews", "Pick at least one section"));
        }
        let due = k["due"].as_array().cloned().unwrap_or_default();
        let mut seen: Vec<String> = vec![];
        let mut sections: Vec<Value> = vec![];
        let mut work: Vec<Proposal> = vec![];
        for (i, rev) in list.iter().enumerate() {
            let one = async {
                let r = rev["section"].as_str().unwrap_or("").trim().to_string();
                let node = c.refs.id("n", &r, "section")?.to_string();
                if seen.contains(&r) {
                    return Err(CoreError::invalid("section", "Each section can be reviewed once"));
                }
                let why = required_text("why", rev["why"].as_str().unwrap_or(""))?;
                let due = due
                    .get(i)
                    .cloned()
                    .ok_or_else(|| CoreError::invalid("section", "At most six sections can be reviewed"))?;
                let n = &k["nodes"][&r];
                let label = n["label"].as_str().unwrap_or_default().to_string();
                let missed: Vec<String> = serde_json::from_value(n["missed"].clone()).unwrap_or_default();
                let items: Vec<Value> = missed.iter().map(|l| json!({ "label": l })).collect();
                let data = json!({
                    "courseId": k["courseId"],
                    "studentId": k["studentId"],
                    "title": format!("Review: {label}"),
                    "steps": [{ "id": "do", "label": STEP }],
                    "items": items,
                    "answerMode": if missed.is_empty() { "checkoff" } else { ANSWER_MODE },
                    "gradingMode": GRADING_MODE,
                    "category": CATEGORY,
                    "dueDate": due,
                });
                let meta = json!({ "section": { "label": label } });
                let mut p = proposals::assignment_create(ctx, data, meta).await?;
                p.target_id = Some(node);
                Ok::<_, CoreError>((r, label, missed, why, p))
            }
            .await
            .map_err(|e| at("reviews", i, e))?;
            let (r, label, missed, why, p) = one;
            seen.push(r);
            let body = if missed.is_empty() { why } else { format!("{why}\n{REDO} {}", missed.join(", ")) };
            sections.push(json!({ "heading": label, "body": body }));
            work.push(p);
        }
        let title = k["title"].as_str().unwrap_or("Review plan");
        let mut doc = Proposal::document(
            "mastery_review",
            title,
            &summary_text,
            json!({ "sections": sections, "studentIds": [k["studentId"]], "textbookId": k["textbookId"] }),
        );
        doc.meta = json!({ "summary": title });
        let mut all = vec![doc];
        all.extend(work);
        Ok(all)
    }

    fn numbers_from_evidence(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;

    use super::*;
    use crate::ai_features::testing::{AiKit, local_today, seed_answer_key, seed_first_tries};

    fn warnings(d: &Value) -> Vec<String> {
        d["payload"]["meta"]["warnings"]
            .as_array()
            .map(|w| w.iter().map(|x| x.as_str().unwrap().to_string()).collect())
            .unwrap_or_default()
    }

    async fn ctx_for(a: &AiKit) -> Ctx {
        Ctx::new(a.k.app.clone(), Some(a.k.guardian.clone()), None)
    }

    /// The second section of Eli's "Sample Math 5" (1.2).
    async fn second_node(a: &AiKit) -> String {
        let tz = hearth_core::household::get(&a.k.app.pool, &a.k.guardian.household_id).await.unwrap().tz();
        metrics::load(&a.k.app.pool, &a.k.eli_textbook, tz).await.unwrap().sections[1].node_id.clone()
    }

    /// Section 1.1: 2 of 6 right on the first try (weak, 33%); section 1.2: 3 of 4 (solid).
    async fn seed_gaps(a: &AiKit) -> String {
        let tries = [("1", true), ("2", true), ("3", false), ("4", false), ("5", false), ("6", false)];
        seed_first_tries(&a.k, &a.k.eli_node, &tries).await;
        let second = second_node(a).await;
        seed_first_tries(&a.k, &second, &[("1", true), ("2", true), ("3", true), ("4", false)]).await;
        second
    }

    async fn b3(a: &AiKit) -> Vec<metrics::MasteryCell> {
        let tz = hearth_core::household::get(&a.k.app.pool, &a.k.guardian.household_id).await.unwrap().tz();
        metrics::mastery_map(&metrics::load(&a.k.app.pool, &a.k.eli_textbook, tz).await.unwrap())
    }

    /// The S320 Check: the weak section of the mastery map becomes one group of pending drafts
    /// (the plan and a review assignment of the missed problems) in the guardian's inbox; dates,
    /// items and modes come from code; nothing changes until the guardian accepts, and then the
    /// assignment is made through `assignment.create`.
    #[tokio::test]
    async fn mastery_review_lands_in_the_drafts_inbox() {
        let a = AiKit::new("mastery_review").await;
        seed_gaps(&a).await;
        let today = local_today(&a.k).await;
        let before = a.live_counts().await;

        let out = a.run(&a.k.guardian, "mastery_review", json!({ "textbookId": a.k.eli_textbook })).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"], "the one model call is in the AI log");
        let drafts = a.pending("mastery_review").await;
        assert_eq!(drafts.len(), 2, "{drafts:#?}");
        let ids: Vec<Value> = drafts.iter().map(|d| d["id"].clone()).collect();
        assert_eq!(out["draftIds"], json!(ids));
        assert_eq!(out["status"], "pending");
        assert!(drafts.iter().all(|d| d["source"] == "ai" && d["promptVersion"] == "mastery_review@1"));
        let group = &drafts[0]["payload"]["meta"]["groupId"];
        assert!(group.is_string() && drafts.iter().all(|d| &d["payload"]["meta"]["groupId"] == group));
        assert!(
            drafts.iter().all(|d| !warnings(d).contains(&"number_not_in_evidence".to_string())),
            "every number the answer cites was sent: {drafts:#?}"
        );
        let shape: Vec<(&str, &str)> =
            drafts.iter().map(|d| (d["targetType"].as_str().unwrap(), d["payload"]["op"].as_str().unwrap())).collect();
        assert_eq!(shape, [("documents", "create"), ("assignments", "create")]);

        // The plan: the model's summary and reason, with the problems to redo (from code).
        let doc = &drafts[0]["payload"]["data"];
        assert_eq!(
            (doc["kind"].as_str(), doc["title"].as_str()),
            (Some("mastery_review"), Some("Review plan: Sample Math 5"))
        );
        assert!(doc["body"].as_str().unwrap().contains("Eli got 2 of 6 right"), "names restored: {doc}");
        assert_eq!((doc["textbookId"].clone(), doc["studentIds"].clone()), (json!(a.k.eli_textbook), json!([a.k.eli])));
        assert_eq!(doc["sections"][0]["heading"], "1.1");
        assert_eq!(doc["sections"][0]["body"], "Only 33% right on the first try.\nProblems to redo: 3, 4, 5, 6");

        // The review: the missed problems as items, due the next school day, graded by the parent,
        // and no structure node (the section is the target only).
        let (cal, has, days) = common::school_days(&ctx_for(&a).await, today).await.unwrap();
        let due = common::next_school_days(&cal, has, today + Duration::days(1), &days, 6).unwrap();
        let asg = &drafts[1];
        assert_eq!(asg["targetId"], json!(a.k.eli_node));
        assert_eq!(asg["payload"]["meta"]["section"]["label"], "1.1");
        let data = &asg["payload"]["data"];
        assert_eq!(data["items"], json!([{ "label": "3" }, { "label": "4" }, { "label": "5" }, { "label": "6" }]));
        assert_eq!((data["answerMode"].as_str(), data["gradingMode"].as_str()), (Some("answer"), Some("parent")));
        assert_eq!(data["dueDate"], json!(time::format_date(due[0])));
        assert_eq!(data["title"], "Review: 1.1");
        assert_eq!((data["courseId"].clone(), data["studentId"].clone()), (json!(a.k.course), json!(a.k.eli)));
        assert!(data.get("structureNodeId").is_none(), "{data}");

        // A pending draft changes nothing.
        assert_eq!(a.live_counts().await, before);

        // The model saw labels and refs, never a name or an id.
        let sent = a.sent();
        for never in ["Eli", a.k.eli.as_str(), a.k.eli_textbook.as_str(), a.k.eli_node.as_str(), a.k.course.as_str()] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        for want in ["Student A", "Sample Math 5", "\\\"ref\\\": \\\"n1\\\"", "\\\"rightFirstTry\\\": 2"] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }
        assert!(!sent.contains("1.2"), "a solid section is not a gap: {sent}");

        // Accepting makes the assignment through `assignment.create`; the plan writes nothing.
        let r = a.k.guardian("draft.accept", json!({ "id": asg["id"] })).await.unwrap();
        let made = &r["result"];
        assert_eq!(made["title"], "Review: 1.1");
        assert_eq!(made["structureNodeId"], Value::Null);
        assert_eq!(made["items"].as_array().unwrap().len(), 4);
        let got = a.k.guardian("assignment.get", json!({ "id": made["id"] })).await.unwrap();
        assert_eq!(got["dueDate"], json!(time::format_date(due[0])));
        a.k.guardian("draft.accept", json!({ "id": drafts[0]["id"] })).await.unwrap();
        assert!(a.pending("mastery_review").await.is_empty());
    }

    /// Only the gaps are sent (weak or shaky with enough problems), never the answer key; with no
    /// gap, or a textbook outside any course, the run is refused before the model is called.
    #[tokio::test]
    async fn mastery_review_sends_only_weak_sections_and_no_key() {
        let a = AiKit::new("mastery_review").await;
        // No first tries yet: nothing to review.
        let e = a.run(&a.k.guardian, "mastery_review", json!({ "textbookId": a.k.eli_textbook })).await.unwrap_err();
        assert!(
            matches!(&e, CoreError::Invalid { field, message } if field == "textbookId" && message.contains("No weak or shaky sections in Sample Math 5")),
            "{e:?}"
        );
        assert!(a.requests().is_empty(), "the model is not called");

        // 1.1 weak; 1.2 weak too, but on only two problems (too few to count).
        let tries = [("1", true), ("2", true), ("3", false), ("4", false), ("5", false), ("6", false)];
        seed_first_tries(&a.k, &a.k.eli_node, &tries).await;
        let second = second_node(&a).await;
        seed_first_tries(&a.k, &second, &[("1", false), ("2", false)]).await;
        seed_answer_key(&a.k, &a.k.eli_textbook, &[("1", "7/8"), ("3", "13/12")]).await;
        a.run(&a.k.guardian, "mastery_review", json!({ "textbookId": a.k.eli_textbook })).await.unwrap();
        let sent = a.sent();
        assert!(sent.contains("1.1"), "{sent}");
        assert!(!sent.contains("1.2"), "a section with too few problems is not a gap: {sent}");
        assert!(!sent.contains("7/8") && !sent.contains("13/12"), "the answer key is never sent");

        let c = MasteryReview
            .build(&ctx_for(&a).await, Req { textbook_id: a.k.eli_textbook.clone() }, Utc::now())
            .await
            .unwrap();
        assert_eq!(
            c.prompt["sections"],
            json!([{ "ref": "n1", "label": "1.1", "firstTryPct": 33, "band": "weak", "problems": 6,
                     "rightFirstTry": 2, "missed": 4 }])
        );
        assert_eq!(c.keep["nodes"]["n1"]["missed"], json!(["3", "4", "5", "6"]));
        assert_eq!(c.keep["due"].as_array().unwrap().len(), MAX_REVIEWS);

        // A textbook in no course can't get review assignments.
        let loose = hearth_core::books::textbooks::add(
            &a.k.app.pool,
            &a.k.guardian,
            hearth_core::books::textbooks::TextbookInput {
                book: Some(hearth_core::books::BookInput {
                    title: "Loose Book".into(),
                    kind: "textbook".into(),
                    ..Default::default()
                }),
                student_id: a.k.eli.clone(),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .row
        .id;
        let n = a.requests().len();
        let e = a.run(&a.k.guardian, "mastery_review", json!({ "textbookId": loose })).await.unwrap_err();
        assert!(
            matches!(&e, CoreError::Invalid { field, message } if field == "textbookId" && message.contains("course")),
            "{e:?}"
        );
        assert_eq!(a.requests().len(), n, "the model is not called");
    }

    /// A section Hearth didn't send, or the same one twice, is refused after the model answers, and
    /// nothing is stored.
    #[tokio::test]
    async fn mastery_review_refuses_sections_it_was_not_given() {
        let mut a = AiKit::new("mastery_review").await;
        seed_gaps(&a).await;
        for (reviews, want) in [
            (json!([{ "section": "n2", "why": "Solid already." }]), "output.reviews[0].section"),
            (
                json!([{ "section": "n1", "why": "Weak." }, { "section": "n1", "why": "Again." }]),
                "output.reviews[1].section",
            ),
        ] {
            let answer = json!({ "summary": "Review.", "reviews": reviews });
            a.mock_with(|m| m.on("mastery_review@1", [MockReply::Json(answer)]));
            let e =
                a.run(&a.k.guardian, "mastery_review", json!({ "textbookId": a.k.eli_textbook })).await.unwrap_err();
            assert!(e.to_string().contains(want), "{e:?}");
        }
        assert_eq!(a.count("ai_draft").await, 0, "all or nothing");
    }

    /// The review assignment has no structure node, so doing it (even all wrong) never moves the
    /// book's own mastery map: B3 stays computed from the book's own work.
    #[tokio::test]
    async fn mastery_review_accept_leaves_b3_unchanged() {
        let a = AiKit::new("mastery_review").await;
        seed_gaps(&a).await;
        seed_answer_key(&a.k, &a.k.eli_textbook, &[("3", "5"), ("4", "6"), ("5", "7"), ("6", "8")]).await;
        let map = b3(&a).await;
        let attempts = a.count("item_attempt").await;

        a.run(&a.k.guardian, "mastery_review", json!({ "textbookId": a.k.eli_textbook })).await.unwrap();
        let drafts = a.pending("mastery_review").await;
        let r = a.k.guardian("draft.accept", json!({ "id": drafts[1]["id"] })).await.unwrap();
        let work = r["result"]["id"].as_str().unwrap().to_string();

        // Eli does the review, every answer wrong, and turns it in.
        let d = a.k.as_student(&a.k.eli, "submission.getOrCreateDraft", json!({ "assignmentId": work })).await.unwrap();
        let sub = d["id"].clone();
        let answers: Vec<Value> = d["assignment"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| json!({ "itemId": i["id"], "value": "0" }))
            .collect();
        a.k.as_student(&a.k.eli, "submission.saveDraft", json!({ "id": sub, "answers": answers })).await.unwrap();
        let done = a.k.as_student(&a.k.eli, "submission.submit", json!({ "id": sub })).await.unwrap();
        assert_eq!(done["status"], "submitted");

        assert_eq!(b3(&a).await, map, "the mastery map is the book's own work only");
        assert_eq!(a.count("item_attempt").await, attempts, "a parent-graded review is never auto-checked");
    }

    /// Another household's textbook is NotFound before anything is read or sent; a co-teacher is
    /// refused (guardian-only feature).
    #[tokio::test]
    async fn mastery_review_refuses_another_households_ids() {
        let mut a = AiKit::new("mastery_review").await;
        let b = a.other_household("mastery_review").await;
        seed_gaps(&a).await;
        let e = a.run(&b, "mastery_review", json!({ "textbookId": a.k.eli_textbook })).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        let e = a.run(&a.k.coteacher, "mastery_review", json!({ "textbookId": a.k.eli_textbook })).await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);
    }
}
