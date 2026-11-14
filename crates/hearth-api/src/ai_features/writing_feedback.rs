//! S334 · Writing feedback with suggested score (`writing_feedback`, D2, long tier, adult):
//! "Suggest feedback (AI)" on the typed-work card of the review page. The model reads the
//! student's turned-in typed work against the rubric attached to the assignment (S330's store, or
//! another of the household's rubrics the guardian picks) and, for every rubric line, suggests a
//! level, writes a short comment to the student and quotes the work as evidence.
//!
//! The model sees only the student's grade label (never a name, age or date of birth), the
//! assignment's title, the rubric's lines (by ref) and levels, and the work itself as plain text in
//! a data fence. Never comments, notes, grades, other submissions, the answer key or book text.
//!
//! **Scores come from code, never the model.** The model picks a level; the suggested score is
//! that level's points in the guardian's own rubric, and the total and maximum are sums computed
//! here. A level the line doesn't have, a line suggested twice, a line left out or a line Hearth
//! never gave refuses the whole answer. A quote that isn't in the work is dropped (warning
//! `quote_not_in_work`), and a comment that seems to state a score is flagged
//! (`score_in_comment`), because accepted comments are visible to the student.
//!
//! The answer becomes one pending `feedback`/`create` draft (`proposals::feedback`). Its `data` is
//! exactly `comment.add`'s request: the code-composed comment, with no score in it. The suggested
//! score lives only in `meta`, which `draft.accept` never reads, and no draft target maps to
//! `grade.set`, so the grade stays empty until the guardian sets it in the grade form.

use std::sync::LazyLock;

use async_trait::async_trait;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::grading::rubrics;
use hearth_core::portfolio::pdf::strip_html;
use hearth_core::{CoreError, CoreResult, students, submissions};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};

use super::common::cut;
use super::materials;
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::{self, CriterionMeta, FeedbackIn, Proposal, at, required_text};
use crate::registry::parse;

pub struct WritingFeedback;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("writing_feedback").expect("writing_feedback is in FEATURES"));

/// The longest work the model reads, in characters (the input schema's `maxLength`).
pub const WORK_MAX: usize = 20_000;
/// The longest assignment title a prompt carries.
const TITLE_MAX: usize = 200;
/// The feature-local ref kind of a rubric line (FC16: two letters, never a record letter).
const LINE: &str = "rc";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    /// One of the household's turned-in submissions with typed work.
    submission_id: String,
    /// One of the household's rubrics; the one attached to the assignment when left out.
    rubric_id: Option<String>,
}

#[derive(Deserialize)]
struct LineOut {
    criterion: String,
    level: usize,
    comment: String,
    #[serde(default)]
    evidence: Vec<String>,
}

#[derive(Deserialize)]
struct Answer {
    summary: String,
    criteria: Vec<LineOut>,
}

/// Typed work as plain text. The student's editor saves each line as `<div>…</div>` (and the
/// first line may be bare text before the first `<div>`), which `strip_html` would run together,
/// so a `<div>` or `</div>` ends a line as `</p>` does (grading C3). Blank lines are dropped.
pub(crate) fn plain_work(html: &str) -> String {
    let text = strip_html(&html.replace("<div>", "</p>").replace("</div>", "</p>"));
    text.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join("\n")
}

