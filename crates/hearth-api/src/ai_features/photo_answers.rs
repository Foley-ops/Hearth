//! S335 · Photo answer reading (`photo_answers`, D2, vision tier, needs images, adult):
//! "Read answers from photos (AI)" on the answers card of the review page. When a student turned
//! in work done on paper, the model reads the final answer written for each problem that has no
//! typed answer, from the photos on the submission.
//!
//! The model sees the photos (JPEG, PNG or WebP, at most 6) and, for each problem to read, only a
//! ref (`pb1`…) and its number ("4.3.1", structure); for a photo the student labelled with one
//! problem ("4.3.5 · work.jpg"), which problem it shows, worked out here (the file name itself is
//! never sent: it may hold a name). Never the student's name, the assignment's text, the answer
//! key, grades, comments or notes. Photos are sent as they are: a name written on the page is not
//! hidden, so D2 photos stay local unless the guardian allows the cloud for this feature (V.4).
//!
//! **Low confidence goes to the guardian, decided in code.** An answer counts as read when it is
//! not blank, the model's confidence is at least [`CONFIDENT`] and the problem was answered once.
//! Everything else (unsure, unreadable, read twice, left out) is listed in the draft for the
//! guardian to check by hand and stays unchecked in the grading queue, with its photos on the
//! review page. With nothing read clearly, nothing is stored.
//!
//! The answer becomes one pending `answers`/`record` draft. Accepting it applies
//! `submission.recordAnswers` (guardian only): the read answers are stored on the turned-in work,
//! never over an answer already there, and code checks them against the key (auto-checked work).
//! It never sets a grade.

use std::sync::LazyLock;

use async_trait::async_trait;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::{CoreError, CoreResult, attachments, submissions};
use serde::Deserialize;
use serde_json::{Value, json};

use super::common::cut;
use super::images::{self, VISION_MIME};
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::{Proposal, at};
use crate::registry::parse;

pub struct PhotoAnswers;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("photo_answers").expect("photo_answers is in FEATURES"));

/// The least confidence at which a read answer is proposed; anything less is the guardian's to
/// read (the "low confidence → guardian" rule, ADR-134). The model's number only routes an answer;
/// it is never shown as a grade.
pub const CONFIDENT: f64 = 0.8;
/// The most photos one run reads.
pub const MAX_PHOTOS: usize = 6;
/// The most problems one run reads (the input schema's `maxItems`).
pub const MAX_PROBLEMS: usize = 60;
/// The longest problem number sent.
const LABEL_MAX: usize = 40;
/// The feature-local ref kind of a problem (FC16: two letters, never a record letter).
const PROBLEM: &str = "pb";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    /// One of the household's turned-in submissions.
    submission_id: String,
    /// Some of its photos; all of its readable photos when left out.
    attachment_ids: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct Read {
    problem: String,
    answer: Option<String>,
    confidence: f64,
    photo: Option<usize>,
}

#[derive(Deserialize)]
struct Answer {
    answers: Vec<Read>,
}

fn no_value(v: Option<&str>) -> bool {
    v.is_none_or(|v| v.trim().is_empty())
}

#[async_trait]
impl AiFeature for PhotoAnswers {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        let actor = ctx.actor()?;
        let pool = ctx.pool();
        // Household-scoped: another household's submission is NotFound before anything is read.
        let d = submissions::get(pool, actor, &req.submission_id).await?;
        if d.submission.status != "submitted" {
            return Err(CoreError::invalid(
                "submissionId",
                "Hearth reads answers from photos once the work is turned in and waiting for you",
            ));
        }

        // The problems without a typed answer, in the assignment's order.
        let mut refs = Refs::default();
        let mut problems = vec![];
        // (ref, label) in the assignment's order.
        let mut labels: Vec<(String, String)> = vec![];
        for item in &d.assignment.items {
            let typed = d.answers.iter().find(|a| a.assignment_item_id == item.id).and_then(|a| a.value.as_deref());
            if !no_value(typed) {
                continue;
            }
            let r = refs.add(PROBLEM, &item.id);
            let label = cut(item.label.trim(), LABEL_MAX);
            problems.push(json!({ "ref": r, "label": label }));
            labels.push((r, label));
        }
        if problems.is_empty() {
            return Err(CoreError::invalid("submissionId", "Every problem already has a typed answer"));
        }
        if problems.len() > MAX_PROBLEMS {
            return Err(CoreError::invalid("submissionId", "Hearth reads at most 60 problems from photos at a time"));
        }

