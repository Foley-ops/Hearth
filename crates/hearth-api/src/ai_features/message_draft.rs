//! S338 · Message drafts (`message_draft`, D2, guardian): "Write with AI" at the top of the drafts
//! inbox. From who it is for (a tutor, the co-op, a school, a relative), what it is about in the
//! guardian's words and, if the guardian picks one, a student, the model writes a short email,
//! note or letter. With "Include how the term is going" it also gets that student's term as the
//! Progress page computed it (flags and course averages to date; [`records::progress_brief`]).
//!
//! The answer becomes one pending `messages` draft. Accepting it sends and writes nothing: the
//! guardian copies it out and sends it themselves. The recipient's name ("Ms. Rivera") is never
//! sent: the model writes "Hi [NAME]," and code puts the name in, so a name from outside the
//! household never reaches a model. Numbers in the message must be ones Hearth gave it, or the
//! inbox says "Check numbers".

use std::sync::LazyLock;

use async_trait::async_trait;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::{CoreError, CoreResult};
use serde::Deserialize;
use serde_json::{Value, json};

use super::records;
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::{self, Proposal};
use crate::registry::parse;

pub struct MessageDraft;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("message_draft").expect("message_draft is in FEATURES"));

/// The longest "what it is about" and recipient name (the form's limits too).
const MAX_ABOUT: usize = 500;
const MAX_TO_LABEL: usize = 80;

/// Who the message is for.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum To {
    Tutor,
    Coop,
    School,
    Relative,
    Other,
}

impl To {
    /// As the prompt reads it (the input schema's `to` enum).
    fn phrase(self) -> &'static str {
        match self {
            To::Tutor => "a tutor",
            To::Coop => "the homeschool co-op",
            To::School => "a school",
            To::Relative => "a relative",
            To::Other => "someone outside the family",
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    to: To,
    /// The recipient's name: kept on this computer, put into the greeting by code.
    to_label: Option<String>,
    /// What the message is about, in the guardian's words (1 to 500 characters).
    about: String,
    student_id: Option<String>,
    /// Send the student's term flags and course averages (needs a student).
    #[serde(default)]
    include_progress: bool,
}

impl MessageDraft {
    async fn build(&self, ctx: &Ctx, req: Req) -> CoreResult<Context> {
        let about = req.about.trim().to_string();
        if about.is_empty() {
            return Err(CoreError::invalid("about", "Say what the message is about"));
        }
        if about.chars().count() > MAX_ABOUT {
            return Err(CoreError::invalid("about", "Keep it to 500 characters"));
        }
        let to_label = req.to_label.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        if to_label.as_ref().is_some_and(|l| l.chars().count() > MAX_TO_LABEL) {
            return Err(CoreError::invalid("toLabel", "Keep the name to 80 characters"));
        }

        let mut refs = Refs::default();
        let mut subjects = vec![];
        let (student, progress) = match req.student_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(sid) => {
                // Household-scoped: another household's student is NotFound.
                let (brief, s) = records::student_brief(ctx, sid, &mut refs).await?;
                subjects.push(s.id.clone());
                let progress = if req.include_progress {
                    records::progress_brief(ctx, &s, &mut refs).await?
                } else {
                    json!({ "included": false })
                };
                (brief, progress)
            }
            None => (json!({ "included": false }), json!({ "included": false })),
        };
        let includes_progress = progress["included"] == json!(true);
        let prompt = json!({ "to": req.to.phrase(), "about": about, "student": student, "progress": progress });
        let keep = json!({ "toLabel": to_label, "studentIds": subjects, "includesProgress": includes_progress });
        Ok(Context::new(prompt, DataClass::D2, subjects, refs).with_keep(keep))
    }
}