/// Text compared for quotes: runs of whitespace as one space, and the apostrophes, quote marks
/// and dashes the pseudonymizer folds in what the model reads (`pseudo::normalize`) folded here
/// too, so a quote of "night—then" (sent as "night-then") still matches the work.
fn norm(s: &str) -> String {
    let folded: String = s
        .chars()
        .map(|c| match c {
            '\u{2018}' | '\u{2019}' | '\u{02BC}' | '\u{0060}' | '\u{00B4}' => '\'',
            '\u{201C}' | '\u{201D}' => '"',
            '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2212}' => '-',
            c => c,
        })
        .collect();
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A quote as the model wrote it, without the quote marks it may have wrapped it in.
fn unwrap_quote(q: &str) -> &str {
    q.trim().trim_matches(|c: char| matches!(c, '"' | '\u{201C}' | '\u{201D}' | '\u{2018}' | '\u{2019}')).trim()
}

/// Whether text written to the student seems to state a score ("4 out of 5", "3/4", "2 points").
fn states_a_score(s: &str) -> bool {
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\b\d+(\.\d+)?\s*(/|out of\b|points?\b|pts?\b)").expect("score regex"));
    RE.is_match(s)
}

/// A number of points as JSON shows it (`4`, not `4.0`).
fn points(n: i64) -> f64 {
    n as f64
}

#[async_trait]
impl AiFeature for WritingFeedback {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        let actor = ctx.actor()?;
        let pool = ctx.pool();
        // Household-scoped: another household's submission is NotFound before anything is read.
        let d = submissions::get(pool, actor, &req.submission_id).await?;
        if d.submission.status == "draft" {
            return Err(CoreError::invalid("submissionId", "This work hasn't been turned in yet"));
        }
        let rubric_id = req
            .rubric_id
            .or_else(|| d.assignment.row.rubric_id.clone())
            .ok_or_else(|| CoreError::invalid("rubricId", "Attach a rubric to this assignment first"))?;
        // Household-scoped too: another household's rubric is NotFound.
        let rubric = rubrics::get(pool, &actor.household_id, &rubric_id).await?;
        let work = plain_work(d.submission.text_body.as_deref().unwrap_or_default());
        if work.is_empty() {
            return Err(CoreError::invalid("submissionId", "There's no typed work to give feedback on"));
        }
        if work.chars().count() > WORK_MAX {
            return Err(CoreError::invalid(
                "submissionId",
                "This is too long for AI feedback (20,000 characters at most)",
            ));
        }
        let student = students::get_in(pool, actor, &d.submission.student_id).await?;

        let mut refs = Refs::default();
        let mut lines = Vec::with_capacity(rubric.criteria.len());
        let mut kept = Vec::with_capacity(rubric.criteria.len());
        for (i, c) in rubric.criteria.iter().enumerate() {
            let r = refs.add(LINE, &i.to_string());
            let levels: Vec<Value> = c
                .levels
                .iter()
                .enumerate()
                .map(|(j, l)| json!({ "n": j + 1, "label": l.label, "points": l.points, "descriptor": l.descriptor }))
                .collect();
            lines.push(json!({ "ref": r, "label": c.label, "levels": levels }));
            let kept_levels: Vec<Value> =
                c.levels.iter().map(|l| json!({ "label": l.label, "points": l.points })).collect();
            kept.push(json!({ "label": c.label, "levels": kept_levels }));
        }
        let title = cut(d.assignment.row.title.trim(), TITLE_MAX);
        let prompt = json!({
            "grade": materials::level(&student),
            "assignment": title,
            "rubric": lines,
            "work": work,
        });
        // `work` stays here for the quote check and is never sent again.
        let keep = json!({
            "submissionId": d.submission.id,
            "assignment": title,
            "rubricTitle": rubric.title,
            "criteria": kept,
            "work": work,
        });
        Ok(Context::new(prompt, DataClass::D2, vec![student.id.clone()], refs).with_keep(keep))
    }

    /// Every rubric line exactly once, at a level it has; scores from the rubric; quotes only from
    /// the work; the comment composed here, without scores.
    async fn drafts(&self, ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let k = &c.keep;
        let answer: Answer = serde_json::from_value(out.clone())
            .map_err(|_| CoreError::invalid("criteria", "The answer isn't rubric feedback"))?;
        let rubric = k["criteria"].as_array().cloned().unwrap_or_default();
        let work = norm(k["work"].as_str().unwrap_or_default());

        let mut found: Vec<Option<CriterionMeta>> = vec![None; rubric.len()];
        let mut warnings: Vec<&str> = vec![];
        for (i, line) in answer.criteria.iter().enumerate() {
            let field = format!("criteria[{i}]");
            let idx: usize = c
                .refs
                .id(LINE, &line.criterion, "criterion")
                .map_err(|e| at("criteria", i, e))?
                .parse()
                .map_err(|_| CoreError::Internal("rubric line ref".into()))?;
            let def = &rubric[idx];
            if found[idx].is_some() {
                return Err(CoreError::invalid(
                    format!("{field}.criterion"),
                    "That rubric line already has a suggestion",
                ));
            }
            let levels = def["levels"].as_array().cloned().unwrap_or_default();
            if line.level == 0 || line.level > levels.len() {
                return Err(CoreError::invalid(
                    format!("{field}.level"),
                    format!("That rubric line has {} levels", levels.len()),
                ));
            }
            let comment = required_text("comment", &line.comment).map_err(|e| at("criteria", i, e))?;
            if states_a_score(&comment) {
                warnings.push("score_in_comment");
            }
            let mut evidence: Vec<String> = vec![];
            for q in &line.evidence {
                let q = unwrap_quote(q);
                if q.is_empty() || !work.contains(&norm(q)) {
                    warnings.push("quote_not_in_work");
                } else if !evidence.iter().any(|e| norm(e) == norm(q)) {
                    evidence.push(q.to_string());
                }
            }
            let chosen = &levels[line.level - 1];
            found[idx] = Some(CriterionMeta {
                label: def["label"].as_str().unwrap_or_default().to_string(),
                level: Some(line.level),
                level_label: chosen["label"].as_str().map(String::from),
                score: Some(points(chosen["points"].as_i64().unwrap_or(0))),
                points: Some(points(levels[0]["points"].as_i64().unwrap_or(0))),
                comment: Some(comment),
                evidence,
            });
        }
        if found.iter().any(Option::is_none) {
            return Err(CoreError::invalid("criteria", "Every rubric line needs one suggestion"));
        }
        let criteria: Vec<CriterionMeta> = found.into_iter().flatten().collect();
        let summary = required_text("summary", &answer.summary)?;
        if states_a_score(&summary) {
            warnings.push("score_in_comment");
        }

        // The totals are sums of the rubric's own points (code, never the model).
        let total: f64 = criteria.iter().filter_map(|x| x.score).sum();
        let max: f64 = criteria.iter().filter_map(|x| x.points).sum();

        // The comment the student will read once accepted: no scores, levels or points.
        let mut body = summary;
        for x in &criteria {
            let mut line = format!("{}: {}", x.label, x.comment.as_deref().unwrap_or_default());
            for q in &x.evidence {
                line.push_str(&format!(" \u{201C}{q}\u{201D}"));
            }
            body.push_str("\n\n");
            body.push_str(&line);
        }

        let mut p = proposals::feedback(
            ctx,
            FeedbackIn {
                submission_id: k["submissionId"].as_str().unwrap_or_default().to_string(),
                body,
                suggested_score: Some(total),
                max_score: Some(max),
                criteria,
            },
        )
        .await?;
        p.meta["summary"] = json!(format!("Feedback on {}", k["assignment"].as_str().unwrap_or_default()));
        p.meta["rubricTitle"] = k["rubricTitle"].clone();
        let mut codes: Vec<&str> = vec![];
        for w in warnings {
            if !codes.contains(&w) {
                codes.push(w);
            }
        }
        if !codes.is_empty() {
            p.meta["warnings"] = json!(codes);
        }
        Ok(vec![p])
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;

    use super::*;
    use crate::ai_features::testing::AiKit;

    /// The typed work every test turns in (Eli's editor saves `<p>`s).
    const STORY: &str = "<p>The storm came at night. Then the boat rocked hard and we ran inside.</p>";

    /// A typed writing assignment of Eli's, graded by the parent, worth 20 points.
    async fn writing_assignment(a: &AiKit) -> String {
        let r =
            a.k.guardian(
                "assignment.create",
                json!({
                    "courseId": a.k.course,
                    "studentId": a.k.eli,
                    "title": "Storm story",
                    "answerMode": "typed",
                    "gradingMode": "parent",
                    "pointsPossible": 20.0,
                }),
            )
            .await
            .unwrap();
        r["id"].as_str().unwrap().to_string()
    }

    /// Ideas, Organization and Conventions, 4 levels each (4-3-2-1), attached to `assignment`
    /// when given. Returns the rubric id.
    async fn rubric(a: &AiKit, assignment: Option<&str>) -> String {
        let levels = json!([
            { "label": "Strong", "points": 4, "descriptor": "Clear throughout." },
            { "label": "Good", "points": 3, "descriptor": "Mostly clear." },
            { "label": "Developing", "points": 2, "descriptor": "Clear in places." },
            { "label": "Beginning", "points": 1, "descriptor": "Not yet clear." },
        ]);
        let mut req = json!({
            "title": "Story rubric",
            "criteria": [
                { "label": "Ideas", "levels": levels },
                { "label": "Organization", "levels": levels },
                { "label": "Conventions", "levels": levels },
            ],
        });
        if let Some(id) = assignment {
            req["assignmentId"] = json!(id);
        }
        let r = a.k.guardian("rubric.save", req).await.unwrap();
        r["id"].as_str().unwrap().to_string()
    }

    /// Eli writes `html` and, when `turn_in`, turns it in. Returns the submission id.
    async fn eli_writes(a: &AiKit, assignment: &str, html: &str, turn_in: bool) -> String {
        let d = a.k.as_student(&a.k.eli, "submission.getOrCreateDraft", json!({ "assignmentId": assignment })).await;
        let id = d.unwrap()["id"].as_str().unwrap().to_string();
        a.k.as_student(&a.k.eli, "submission.saveDraft", json!({ "id": id, "textBody": html })).await.unwrap();
        if turn_in {
            a.k.as_student(&a.k.eli, "submission.submit", json!({ "id": id })).await.unwrap();
        }
        id
    }

    /// The whole setup: the assignment, its rubric and Eli's turned-in story.
    async fn setup(a: &AiKit) -> (String, String, String) {
        let assignment = writing_assignment(a).await;
        let rubric_id = rubric(a, Some(&assignment)).await;
        let sub = eli_writes(a, &assignment, STORY, true).await;
        (assignment, rubric_id, sub)
    }

    fn line(r: &str, level: u64, comment: &str, evidence: &[&str]) -> Value {
        json!({ "criterion": r, "level": level, "comment": comment, "evidence": evidence })
    }

    fn reply(lines: Vec<Value>) -> MockReply {
        MockReply::Json(json!({ "summary": "Your story about a storm at sea is easy to follow.", "criteria": lines }))
    }

    /// The comments on the submission, through `comment.list` (no SQL on comment text).
    async fn comments(a: &AiKit, sub: &str) -> Vec<Value> {
        let r = a.k.guardian("comment.list", json!({ "targetType": "submission", "targetId": sub })).await.unwrap();
        r.as_array().unwrap().clone()
    }

    async fn status(a: &AiKit, command: &str, id: &str) -> Value {
        a.k.guardian(command, json!({ "id": id })).await.unwrap()["status"].clone()
    }

    async fn grade(a: &AiKit, assignment: &str) -> Option<hearth_core::grading::store::Grade> {
        hearth_core::grading::store::get(&a.k.app.pool, assignment).await.unwrap()
    }

    /// The template check: the feedback lands in the drafts inbox as one pending
    /// `feedback`/`create` draft on the submission; its data is exactly `comment.add`'s request
    /// and holds no score; the suggested score is computed from the rubric and kept in meta; a
    /// pending draft changes nothing; the model saw no name or id.
    #[tokio::test]
    async fn writing_feedback_lands_in_the_drafts_inbox() {
        let a = AiKit::new("writing_feedback").await;
        let (assignment, _, sub) = setup(&a).await;
        let before = a.live_counts().await;
        let out = a.run(&a.k.guardian, "writing_feedback", json!({ "submissionId": sub })).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"]);
        let drafts = a.pending("writing_feedback").await;
        assert_eq!(drafts.len(), 1, "{drafts:#?}");
        let d = &drafts[0];
        assert_eq!(out["draftIds"], json!([d["id"]]));
        assert_eq!(out["summary"], "Feedback on Storm story");
        assert!(d["source"] == "ai" && d["promptVersion"] == "writing_feedback@1");
        assert_eq!((d["targetType"].as_str(), d["payload"]["op"].as_str()), (Some("feedback"), Some("create")));
        assert_eq!(d["targetId"], json!(sub));

        let data = d["payload"]["data"].as_object().unwrap();
        let mut keys: Vec<&str> = data.keys().map(String::as_str).collect();
        keys.sort();
        assert_eq!(keys, ["body", "targetId", "targetType"], "exactly what comment.add takes");
        assert_eq!(data["targetType"], "submission");
        assert_eq!(data["targetId"], json!(sub));
        let body = data["body"].as_str().unwrap();
        for want in [
            "Your story about a storm at sea is easy to follow.",
            "Ideas: Your main idea is clear from the first line. \u{201C}The storm came at night\u{201D}",
            "Organization: Your events are in order; add a word like 'later' to link them.",
            "\u{201C}Then the boat rocked hard\u{201D}",
            "Conventions: Start each sentence with a capital letter. \u{201C}we ran inside\u{201D}",
        ] {
            assert!(body.contains(want), "{want} not in {body}");
        }
        for never in ["score", "Score", "9", "12", "Strong", "Good", "Developing", "point"] {
            assert!(!body.contains(never), "{never} is in the comment the student would read: {body}");
        }

        let meta = &d["payload"]["meta"];
        assert_eq!(meta["suggestedScore"], json!(9.0), "4 + 3 + 2, from the rubric");
        assert_eq!(meta["maxScore"], json!(12.0), "4 + 4 + 4, from the rubric");
        assert_eq!(meta["pointsPossible"], json!(20.0));
        assert_eq!(meta["assignmentId"], json!(assignment));
        assert_eq!(meta["assignmentTitle"], "Storm story");
        assert_eq!(meta["rubricTitle"], "Story rubric");
        assert_eq!(
            meta["criteria"][0],
            json!({
                "label": "Ideas",
                "level": 1,
                "levelLabel": "Strong",
                "score": 4.0,
                "points": 4.0,
                "comment": "Your main idea is clear from the first line.",
                "evidence": ["The storm came at night"],
            })
        );
        assert_eq!(meta["criteria"][1]["levelLabel"], "Good");
        assert_eq!(meta["criteria"][2]["score"], json!(2.0));
        assert!(meta["warnings"].is_null(), "{meta}");

        // A pending draft changes nothing: no comment, no grade.
        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");
        assert!(comments(&a, &sub).await.is_empty());
        assert!(grade(&a, &assignment).await.is_none());

        // The model saw the grade label, the title, the rubric by ref and the work in a data
        // fence; never a name or an id.
        let sent = a.sent();
        for never in ["Eli", a.k.eli.as_str(), sub.as_str(), assignment.as_str(), "Story rubric"] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        for want in ["a school-age student", "Storm story", "rc1", "rc3", "<data>", "Then the boat rocked hard"] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }
        let log: Vec<String> =
            sqlx::query_scalar("SELECT data_class FROM ai_call_log").fetch_all(&a.k.app.pool).await.unwrap();
        assert_eq!(log, ["D2"]);
    }

    /// The S334 Check: the grade is never filled. Not by the run, not by accepting the draft, not
    /// even by accepting it with a score typed into its data; the assignment and the submission
    /// stay waiting for the guardian's grade.
    #[tokio::test]
    async fn writing_feedback_never_fills_the_grade() {
        let a = AiKit::new("writing_feedback").await;
        let (assignment, _, sub) = setup(&a).await;
        assert!(grade(&a, &assignment).await.is_none());
        assert_eq!(status(&a, "submission.get", &sub).await, "submitted");

        let out = a.run(&a.k.guardian, "writing_feedback", json!({ "submissionId": sub })).await.unwrap();
        assert!(grade(&a, &assignment).await.is_none(), "the run sets no grade");
        let grades = a.count("grade").await;

        // Accepting adds the guardian's comment, nothing else.
        let r = a.k.guardian("draft.accept", json!({ "id": out["draftIds"][0] })).await.unwrap();
        assert!(r["result"]["id"].is_string(), "{r}");
        let list = comments(&a, &sub).await;
        assert_eq!(list.len(), 1);
        assert!(list[0]["body"].as_str().unwrap().starts_with("Your story about a storm at sea"));
        assert!(grade(&a, &assignment).await.is_none(), "accepting sets no grade");
        assert_eq!(a.count("grade").await, grades);
        assert_eq!(status(&a, "submission.get", &sub).await, "submitted");
        assert_eq!(status(&a, "assignment.get", &assignment).await, "submitted");
        let book =
            a.k.guardian("gradebook.course", json!({ "courseId": a.k.course, "studentId": a.k.eli })).await.unwrap();
        let row = book["rows"].as_array().unwrap().iter().find(|r| r["assignment"]["id"] == json!(assignment));
        assert!(row.unwrap()["grade"].is_null(), "the gradebook shows no score: {book}");

        // A score typed into the data when accepting an edited draft is ignored by comment.add.
        let b = AiKit::new("writing_feedback").await;
        let (assignment, _, sub) = setup(&b).await;
        let out = b.run(&b.k.guardian, "writing_feedback", json!({ "submissionId": sub })).await.unwrap();
        let d = &b.pending("writing_feedback").await[0];
        let mut data = d["payload"]["data"].clone();
        data["score"] = json!(9);
        data["suggestedScore"] = json!(9);
        b.k.guardian("draft.accept", json!({ "id": out["draftIds"][0], "data": data })).await.unwrap();
        assert_eq!(comments(&b, &sub).await.len(), 1);
        assert!(grade(&b, &assignment).await.is_none(), "an edited score is never a grade");
        assert_eq!(b.count("grade").await, 0);
    }

    /// Levels are checked against the rubric in code: a level the line doesn't have, a line left
    /// out, a line twice or a line Hearth never gave refuses the whole answer, and nothing is
    /// stored.
    #[tokio::test]
    async fn writing_feedback_scores_are_checked_in_code() {
        let mut a = AiKit::new("writing_feedback").await;
        let (_, _, sub) = setup(&a).await;
        let ok = |r: &str| line(r, 2, "Good work here.", &[]);
        let cases: Vec<(Vec<Value>, &str)> = vec![
            (vec![line("rc1", 5, "Good.", &[]), ok("rc2"), ok("rc3")], "output.criteria[0].level"),
            (vec![ok("rc1"), ok("rc2")], "output.criteria:"),
            (vec![ok("rc1"), ok("rc1"), ok("rc2"), ok("rc3")], "output.criteria[1].criterion"),
            (vec![ok("rc1"), ok("rc2"), ok("rc9")], "output.criteria[2].criterion"),
        ];
        let replies: Vec<MockReply> = cases.iter().map(|(l, _)| reply(l.clone())).collect();
        a.mock_with(|m| m.on("writing_feedback@1", replies));
        for (_, want) in &cases {
            let e = a.run(&a.k.guardian, "writing_feedback", json!({ "submissionId": sub })).await.unwrap_err();
            assert!(matches!(e, CoreError::Unavailable(_)), "{e:?}");
            assert!(e.to_string().contains(want), "{want} not in {e}");
            assert_eq!(a.count("ai_draft").await, 0, "nothing stored");
        }
        assert_eq!(a.requests().len(), cases.len());
    }

    /// A quote the student never wrote is dropped (warning "Check quotes"); a comment that states
    /// a score is flagged ("Check for scores"); a quote across the editor's lines still matches.
    #[tokio::test]
    async fn writing_feedback_drops_quotes_not_in_the_work() {
        let mut a = AiKit::new("writing_feedback").await;
        let assignment = writing_assignment(&a).await;
        rubric(&a, Some(&assignment)).await;
        // The editor saves each line as a <div>: "night." and "Then" must not run together.
        let sub =
            eli_writes(&a, &assignment, "<div>The storm came at night.</div><div>Then we ran inside.</div>", true)
                .await;
        a.mock_with(|m| {
            m.on(
                "writing_feedback@1",
                [reply(vec![
                    line("rc1", 1, "A strong opening.", &["words never written", "\u{201C}at night. Then we\u{201D}"]),
                    line("rc2", 2, "This is 3 out of 4 for order.", &["The storm   came"]),
                    line("rc3", 3, "Check your capitals.", &[]),
                ])],
            )
        });
        a.run(&a.k.guardian, "writing_feedback", json!({ "submissionId": sub })).await.unwrap();
        let d = &a.pending("writing_feedback").await[0];
        let body = d["payload"]["data"]["body"].as_str().unwrap();
        let meta = &d["payload"]["meta"];
        assert!(!body.contains("words never written") && !meta.to_string().contains("words never written"));
        assert!(body.contains("\u{201C}at night. Then we\u{201D}"), "{body}");
        assert_eq!(meta["criteria"][0]["evidence"], json!(["at night. Then we"]));
        assert_eq!(meta["criteria"][1]["evidence"], json!(["The storm   came"]));
        assert!(meta["criteria"][2].get("evidence").is_none());
        assert_eq!(meta["warnings"], json!(["quote_not_in_work", "score_in_comment"]));
        assert_eq!(meta["suggestedScore"], json!(9.0), "4 + 3 + 2");
    }

    /// Only turned-in typed work, within the size limit, is read; nothing is sent otherwise.
    #[tokio::test]
    async fn writing_feedback_needs_turned_in_typed_work() {
        let a = AiKit::new("writing_feedback").await;
        let assignment = writing_assignment(&a).await;
        rubric(&a, Some(&assignment)).await;
        let sub = eli_writes(&a, &assignment, STORY, false).await;
        let e = a.run(&a.k.guardian, "writing_feedback", json!({ "submissionId": sub })).await.unwrap_err();
        assert!(e.to_string().contains("hasn't been turned in"), "{e}");

        // Empty typed work (Eli's math assignment has none), then work that is too long.
        let a2 = AiKit::new("writing_feedback").await;
        rubric(&a2, Some(&a2.k.eli_assignment)).await;
        a2.k.as_student(&a2.k.eli, "submission.submit", json!({ "id": a2.k.eli_submission })).await.unwrap();
        let e = a2.run(&a2.k.guardian, "writing_feedback", json!({ "submissionId": a2.k.eli_submission })).await;
        assert!(e.unwrap_err().to_string().contains("no typed work"));
        let long = format!("<p>{}</p>", "word ".repeat(4_001));
        let assignment = writing_assignment(&a2).await;
        rubric(&a2, Some(&assignment)).await;
        let sub = eli_writes(&a2, &assignment, &long, true).await;
        let e = a2.run(&a2.k.guardian, "writing_feedback", json!({ "submissionId": sub })).await.unwrap_err();
        assert!(e.to_string().contains("20,000 characters"), "{e}");

        // Anything but the two ids is refused.
        let e =
            a2.run(&a2.k.guardian, "writing_feedback", json!({ "submissionId": sub, "score": 9 })).await.unwrap_err();
        assert!(matches!(e, CoreError::Invalid { .. }), "{e:?}");
        assert!(a.requests().is_empty() && a2.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await + a2.count("ai_draft").await, 0);
    }

    /// No rubric attached and none picked: refused before any call. A picked rubric is used in
    /// place of the attached one.
    #[tokio::test]
    async fn writing_feedback_needs_a_rubric() {
        let a = AiKit::new("writing_feedback").await;
        let assignment = writing_assignment(&a).await;
        let sub = eli_writes(&a, &assignment, STORY, true).await;
        let e = a.run(&a.k.guardian, "writing_feedback", json!({ "submissionId": sub })).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "rubricId"), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");

        let picked = rubric(&a, None).await;
        a.run(&a.k.guardian, "writing_feedback", json!({ "submissionId": sub, "rubricId": picked })).await.unwrap();
        assert_eq!(a.pending("writing_feedback").await.len(), 1);
    }

    /// Another household's submission or rubric is NotFound before anything is sent; a
    /// co-teacher (an adult feature) may ask and learns only that a draft waits; a student never
    /// reaches it.
    #[tokio::test]
    async fn writing_feedback_refuses_another_households_ids() {
        let mut a = AiKit::new("writing_feedback").await;
        let (_, _, sub) = setup(&a).await;
        let b = a.other_household("writing_feedback").await;
        let e = a.run(&b, "writing_feedback", json!({ "submissionId": sub })).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");

        // A's own work with B's rubric.
        let input = rubrics::RubricInput {
            title: "B rubric".into(),
            criteria: vec![rubrics::Criterion {
                label: "Ideas".into(),
                levels: vec![
                    rubrics::Level { label: "Strong".into(), points: 2, descriptor: String::new() },
                    rubrics::Level { label: "Beginning".into(), points: 1, descriptor: String::new() },
                ],
            }],
            ..Default::default()
        };
        let theirs = rubrics::save(&a.k.app.pool, &b, input).await.unwrap().id;
        let e = a
            .run(&a.k.guardian, "writing_feedback", json!({ "submissionId": sub, "rubricId": theirs }))
            .await
            .unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);

        let out = a.run(&a.k.coteacher, "writing_feedback", json!({ "submissionId": sub })).await.unwrap();
        assert_eq!(out, json!({ "status": "pending", "where": proposals::INBOX, "count": 1 }));
        let student = a.k.student_actor(&a.k.eli);
        let e = a.run(&student, "writing_feedback", json!({ "submissionId": sub })).await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    }

    #[test]
    fn scores_and_quotes_are_recognized() {
        for s in ["4 out of 5", "3/4", "2 points", "1 pt", "10 pts here", "Score: 7 / 10"] {
            assert!(states_a_score(s), "{s}");
        }
        for s in ["Start each sentence with a capital letter.", "Your 3 events are in order.", "in 2024 we"] {
            assert!(!states_a_score(s), "{s}");
        }
        assert_eq!(norm("a\u{2019}s  \u{201C}b\u{201D}\n c"), "a's \"b\" c");
        assert_eq!(unwrap_quote(" \u{201C}we ran\u{201D} "), "we ran");
        assert_eq!(plain_work("<div>a.</div><div>b</div>"), "a.\nb");
        // Chrome leaves the first line bare before the first <div>; empty lines are dropped.
        assert_eq!(plain_work("a.<div>b</div><div><br></div><div>c</div>"), "a.\nb\nc");
        assert_eq!(plain_work("<p>a.</p><p>b</p>"), "a.\nb");
        // The model reads dashes and apostrophes folded (pseudo::normalize).
        assert!(norm("night\u{2014}then it\u{02BC}s").contains(&norm("night-then it's")));
    }
}