        // The photos on the submission (never another owner's: a note's photo is never in this list).
        let all: Vec<attachments::Attachment> = attachments::list(pool, actor, "submission", &d.submission.id)
            .await?
            .into_iter()
            .filter(|a| a.mime.starts_with("image/"))
            .collect();
        let mut warnings: Vec<&str> = vec![];
        let chosen: Vec<&attachments::Attachment> = match &req.attachment_ids {
            Some(ids) => {
                let mut out: Vec<&attachments::Attachment> = vec![];
                for (i, id) in ids.iter().enumerate() {
                    let field = format!("attachmentIds[{i}]");
                    let a = all
                        .iter()
                        .find(|a| &a.id == id)
                        .ok_or_else(|| CoreError::invalid(&field, "That isn't a photo of this work"))?;
                    if out.iter().any(|x| x.id == a.id) {
                        return Err(CoreError::invalid(&field, "That photo is listed twice"));
                    }
                    out.push(a);
                }
                out
            }
            None => {
                let usable: Vec<&attachments::Attachment> =
                    all.iter().filter(|a| VISION_MIME.contains(&a.mime.as_str())).collect();
                if usable.len() < all.len() {
                    warnings.push("photo_skipped");
                }
                if usable.is_empty() && !all.is_empty() {
                    // Only photos no model reads (HEIC from an older phone).
                    return Err(CoreError::invalid(
                        "attachmentIds",
                        "Hearth can read JPEG, PNG or WebP photos with AI. Take the photo again in one of those.",
                    ));
                }
                usable
            }
        };
        if chosen.is_empty() {
            return Err(CoreError::invalid("attachmentIds", "There are no photos to read"));
        }
        if chosen.len() > MAX_PHOTOS {
            return Err(CoreError::invalid("attachmentIds", "Pick at most 6 photos"));
        }

        // Photo n (1-based, in the order sent), and the one unread problem it shows when the
        // student named it "<label> · <file>". The name itself stays here.
        let mut photos = vec![];
        let mut parts = vec![];
        for (n, a) in chosen.iter().enumerate() {
            let field = match &req.attachment_ids {
                Some(_) => format!("attachmentIds[{n}]"),
                None => "attachmentIds".to_string(),
            };
            parts.push(images::from_attachment(ctx, a, &field).await?);
            let shows = a
                .original_name
                .as_deref()
                .and_then(|name| labels.iter().find(|(_, l)| name.starts_with(&format!("{l} · "))));
            photos.push(match shows {
                Some((r, _)) => json!({ "n": n + 1, "problem": r }),
                None => json!({ "n": n + 1 }),
            });
        }