#[async_trait]
impl AiFeature for MessageDraft {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    /// What the asker typed (or said), checked against the sensitive-terms list (ADR-179).
    fn typed_fields(&self) -> &'static [&'static str] {
        &["about"]
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        self.build(ctx, req).await
    }

    /// One `messages` draft: the model's kind, subject and body, with the recipient's name put into
    /// the greeting by code.
    async fn drafts(&self, _ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let kind = out["kind"].as_str().unwrap_or("");
        let mut body = out["body"].as_str().unwrap_or("").to_string();
        let to_label = c.keep["toLabel"].as_str();
        if let Some(name) = to_label {
            body = body.replace("[NAME]", name);
        }
        let mut p = proposals::message(kind, to_label, out["subject"].as_str(), &body)?;
        p.meta = json!({ "includesProgress": c.keep["includesProgress"] });
        if let Some(s) = p.data["subject"].as_str() {
            p.meta["summary"] = json!(s);
        }
        if c.keep["studentIds"].as_array().is_some_and(|a| !a.is_empty()) {
            p.meta["studentIds"] = c.keep["studentIds"].clone();
        }
        Ok(vec![p])
    }

    fn numbers_from_evidence(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;

    use super::*;
    use crate::ai_features::testing::{AiKit, warnings};

    fn input(a: &AiKit, include_progress: bool) -> Value {
        json!({ "to": "tutor", "toLabel": "Ms. Rivera", "about": "Update on this term",
                "studentId": a.k.eli, "includeProgress": include_progress })
    }

    /// Eli's Section 4.3 graded 5 of 6, so Math 5 has an average to date. Returns its display.
    async fn graded(a: &AiKit) -> String {
        a.k.guardian("grade.set", json!({ "assignmentId": a.k.eli_assignment, "score": 5 })).await.unwrap();
        let gb =
            hearth_core::grading::store::gradebook(&a.k.app.pool, &a.k.guardian.household_id, &a.k.course, &a.k.eli)
                .await
                .unwrap();
        assert_ne!(gb.average.display, "–", "Math 5 has an average to date");
        gb.average.display
    }

    /// The S338 Check for messages: the draft lands in the drafts inbox as a `messages` draft with
    /// the recipient's name put in by code; nothing changes before or after accept; the model saw
    /// masked names, refs and code's averages, never the recipient or an id.
    #[tokio::test]
    async fn message_draft_lands_in_the_drafts_inbox() {
        let a = AiKit::new("message_draft").await;
        let average = graded(&a).await;
        let before = a.live_counts().await;

        let out = a.run(&a.k.guardian, "message_draft", input(&a, true)).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"]);
        let drafts = a.pending("message_draft").await;
        assert_eq!(drafts.len(), 1, "{drafts:#?}");
        assert_eq!(out["draftIds"], json!([drafts[0]["id"]]));
        assert_eq!(out["summary"], "How Eli's term is going");
        let d = &drafts[0];
        assert_eq!((d["source"].as_str(), d["promptVersion"].as_str()), (Some("ai"), Some("message_draft@1")));
        assert_eq!((d["targetType"].as_str(), d["payload"]["op"].as_str()), (Some("messages"), Some("create")));
        let data = &d["payload"]["data"];
        assert_eq!(data["kind"], "email");
        assert_eq!(data["toLabel"], "Ms. Rivera");
        assert_eq!(data["subject"], "How Eli's term is going");
        let body = data["body"].as_str().unwrap();
        assert!(body.starts_with("Hi Ms. Rivera,") && body.contains("Eli has been working steadily"), "{body}");
        assert!(body.ends_with("[PARENT NAME]"), "the parent signs it");
        let meta = &d["payload"]["meta"];
        assert_eq!(meta["studentIds"], json!([a.k.eli]));
        assert_eq!(meta["includesProgress"], json!(true));
        let warnings = meta["warnings"].as_array().cloned().unwrap_or_default();
        assert!(!warnings.contains(&json!("number_not_in_evidence")), "{meta}");
        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");

        let sent = a.sent();
        for want in ["Student A", "Math 5", "averageToDate", average.as_str(), "a tutor", "s1", "c1"] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }
        for never in ["Eli", "Ms. Rivera", "Rivera", a.k.eli.as_str(), a.k.course.as_str(), "2015-09-01"] {
            assert!(!sent.contains(never), "{never} was sent");
        }

        // Accepting it sends and writes nothing.
        let r = a.k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap();
        assert_eq!(r["draft"]["status"], "accepted");
        assert_eq!(r["result"], Value::Null);
        assert_eq!(a.live_counts().await, before);
    }

    /// Without "how the term is going" no grade or flag is sent; without a student, no student.
    /// Without a recipient's name the greeting keeps its blank.
    #[tokio::test]
    async fn message_draft_without_progress_sends_no_grades() {
        let a = AiKit::new("message_draft").await;
        let average = graded(&a).await;
        a.run(&a.k.guardian, "message_draft", input(&a, false)).await.unwrap();
        let sent = a.sent();
        assert!(sent.contains(r#"\"included\": false"#) && sent.contains("Student A"), "{sent}");
        assert!(!sent.contains(&average) && !sent.contains("averageToDate") && !sent.contains("Math 5"), "{sent}");

        a.run(&a.k.guardian, "message_draft", json!({ "to": "relative", "about": "Can we swap Tuesday?" }))
            .await
            .unwrap();
        let last = a.requests().last().map(|r| format!("{r:?}")).unwrap();
        assert!(!last.contains("Student A") && last.contains("Who it is for: a relative"), "{last}");
        let drafts = a.pending("message_draft").await;
        let plain = drafts.iter().find(|d| d["payload"]["data"].get("toLabel").is_none()).unwrap();
        assert!(plain["payload"]["data"]["body"].as_str().unwrap().starts_with("Hi [NAME],"));
        assert!(plain["payload"]["meta"].get("studentIds").is_none());
    }

    /// A number the model made up (not among those Hearth sent) gets "Check numbers".
    #[tokio::test]
    async fn message_draft_numbers_come_from_code() {
        let mut a = AiKit::new("message_draft").await;
        graded(&a).await;
        let reply = json!({ "kind": "email", "subject": "Term update",
                            "body": "Hi [NAME],\n\nStudent A scored 97% this term.\n\n[PARENT NAME]" });
        a.mock_with(|m| m.on("message_draft@1", [MockReply::Json(reply)]));
        a.run(&a.k.guardian, "message_draft", input(&a, true)).await.unwrap();
        let d = &a.pending("message_draft").await[0];
        assert_eq!(d["payload"]["meta"]["warnings"], json!(["number_not_in_evidence"]));
        assert_eq!(d["payload"]["meta"]["unsourced"], json!(["97"]));
    }

    /// Two answers that aren't JSON give the plain-text fallback: one `documents` draft, marked
    /// unstructured (`fallback: text`, framework FC13).
    #[tokio::test]
    async fn message_draft_text_fallback_is_a_plain_document() {
        let mut a = AiKit::new("message_draft").await;
        let text = "Hi [NAME], a quick note about Student A's week. [PARENT NAME]";
        a.mock_with(|m| m.on("message_draft@1", [MockReply::InvalidJson(text.into())]));
        a.run(&a.k.guardian, "message_draft", input(&a, false)).await.unwrap();
        let d = a.pending("message_draft").await;
        assert_eq!(d.len(), 1);
        assert_eq!(d[0]["targetType"], "documents");
        assert_eq!(d[0]["payload"]["meta"]["unstructured"], json!(true));
        let body = d[0]["payload"]["data"]["body"].as_str().unwrap();
        assert!(body.contains("about Eli's week"), "{body}");
    }

    /// A blank or overlong request, an unknown recipient kind or field: refused before any model call.
    #[tokio::test]
    async fn message_draft_checks_the_request() {
        let a = AiKit::new("message_draft").await;
        for (input, field) in [
            (json!({ "to": "tutor", "about": "   " }), "about"),
            (json!({ "to": "tutor", "about": "x".repeat(501) }), "about"),
            (json!({ "to": "tutor", "about": "Hello", "toLabel": "x".repeat(81) }), "toLabel"),
        ] {
            let e = a.run(&a.k.guardian, "message_draft", input.clone()).await.unwrap_err();
            assert!(matches!(&e, CoreError::Invalid { field: f, .. } if f == field), "{input}: {e:?}");
        }
        for input in [json!({ "to": "principal", "about": "Hello" }), json!({ "to": "tutor", "about": "Hi", "x": 1 })] {
            assert!(a.run(&a.k.guardian, "message_draft", input).await.is_err());
        }
        assert!(a.requests().is_empty(), "nothing was sent");
    }

    /// Household B's guardian naming A's student is NotFound, and nothing is sent (framework FC4).
    #[tokio::test]
    async fn message_draft_refuses_another_households_ids() {
        let mut a = AiKit::new("message_draft").await;
        let b = a.other_household("message_draft").await;
        let e = a.run(&b, "message_draft", input(&a, true)).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// ADR-179: "What's it about?" words that look like grades and a diagnosis are sent as typed
    /// (warn-only: nothing masked, refused or routed differently) and the draft records the
    /// classes, never the words.
    #[tokio::test]
    async fn message_draft_records_sensitive_words_without_blocking() {
        let a = AiKit::new("message_draft").await;
        let mut req = input(&a, false);
        req["about"] = json!("His grades are slipping since the ADHD diagnosis");
        a.run(&a.k.guardian, "message_draft", req).await.unwrap();
        assert!(a.sent().contains("grades are slipping since the ADHD diagnosis"), "sent as typed");
        let d = &a.pending("message_draft").await[0];
        let w = warnings(d);
        assert!(w.contains(&"sensitive_d2".into()) && w.contains(&"sensitive_d3".into()), "{w:?}");
        assert!(!d["payload"]["meta"].to_string().contains("ADHD"), "{}", d["payload"]["meta"]);
    }
}
