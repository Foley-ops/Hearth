//! S336 · Handwriting transcription (`handwriting`, D2, vision tier, needs images, adult):
//! "Transcribe (AI)" under each photo on the review page. The model turns one photographed page of
//! a student's turned-in handwritten work into text, as written, for the guardian to read.
//!
//! The model sees the photo (JPEG, PNG or WebP, one attachment of a turned-in submission) and the
//! course title (D1: it tells the model whether to expect prose or math). Never the student's name,
//! the file name, the assignment's text, grades, comments, notes or any other attachment: a photo
//! on a quick note (D3) or a textbook is refused before anything is read. Photos are sent as they
//! are, so a name written on the page is not hidden: D2 photos stay local unless the guardian allows
//! the cloud for this feature (ADR-133).
//!
//! The answer becomes one pending `documents` draft of kind `transcription`, linked to the
//! submission, the photo, the student and the course. Accepting it writes nothing: the kept text
//! stays with the household's drafts (and its export). It never edits the child's work, adds a
//! comment or sets a grade. The count of unreadable words (`[?]`) is code.

use std::sync::LazyLock;

use async_trait::async_trait;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::{CoreError, CoreResult, attachments, submissions};
use serde::Deserialize;
use serde_json::{Value, json};

use super::common::cut;
use super::images;
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::Proposal;
use crate::registry::parse;

pub struct Handwriting;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("handwriting").expect("handwriting is in FEATURES"));

/// The document kind a transcription is kept as.
pub const KIND: &str = "transcription";
/// What the model writes for a word it cannot read (the template says so); counted in code.
pub const UNCLEAR: &str = "[?]";
/// The longest course title sent (the input schema's `maxLength`).
const COURSE_MAX: usize = 120;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    /// One photo of one of the household's turned-in submissions.
    attachment_id: String,
}

#[async_trait]
impl AiFeature for Handwriting {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        let actor = ctx.actor()?;
        let pool = ctx.pool();
        // Household-scoped: another household's photo is NotFound before anything is read.
        let a = attachments::get(pool, actor, &req.attachment_id).await?;
        if a.owner_type != "submission" {
            // A note's photo (sensitive), a textbook's or any other owner's is never sent.
            return Err(CoreError::invalid("attachmentId", "Hearth transcribes photos of turned-in work"));
        }
        let d = submissions::get(pool, actor, &a.owner_id).await?;
        if d.submission.status == "draft" {
            return Err(CoreError::invalid("attachmentId", "This work hasn't been turned in yet"));
        }
        let photo = images::from_attachment(ctx, &a, "attachmentId").await?;

        // Photo n of the work, counted as the review page shows its photos.
        let photo_no = attachments::list(pool, actor, "submission", &d.submission.id)
            .await?
            .iter()
            .filter(|x| x.mime.starts_with("image/"))
            .position(|x| x.id == a.id)
            .map_or(1, |i| i + 1);
        let assignment_title = d.assignment.row.title.trim().to_string();
        let title = format!("Transcription: {assignment_title} (photo {photo_no})");