        let prompt = json!({ "problems": problems, "photos": photos });
        let keep = json!({
            "submissionId": d.submission.id,
            "assignmentTitle": d.assignment.row.title,
            "problems": labels.iter().map(|(r, l)| json!([r, l])).collect::<Vec<_>>(),
            "photos": parts.len(),
            "warnings": warnings,
        });
        Ok(Context::new(prompt, DataClass::D2, vec![d.submission.student_id.clone()], refs)
            .with_keep(keep)
            .with_images(parts))
    }

    /// The clearly read answers become the draft's data (ids from refs); everything else is listed
    /// for the guardian. Counts and the summary are code.
    async fn drafts(&self, _ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let k = &c.keep;
        let answer: Answer = serde_json::from_value(out.clone())
            .map_err(|_| CoreError::invalid("answers", "The answer isn't a list of answers read"))?;
        let photos = k["photos"].as_u64().unwrap_or(0) as usize;
        // Every read, by problem ref, in the model's order; refs resolved first so an unknown one
        // refuses the whole answer.
        let mut reads: Vec<(String, &Read)> = Vec::with_capacity(answer.answers.len());
        for (i, r) in answer.answers.iter().enumerate() {
            c.refs.id(PROBLEM, &r.problem, "problem").map_err(|e| at("answers", i, e))?;
            reads.push((r.problem.trim().to_string(), r));
        }

        let labels: Vec<(String, String)> = serde_json::from_value(k["problems"].clone()).unwrap_or_default();
        let mut data_answers = vec![];
        let mut read_meta = vec![];
        let mut unsure = vec![];
        // In the assignment's order (the refs were given in that order).
        for (r, label) in &labels {
            let item = c.refs.id(PROBLEM, r, "problem")?;
            let mine: Vec<&Read> = reads.iter().filter(|(x, _)| x == r).map(|(_, x)| *x).collect();
            let photo = |x: &Read| x.photo.filter(|p| (1..=photos).contains(p));
            match mine.as_slice() {
                [one] if !no_value(one.answer.as_deref()) && one.confidence >= CONFIDENT => {
                    let value = one.answer.as_deref().unwrap_or_default().trim().to_string();
                    data_answers.push(json!({ "itemId": item, "value": value }));
                    read_meta.push(
                        json!({ "label": label, "value": value, "confidence": one.confidence, "photo": photo(one) }),
                    );
                }
                [one] => {
                    let read_as = one.answer.as_deref().map(str::trim).filter(|v| !v.is_empty());
                    unsure.push(
                        json!({ "label": label, "readAs": read_as, "confidence": one.confidence, "photo": photo(one) }),
                    );
                }
                [] => unsure.push(json!({ "label": label, "readAs": null, "confidence": null, "photo": null })),
                many => {
                    // Read twice: the guardian sees both readings and decides.
                    let both: Vec<&str> = many
                        .iter()
                        .filter_map(|x| x.answer.as_deref().map(str::trim))
                        .filter(|v| !v.is_empty())
                        .collect();
                    let read_as = (!both.is_empty()).then(|| both.join(" or "));
                    unsure.push(json!({ "label": label, "readAs": read_as, "confidence": null, "photo": null }));
                }
            }
        }
        if data_answers.is_empty() {
            return Err(CoreError::Unavailable(
                "Hearth couldn't read any answer clearly from these photos. The work is waiting for you in grading as it is."
                    .into(),
            ));
        }

        let title = k["assignmentTitle"].as_str().unwrap_or_default();
        let total = labels.len();
        let summary = if unsure.is_empty() {
            format!("Read {} of {total} answers on {title}", data_answers.len())
        } else {
            format!("Read {} of {total} answers on {title}; check {} by hand", data_answers.len(), unsure.len())
        };
        let submission = k["submissionId"].as_str().unwrap_or_default().to_string();
        let mut meta = json!({ "summary": summary, "assignmentTitle": title, "read": read_meta, "unsure": unsure });
        if k["warnings"].as_array().is_some_and(|w| !w.is_empty()) {
            meta["warnings"] = k["warnings"].clone();
        }
        Ok(vec![Proposal {
            target_type: "answers",
            target_id: Some(submission.clone()),
            op: "record",
            data: json!({ "submissionId": submission, "answers": data_answers }),
            meta,
        }])
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;
    use hearth_core::ai::types::Part;
    use hearth_core::auth::Actor;

    use super::*;
    use crate::ai_features::testing::{AiKit, fixtures, seed_answer_key};
    use crate::commands::proposals::INBOX;

    const PAGE: &str = "page-4.3.png";
    const WORK: &str = "4.3.5-work.jpg";
    const LABELS: [&str; 6] = ["4.3.1", "4.3.2", "4.3.3", "4.3.4", "4.3.5", "4.3.6"];
    /// The answer key (never sent). 4.3.4 is 8/3, so the "2 1/3" read is wrong (grading C5).
    const KEY: [(&str, &str); 6] =
        [("4.3.1", "2/4"), ("4.3.2", "3/4"), ("4.3.3", "5"), ("4.3.4", "8/3"), ("4.3.5", "7/12"), ("4.3.6", "355/113")];

    fn sample(name: &str) -> Vec<u8> {
        std::fs::read(fixtures("photo_answers").join(name)).unwrap()
    }

    /// One of Eli's auto-checked assignments from his textbook's first section, six problems
    /// labelled 4.3.1 to 4.3.6. Returns (assignment id, item ids in order).
    async fn practice(a: &AiKit) -> (String, Vec<String>) {
        let r =
            a.k.guardian(
                "assignment.create",
                json!({
                    "courseId": a.k.course,
                    "studentId": a.k.eli,
                    "structureNodeId": a.k.eli_node,
                    "title": "Practice 4.3",
                    "answerMode": "answer_photo",
                    "gradingMode": "auto",
                    "pointsPossible": 6.0,
                    "items": LABELS.iter().map(|l| json!({ "label": l })).collect::<Vec<_>>(),
                }),
            )
            .await
            .unwrap();
        let items = r["items"].as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap().to_string()).collect();
        (r["id"].as_str().unwrap().to_string(), items)
    }

    /// A file Eli attaches to `owner` (a submission, or a note when testing it is never read).
    async fn attach(a: &AiKit, who: &Actor, owner_type: &str, owner: &str, bytes: &[u8], name: &str) -> String {
        let blobs = a.k.app.blobs_for(&a.k.guardian.household_id);
        attachments::create(&a.k.app.pool, &blobs, who, owner_type, owner, bytes, None, Some(name)).await.unwrap().id
    }

    /// Eli types `typed` (label, value) answers, attaches `photos` (bytes, file name) and, when
    /// `turn_in`, turns the work in. Returns the submission id.
    async fn eli_works(
        a: &AiKit,
        assignment: &str,
        typed: &[(usize, &str)],
        photos: &[(Vec<u8>, &str)],
        turn_in: bool,
    ) -> String {
        let d = a.k.as_student(&a.k.eli, "submission.getOrCreateDraft", json!({ "assignmentId": assignment })).await;
        let d = d.unwrap();
        let id = d["id"].as_str().unwrap().to_string();
        let items = d["assignment"]["items"].as_array().unwrap().clone();
        let answers: Vec<Value> = typed.iter().map(|(i, v)| json!({ "itemId": items[*i]["id"], "value": v })).collect();
        a.k.as_student(&a.k.eli, "submission.saveDraft", json!({ "id": id, "answers": answers })).await.unwrap();
        let eli = a.k.student_actor(&a.k.eli);
        for (bytes, name) in photos {
            attach(a, &eli, "submission", &id, bytes, name).await;
        }
        if turn_in {
            a.k.as_student(&a.k.eli, "submission.submit", json!({ "id": id })).await.unwrap();
        }
        id
    }

    /// The S335 household: the assignment, its key, and Eli's turned-in photos (the page, and the
    /// work for 4.3.5 named "4.3.5 · work.jpg"). Returns (assignment, items, submission).
    async fn setup(a: &AiKit) -> (String, Vec<String>, String) {
        let (assignment, items) = practice(a).await;
        seed_answer_key(&a.k, &a.k.eli_textbook, &KEY).await;
        let photos = [(sample(PAGE), "page.png"), (sample(WORK), "4.3.5 · work.jpg")];
        let sub = eli_works(a, &assignment, &[], &photos, true).await;
        (assignment, items, sub)
    }

    /// (label, value, auto result) per problem, as the review page shows them.
    async fn answers_of(a: &AiKit, sub: &str) -> Vec<(String, Option<String>, String)> {
        let d = a.k.guardian("submission.get", json!({ "id": sub })).await.unwrap();
        d["assignment"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|it| {
                let ans = d["answers"].as_array().unwrap().iter().find(|x| x["assignmentItemId"] == it["id"]);
                (
                    it["label"].as_str().unwrap().to_string(),
                    ans.and_then(|x| x["value"].as_str().map(String::from)),
                    ans.map(|x| x["autoResult"].as_str().unwrap().to_string()).unwrap_or_default(),
                )
            })
            .collect()
    }

    /// (label, attempt, result) for Eli's tries on `assignment`.
    async fn attempts(a: &AiKit, assignment: &str) -> Vec<(String, i64, String)> {
        let rows: Vec<(String, i64, String)> = sqlx::query_as(
            "SELECT i.label, t.attempt_no, t.result FROM item_attempt t JOIN assignment_item i ON i.id=t.assignment_item_id
             WHERE i.assignment_id=? ORDER BY i.label, t.attempt_no",
        )
        .bind(assignment)
        .fetch_all(&a.k.app.pool)
        .await
        .unwrap();
        rows
    }

    fn reply(answers: Vec<Value>) -> MockReply {
        MockReply::Json(json!({ "answers": answers }))
    }

    fn read(r: &str, answer: Option<&str>, confidence: f64, photo: Option<u64>) -> Value {
        let mut v = json!({ "problem": r, "answer": answer, "confidence": confidence });
        if let Some(p) = photo {
            v["photo"] = json!(p);
        }
        v
    }

    /// The template check and the S335 Check with the sample images: the answers read from the
    /// photos land in the drafts inbox as one pending `answers`/`record` draft; the clear ones
    /// carry the real item ids, the unsure ones are listed for the guardian; nothing changes until
    /// it is accepted; the model got the two photos (in order, before the text) and the problem
    /// numbers, never a name, a file name, an id or the key.
    #[tokio::test]
    async fn photo_answers_lands_in_the_drafts_inbox() {
        let a = AiKit::new("photo_answers").await;
        let (assignment, items, sub) = setup(&a).await;
        let before = (a.live_counts().await, answers_of(&a, &sub).await, attempts(&a, &assignment).await);
        assert_eq!(before.2.len(), 6, "turning in wrote attempt 1 for each problem");
        assert!(before.2.iter().all(|(_, n, r)| *n == 1 && r == "unchecked"));

        let out = a.run(&a.k.guardian, "photo_answers", json!({ "submissionId": sub })).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"]);
        let drafts = a.pending("photo_answers").await;
        assert_eq!(drafts.len(), 1, "{drafts:#?}");
        let d = &drafts[0];
        assert_eq!(out["draftIds"], json!([d["id"]]));
        assert_eq!(out["summary"], "Read 4 of 6 answers on Practice 4.3; check 2 by hand");
        assert!(d["source"] == "ai" && d["promptVersion"] == "photo_answers@1");
        assert_eq!((d["targetType"].as_str(), d["payload"]["op"].as_str()), (Some("answers"), Some("record")));
        assert_eq!(d["targetId"], json!(sub));
        assert_eq!(
            d["payload"]["data"],
            json!({
                "submissionId": sub,
                "answers": [
                    { "itemId": items[0], "value": "1/2" },
                    { "itemId": items[1], "value": "3/4" },
                    { "itemId": items[2], "value": "5" },
                    { "itemId": items[3], "value": "2 1/3" },
                ],
            })
        );
        let meta = &d["payload"]["meta"];
        assert_eq!(meta["summary"], "Read 4 of 6 answers on Practice 4.3; check 2 by hand");
        assert_eq!(meta["read"][0], json!({ "label": "4.3.1", "value": "1/2", "confidence": 0.95, "photo": 1 }));
        assert_eq!(meta["read"].as_array().unwrap().len(), 4);
        assert_eq!(
            meta["unsure"],
            json!([
                { "label": "4.3.5", "readAs": "7/12", "confidence": 0.55, "photo": 2 },
                { "label": "4.3.6", "readAs": null, "confidence": 0.1, "photo": null },
            ])
        );
        assert!(meta["warnings"].is_null(), "{meta}");

        // A pending draft changes nothing.
        let after = (a.live_counts().await, answers_of(&a, &sub).await, attempts(&a, &assignment).await);
        assert_eq!(after, before, "a pending draft changes nothing");
        assert!(after.1.iter().all(|(_, v, r)| v.is_none() && r == "unchecked"));

        // The sample images reached the model as they are, in order, before the text.
        let reqs = a.requests();
        assert_eq!(reqs.len(), 1);
        let parts = &reqs[0].messages[0].parts;
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0], Part::Image { media_type: "image/png".into(), data: sample(PAGE) });
        assert_eq!(parts[1], Part::Image { media_type: "image/jpeg".into(), data: sample(WORK) });
        let Part::Text(text) = &parts[2] else { panic!("the text comes last") };
        let photos = text.split("photos, in order").nth(1).unwrap();
        let compact: String = photos.chars().filter(|c| !c.is_whitespace()).collect();
        assert!(compact.contains(r#"{"n":1}"#) && compact.contains(r#"{"n":2,"problem":"pb5"}"#), "{text}");
        for want in ["pb1", "4.3.1", "pb6", "4.3.6"] {
            assert!(text.contains(want), "{want} not in {text}");
        }
        let sent = a.sent();
        for never in [
            "Eli",
            "work.jpg",
            "page.png",
            "Practice 4.3",
            a.k.eli.as_str(),
            sub.as_str(),
            assignment.as_str(),
            items[0].as_str(),
            "2/4",
            "8/3",
            "355/113",
        ] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        let log: Vec<String> =
            sqlx::query_scalar("SELECT data_class FROM ai_call_log").fetch_all(&a.k.app.pool).await.unwrap();
        assert_eq!(log, ["D2"]);
    }

    /// Accepting applies `submission.recordAnswers`: the four read answers are stored and checked
    /// against the key in code (2/4 equals 1/2; 2 1/3 isn't 8/3); the unsure two stay unchecked for
    /// the guardian; attempt 1 is updated (the answer on paper was the first try); no grade is set.
    #[tokio::test]
    async fn accepting_records_answers_and_checks_them() {
        let a = AiKit::new("photo_answers").await;
        let (assignment, _, sub) = setup(&a).await;
        let out = a.run(&a.k.guardian, "photo_answers", json!({ "submissionId": sub })).await.unwrap();
        let grades = a.count("grade").await;
        let r = a.k.guardian("draft.accept", json!({ "id": out["draftIds"][0] })).await.unwrap();
        assert_eq!(r["draft"]["status"], "accepted");
        let got: Vec<(String, Option<String>, String)> = answers_of(&a, &sub).await;
        let want = [
            ("4.3.1", Some("1/2"), "correct"),
            ("4.3.2", Some("3/4"), "correct"),
            ("4.3.3", Some("5"), "correct"),
            ("4.3.4", Some("2 1/3"), "incorrect"),
            ("4.3.5", None, "unchecked"),
            ("4.3.6", None, "unchecked"),
        ];
        let want: Vec<(String, Option<String>, String)> =
            want.iter().map(|(l, v, r)| (l.to_string(), v.map(String::from), r.to_string())).collect();
        assert_eq!(got, want);
        let tries = attempts(&a, &assignment).await;
        assert!(tries.iter().all(|(_, n, _)| *n == 1), "no second attempt: {tries:?}");
        assert_eq!(tries[0], ("4.3.1".into(), 1, "correct".into()));
        assert_eq!(tries[3], ("4.3.4".into(), 1, "incorrect".into()));
        assert_eq!(tries[4], ("4.3.5".into(), 1, "unchecked".into()));
        // No grade: the guardian grades in the grade form.
        assert_eq!(a.count("grade").await, grades);
        assert!(hearth_core::grading::store::get(&a.k.app.pool, &assignment).await.unwrap().is_none());
        let queue = a.k.guardian("submission.list", json!({ "status": "submitted" })).await.unwrap();
        let row = queue.as_array().unwrap().iter().find(|s| s["id"] == json!(sub)).unwrap();
        assert_eq!(row["needsReview"], 3, "4.3.4 is wrong; 4.3.5 and 4.3.6 wait for the guardian");
        // Applied once only.
        assert!(matches!(
            a.k.guardian("draft.accept", json!({ "id": out["draftIds"][0] })).await,
            Err(CoreError::Conflict(_))
        ));
    }

    /// Low confidence goes to the guardian: with nothing read clearly, nothing is stored and the
    /// work waits in grading as it is.
    #[tokio::test]
    async fn low_confidence_goes_to_the_guardian() {
        let mut a = AiKit::new("photo_answers").await;
        let (assignment, _, sub) = setup(&a).await;
        let before = (answers_of(&a, &sub).await, attempts(&a, &assignment).await);
        let all_unsure = (1..=6).map(|n| read(&format!("pb{n}"), Some("1/2"), 0.3, Some(1))).collect();
        a.mock_with(|m| m.on("photo_answers@1", [reply(all_unsure)]));
        let e = a.run(&a.k.guardian, "photo_answers", json!({ "submissionId": sub })).await.unwrap_err();
        assert!(matches!(&e, CoreError::Unavailable(m) if m.contains("couldn't read any answer clearly")), "{e:?}");
        assert_eq!(a.count("ai_draft").await, 0);
        assert_eq!((answers_of(&a, &sub).await, attempts(&a, &assignment).await), before);
    }

    /// Unsure is decided in code: a problem read twice, a blank answer, one left out and an answer
    /// below the threshold all go to the guardian; a photo number beyond the photos sent is
    /// dropped; a problem Hearth never gave refuses the whole answer.
    #[tokio::test]
    async fn unsure_reads_are_listed_not_recorded() {
        let mut a = AiKit::new("photo_answers").await;
        let (_, items, sub) = setup(&a).await;
        let mixed = vec![
            read("pb1", Some("1/2"), 0.9, Some(1)),
            read("pb1", Some("1/3"), 0.9, Some(1)),
            read("pb2", Some(" 3/4 "), 0.8, Some(5)),
            read("pb4", Some("  "), 0.95, Some(1)),
            read("pb5", Some("7/12"), 0.79, Some(2)),
            read("pb6", Some("6"), 1.0, None),
        ];
        let unknown = vec![read("pb1", Some("1/2"), 0.9, Some(1)), read("pb9", Some("4"), 0.9, Some(1))];
        a.mock_with(|m| m.on("photo_answers@1", [reply(unknown), reply(mixed)]));
        let e = a.run(&a.k.guardian, "photo_answers", json!({ "submissionId": sub })).await.unwrap_err();
        assert!(e.to_string().contains("output.answers[1].problem"), "{e}");
        assert_eq!(a.count("ai_draft").await, 0, "nothing stored");

        a.run(&a.k.guardian, "photo_answers", json!({ "submissionId": sub })).await.unwrap();
        let d = &a.pending("photo_answers").await[0];
        assert_eq!(
            d["payload"]["data"]["answers"],
            json!([{ "itemId": items[1], "value": "3/4" }, { "itemId": items[5], "value": "6" }])
        );
        let meta = &d["payload"]["meta"];
        assert_eq!(meta["read"][0]["photo"], Value::Null, "photo 5 was never sent");
        assert_eq!(
            meta["unsure"],
            json!([
                { "label": "4.3.1", "readAs": "1/2 or 1/3", "confidence": null, "photo": null },
                { "label": "4.3.3", "readAs": null, "confidence": null, "photo": null },
                { "label": "4.3.4", "readAs": null, "confidence": 0.95, "photo": 1 },
                { "label": "4.3.5", "readAs": "7/12", "confidence": 0.79, "photo": 2 },
            ])
        );
        assert_eq!(meta["summary"], "Read 2 of 6 answers on Practice 4.3; check 4 by hand");
    }

    /// With only a text model the feature is hidden; if it runs anyway (a model changed in
    /// between), the gateway refuses it before sending anything.
    #[tokio::test]
    async fn photo_answers_needs_a_vision_model() {
        let a = AiKit::new("photo_answers").await;
        let (_, _, sub) = setup(&a).await;
        let listed = |v: Value| v["features"].as_array().unwrap().iter().any(|f| f["key"] == "photo_answers");
        assert!(listed(a.k.guardian("ai.features", json!({})).await.unwrap()));
        a.caps(r#"{"probeVersion":1}"#).await;
        assert!(!listed(a.k.guardian("ai.features", json!({})).await.unwrap()), "hidden without an images model");
        let e = a.run(&a.k.guardian, "photo_answers", json!({ "submissionId": sub })).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(_)), "{e:?}");
        assert_eq!(a.outcomes().await, ["denied_missing_caps"]);
        assert!(a.requests().is_empty());
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// Photos no model reads, photos that are too large, no photos, nothing left to read, work not
    /// turned in, and photos that aren't this work's (another submission's, a note's) are refused
    /// before anything is sent. A mix of HEIC and readable photos uses the readable ones and says so.
    #[tokio::test]
    async fn photo_answers_refuses_unusable_photos() {
        let a = AiKit::new("photo_answers").await;
        let heic = b"\0\0\0\x18ftypheic\0\0\0\0mif1heic\0\0\0\0".to_vec();
        let mut huge = sample(PAGE);
        huge.resize(images::MAX_IMAGE_BYTES + 1, 0);
        let run = |sub: String, ids: Option<Vec<String>>| {
            let mut input = json!({ "submissionId": sub });
            if let Some(ids) = ids {
                input["attachmentIds"] = json!(ids);
            }
            input
        };
        let expect = async |input: Value, field: &str, words: &str| {
            let e = a.run(&a.k.guardian, "photo_answers", input).await.unwrap_err();
            assert!(
                matches!(&e, CoreError::Invalid { field: f, message } if f == field && message.contains(words)),
                "{field}/{words}: {e:?}"
            );
        };

        let (assignment, _) = practice(&a).await;
        let sub = eli_works(&a, &assignment, &[], &[(heic.clone(), "page.heic")], true).await;
        expect(run(sub, None), "attachmentIds", "JPEG, PNG or WebP").await;
        let (assignment, _) = practice(&a).await;
        let sub = eli_works(&a, &assignment, &[], &[(huge, "page.png")], true).await;
        expect(run(sub, None), "attachmentIds", "too large").await;
        let (assignment, _) = practice(&a).await;
        let sub = eli_works(&a, &assignment, &[], &[], true).await;
        expect(run(sub, None), "attachmentIds", "no photos").await;
        let (assignment, _) = practice(&a).await;
        let typed: Vec<(usize, &str)> = (0..6).map(|i| (i, "1")).collect();
        let sub = eli_works(&a, &assignment, &typed, &[(sample(PAGE), "page.png")], true).await;
        expect(run(sub, None), "submissionId", "already has a typed answer").await;
        let (assignment, _) = practice(&a).await;
        let draft = eli_works(&a, &assignment, &[], &[(sample(PAGE), "page.png")], false).await;
        expect(run(draft, None), "submissionId", "turned in").await;
        let seven: Vec<(Vec<u8>, &str)> = (0..7).map(|_| (sample(PAGE), "page.png")).collect();
        let (assignment, _) = practice(&a).await;
        let sub = eli_works(&a, &assignment, &[], &seven, true).await;
        expect(run(sub, None), "attachmentIds", "at most 6").await;

        // Photos that aren't this work's: another submission's, and a quick note's (sensitive).
        let (assignment, _) = practice(&a).await;
        let sub =
            eli_works(&a, &assignment, &[(0, "1")], &[(sample(PAGE), "page.png"), (heic, "4.3.5.heic")], true).await;
        let note = a.k.guardian("note.create", json!({ "studentId": a.k.eli, "body": "private" })).await.unwrap();
        let note_photo = attach(&a, &a.k.guardian, "note", note["id"].as_str().unwrap(), &sample(PAGE), "n.png").await;
        expect(run(sub.clone(), Some(vec![a.k.eli_attachment.clone()])), "attachmentIds[0]", "isn't a photo").await;
        expect(run(sub.clone(), Some(vec![note_photo])), "attachmentIds[0]", "isn't a photo").await;
        let mine = a.k.guardian("attachment.list", json!({ "ownerType": "submission", "ownerId": sub })).await.unwrap();
        let heic_id = mine.as_array().unwrap().iter().find(|x| x["mime"] == "image/heic").unwrap()["id"].clone();
        let png_id = mine.as_array().unwrap().iter().find(|x| x["mime"] == "image/png").unwrap()["id"].clone();
        let e = a.run(&a.k.guardian, "photo_answers", json!({ "submissionId": sub, "attachmentIds": [heic_id] })).await;
        assert!(e.unwrap_err().to_string().contains("JPEG, PNG or WebP"));
        let e =
            a.run(&a.k.guardian, "photo_answers", json!({ "submissionId": sub, "attachmentIds": [png_id, png_id] }));
        assert!(e.await.unwrap_err().to_string().contains("twice"));
        let e = a.run(&a.k.guardian, "photo_answers", json!({ "submissionId": sub, "extra": 1 })).await.unwrap_err();
        assert!(matches!(e, CoreError::Invalid { .. }), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);

        // The mix: the HEIC is skipped, the PNG read, and the draft says a photo was skipped. Only
        // 4.3.2 to 4.3.6 are asked for (4.3.1 is typed).
        let mut a = a;
        a.mock_with(|m| m.on("photo_answers@1", [reply(vec![read("pb1", Some("3/4"), 0.9, Some(1))])]));
        a.run(&a.k.guardian, "photo_answers", json!({ "submissionId": sub })).await.unwrap();
        let reqs = a.requests();
        assert_eq!(reqs[0].messages[0].parts.len(), 2, "one photo and the text");
        let d = &a.pending("photo_answers").await[0];
        assert_eq!(d["payload"]["meta"]["warnings"], json!(["photo_skipped"]));
        assert_eq!(d["payload"]["meta"]["read"][0]["label"], "4.3.2");
        assert_eq!(d["payload"]["meta"]["unsure"].as_array().unwrap().len(), 4);
    }

    /// Answers are never written over: if the problem got an answer after the draft was made,
    /// accepting is a Conflict and the draft goes back to the inbox.
    #[tokio::test]
    async fn recorded_answers_never_overwrite() {
        let a = AiKit::new("photo_answers").await;
        let (_, items, sub) = setup(&a).await;
        let out = a.run(&a.k.guardian, "photo_answers", json!({ "submissionId": sub })).await.unwrap();
        sqlx::query("UPDATE submission_answer SET value='3/4' WHERE submission_id=? AND assignment_item_id=?")
            .bind(&sub)
            .bind(&items[1])
            .execute(&a.k.app.pool)
            .await
            .unwrap();
        let e = a.k.guardian("draft.accept", json!({ "id": out["draftIds"][0] })).await.unwrap_err();
        assert!(matches!(&e, CoreError::Conflict(m) if m.contains("4.3.2")), "{e:?}");
        assert_eq!(a.pending("photo_answers").await.len(), 1, "back in the inbox");
        let got = answers_of(&a, &sub).await;
        assert_eq!(got[0].1, None, "nothing was recorded");
    }

    /// Another household's submission is NotFound before anything is read or sent; a co-teacher
    /// may ask (an adult feature) and learns only that a draft waits, but can't apply it; a student
    /// never reaches it.
    #[tokio::test]
    async fn photo_answers_refuses_another_households_ids() {
        let mut a = AiKit::new("photo_answers").await;
        let (_, _, sub) = setup(&a).await;
        let b = a.other_household("photo_answers").await;
        let e = a.run(&b, "photo_answers", json!({ "submissionId": sub })).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);

        let out = a.run(&a.k.coteacher, "photo_answers", json!({ "submissionId": sub })).await.unwrap();
        assert_eq!(out, json!({ "status": "pending", "where": INBOX, "count": 1 }));
        let d = &a.pending("photo_answers").await[0];
        let e = a.k.as_actor(&a.k.coteacher, "submission.recordAnswers", d["payload"]["data"].clone()).await;
        assert!(matches!(e, Err(CoreError::Forbidden(_))), "{e:?}");
        let student = a.k.student_actor(&a.k.eli);
        let e = a.run(&student, "photo_answers", json!({ "submissionId": sub })).await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    }
}