        let prompt = json!({ "course": cut(d.assignment.course_title.trim(), COURSE_MAX) });
        let link = json!({
            "kind": KIND,
            "title": title,
            "studentIds": [d.submission.student_id],
            "courseId": d.assignment.row.course_id,
            "submissionId": d.submission.id,
            "attachmentId": a.id,
        });
        let keep = json!({
            "submissionId": d.submission.id,
            "attachmentId": a.id,
            "studentId": d.submission.student_id,
            "courseId": d.assignment.row.course_id,
            "assignmentTitle": assignment_title,
            "photoNo": photo_no,
            // A plain-text answer is still this photo's transcription (grading C14).
            "documentExtra": link,
        });
        Ok(Context::new(prompt, DataClass::D2, vec![d.submission.student_id.clone()], Refs::default())
            .with_keep(keep)
            .with_images(vec![photo]))
    }

    /// The text as the model read it becomes one document; its title, links and the count of
    /// unclear words are code.
    async fn drafts(&self, _ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let text = out["text"]
            .as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .ok_or_else(|| CoreError::invalid("text", "The answer has no text"))?;
        let link = &c.keep["documentExtra"];
        let title = link["title"].as_str().unwrap_or("Transcription");
        let mut p = Proposal::document(KIND, title, text, link.clone());
        p.meta = json!({ "unclear": text.matches(UNCLEAR).count() });
        Ok(vec![p])
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;
    use hearth_core::ai::types::Part;
    use hearth_core::auth::Actor;

    use super::*;
    use crate::ai_features::testing::{AiKit, fixtures};
    use crate::commands::proposals::INBOX;

    const PAGE: &str = "narration-page.png";
    /// The fixture's text: two lines, one word unclear.
    const TEXT: &str = "The river was fast after the rain.\nWe saw a [?] heron on the bank.";
    /// The file name the photo is uploaded under (never sent: it may hold a name).
    const FILE: &str = "Eli river page.png";
    const TINY_PNG: &[u8] = include_bytes!("../../../../fixtures/uploads/tiny.png");
    const PDF: &[u8] = include_bytes!("../../../../fixtures/uploads/tiny.pdf");

    fn page() -> Vec<u8> {
        std::fs::read(fixtures("handwriting").join(PAGE)).unwrap()
    }

    /// A file attached to `owner` by `who`. Returns its id.
    async fn attach(a: &AiKit, who: &Actor, owner_type: &str, owner: &str, bytes: &[u8], name: &str) -> String {
        let blobs = a.k.app.blobs_for(&a.k.guardian.household_id);
        attachments::create(&a.k.app.pool, &blobs, who, owner_type, owner, bytes, None, Some(name)).await.unwrap().id
    }

    /// Eli's typed narration "The river" in the kit's course, with `photos` attached and, when
    /// `turn_in`, turned in. Returns (submission, the photos' ids in order).
    async fn narration(a: &AiKit, photos: &[(&[u8], &str)], turn_in: bool) -> (String, Vec<String>) {
        let r = a.k.guardian(
            "assignment.create",
            json!({
                "courseId": a.k.course,
                "studentId": a.k.eli,
                "title": "Narration: The river",
                "answerMode": "typed",
                "gradingMode": "parent",
                "pointsPossible": 10.0,
            }),
        );
        let assignment = r.await.unwrap()["id"].as_str().unwrap().to_string();
        let d = a.k.as_student(&a.k.eli, "submission.getOrCreateDraft", json!({ "assignmentId": assignment }));
        let sub = d.await.unwrap()["id"].as_str().unwrap().to_string();
        let eli = a.k.student_actor(&a.k.eli);
        let mut ids = vec![];
        for (bytes, name) in photos {
            ids.push(attach(a, &eli, "submission", &sub, bytes, name).await);
        }
        if turn_in {
            a.k.as_student(&a.k.eli, "submission.submit", json!({ "id": sub })).await.unwrap();
        }
        (sub, ids)
    }

    /// What a transcription must never change: the work's text and status, its comments and
    /// files, and every live table accepting a draft could touch.
    async fn work_state(a: &AiKit, sub: &str) -> (Vec<(&'static str, String)>, Value, Value, Value, Value) {
        let d = a.k.guardian("submission.get", json!({ "id": sub })).await.unwrap();
        let comments = a.k.guardian("comment.list", json!({ "targetType": "submission", "targetId": sub }));
        let files = a.k.guardian("attachment.list", json!({ "ownerType": "submission", "ownerId": sub }));
        (
            a.live_counts().await,
            d["textBody"].clone(),
            d["status"].clone(),
            comments.await.unwrap(),
            files.await.unwrap(),
        )
    }

    /// The template check and the S336 Check with the fixture page: the transcription lands in the
    /// drafts inbox as one pending `transcription` document linked to the work and the photo, with
    /// the unclear words counted in code; nothing changes before or after accept (accepting
    /// writes nothing); the model got the photo (bytes as stored, before the text) and the course
    /// title, never a name, a file name or an id.
    #[tokio::test]
    async fn handwriting_lands_in_the_drafts_inbox() {
        let a = AiKit::new("handwriting").await;
        let (sub, photos) = narration(&a, &[(TINY_PNG, "first.png"), (&page(), FILE)], true).await;
        let before = work_state(&a, &sub).await;

        let out = a.run(&a.k.guardian, "handwriting", json!({ "attachmentId": photos[1] })).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"]);
        let drafts = a.pending("handwriting").await;
        assert_eq!(drafts.len(), 1, "{drafts:#?}");
        let d = &drafts[0];
        assert_eq!(out["draftIds"], json!([d["id"]]));
        assert_eq!(out["summary"], "Transcription: Narration: The river (photo 2)");
        assert!(d["source"] == "ai" && d["promptVersion"] == "handwriting@1");
        assert_eq!((d["targetType"].as_str(), d["payload"]["op"].as_str()), (Some("documents"), Some("create")));
        assert_eq!(d["targetId"], Value::Null);
        assert_eq!(
            d["payload"]["data"],
            json!({
                "kind": "transcription",
                "title": "Transcription: Narration: The river (photo 2)",
                "body": TEXT,
                "studentIds": [a.k.eli],
                "courseId": a.k.course,
                "submissionId": sub,
                "attachmentId": photos[1],
            })
        );
        assert_eq!(d["payload"]["meta"], json!({ "unclear": 1 }));

        // A pending draft changes nothing.
        assert_eq!(work_state(&a, &sub).await, before, "a pending draft changes nothing");

        // The page reached the model as stored, before the text; only the course title went with it.
        let reqs = a.requests();
        assert_eq!(reqs.len(), 1);
        let parts = &reqs[0].messages[0].parts;
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0], Part::Image { media_type: "image/png".into(), data: page() });
        let Part::Text(text) = &parts[1] else { panic!("the text comes last") };
        // The course title is the family's own text: fenced as data (FC14).
        assert!(text.contains("<data>\nMath 5\n</data>") && text.contains("[?]"), "{text}");
        let sent = a.sent();
        for never in [
            "Eli",
            "river page",
            "first.png",
            "Narration",
            a.k.eli.as_str(),
            sub.as_str(),
            photos[1].as_str(),
            a.k.course.as_str(),
        ] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        let log: Vec<String> =
            sqlx::query_scalar("SELECT data_class FROM ai_call_log").fetch_all(&a.k.app.pool).await.unwrap();
        assert_eq!(log, ["D2"]);

        // Accepting keeps the text and writes nothing else: the child's work is untouched.
        let r = a.k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap();
        assert_eq!(r["draft"]["status"], "accepted");
        assert_eq!(r["result"], Value::Null);
        assert_eq!(work_state(&a, &sub).await, before, "accepting writes nothing");
    }

    /// Only photos of turned-in work are read: a textbook's or a quick note's photo (sensitive), a
    /// PDF or HEIC on the work, a photo on work not yet turned in and an unknown field are refused
    /// before anything is sent.
    #[tokio::test]
    async fn handwriting_only_reads_turned_in_work_photos() {
        let a = AiKit::new("handwriting").await;
        let heic = b"\0\0\0\x18ftypheic\0\0\0\0mif1heic\0\0\0\0".to_vec();
        let (_, files) = narration(&a, &[(PDF, "page.pdf"), (&heic, "page.heic"), (&page(), FILE)], true).await;
        let book = attach(&a, &a.k.guardian, "textbook", &a.k.eli_textbook, &page(), "contents.png").await;
        let note = a.k.guardian("note.create", json!({ "studentId": a.k.eli, "body": "private" })).await.unwrap();
        let note_photo = attach(&a, &a.k.guardian, "note", note["id"].as_str().unwrap(), &page(), "n.png").await;
        let (_, draft) = narration(&a, &[(&page(), FILE)], false).await;

        let cases = [
            (json!({ "attachmentId": book }), "attachmentId", "turned-in work"),
            (json!({ "attachmentId": note_photo }), "attachmentId", "turned-in work"),
            (json!({ "attachmentId": files[0] }), "attachmentId", "JPEG, PNG or WebP"),
            (json!({ "attachmentId": files[1] }), "attachmentId", "JPEG, PNG or WebP"),
            (json!({ "attachmentId": draft[0] }), "attachmentId", "hasn't been turned in"),
            // The kit's own photo is on Eli's draft submission.
            (json!({ "attachmentId": a.k.eli_attachment }), "attachmentId", "hasn't been turned in"),
        ];
        for (input, field, words) in cases {
            let e = a.run(&a.k.guardian, "handwriting", input.clone()).await.unwrap_err();
            assert!(
                matches!(&e, CoreError::Invalid { field: f, message } if f == field && message.contains(words)),
                "{input}: {e:?}"
            );
        }
        let e = a.run(&a.k.guardian, "handwriting", json!({ "attachmentId": files[2], "name": FILE })).await;
        assert!(matches!(e, Err(CoreError::Invalid { .. })), "{e:?}");
        let e = a.run(&a.k.guardian, "handwriting", json!({ "attachmentId": "nope" })).await;
        assert!(matches!(e, Err(CoreError::NotFound(_))), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// A plain-text answer (no JSON twice) is still this photo's transcription, linked to the work.
    #[tokio::test]
    async fn handwriting_unstructured_answer_is_still_a_document() {
        let mut a = AiKit::new("handwriting").await;
        let (sub, photos) = narration(&a, &[(&page(), FILE)], true).await;
        let before = work_state(&a, &sub).await;
        let plain = "The river was fast.\nWe saw a heron.";
        a.mock_with(|m| {
            m.on("handwriting@1", [MockReply::InvalidJson(plain.into()), MockReply::InvalidJson(plain.into())])
        });
        a.run(&a.k.guardian, "handwriting", json!({ "attachmentId": photos[0] })).await.unwrap();
        let drafts = a.pending("handwriting").await;
        assert_eq!(drafts.len(), 1);
        let d = &drafts[0];
        assert_eq!(d["targetType"], "documents");
        assert_eq!(
            d["payload"]["data"],
            json!({
                "kind": "transcription",
                "title": "Transcription: Narration: The river (photo 1)",
                "body": plain,
                "studentIds": [a.k.eli],
                "courseId": a.k.course,
                "submissionId": sub,
                "attachmentId": photos[0],
            })
        );
        assert_eq!(d["payload"]["meta"]["unstructured"], json!(true));
        assert_eq!(work_state(&a, &sub).await, before);
    }

    /// An answer with no text is refused; nothing is stored.
    #[tokio::test]
    async fn handwriting_blank_answer_is_refused() {
        let mut a = AiKit::new("handwriting").await;
        let (_, photos) = narration(&a, &[(&page(), FILE)], true).await;
        a.mock_with(|m| m.on("handwriting@1", [MockReply::Json(json!({ "text": " \n " }))]));
        let e = a.run(&a.k.guardian, "handwriting", json!({ "attachmentId": photos[0] })).await.unwrap_err();
        assert!(e.to_string().contains("output.text"), "{e}");
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// Another household's photo is NotFound before anything is read or sent; a co-teacher may ask
    /// (an adult feature) and learns only that a draft waits; a student never reaches it.
    #[tokio::test]
    async fn handwriting_refuses_another_households_ids() {
        let mut a = AiKit::new("handwriting").await;
        let (_, photos) = narration(&a, &[(&page(), FILE)], true).await;
        let b = a.other_household("handwriting").await;
        let e = a.run(&b, "handwriting", json!({ "attachmentId": photos[0] })).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);

        let out = a.run(&a.k.coteacher, "handwriting", json!({ "attachmentId": photos[0] })).await.unwrap();
        assert_eq!(out, json!({ "status": "pending", "where": INBOX, "count": 1 }));
        let student = a.k.student_actor(&a.k.eli);
        let e = a.run(&student, "handwriting", json!({ "attachmentId": photos[0] })).await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    }
}
