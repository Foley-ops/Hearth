//! S339 · Portfolio captions and the term narrative (`portfolio_narrative`, D2, guardian): two
//! buttons on the portfolio page, one feature (AI_INTEGRATION §5.5 has one row for both).
//!
//! - **Captions** (`mode: "captions"`): the term's starred samples that have no caption yet and
//!   something to describe (turned-in work: its assignment's title and the first 600 characters of
//!   typed work; a photo or file attached to it: the assignment's title). The model writes one short
//!   caption per sample, describing the work and never judging it. Each caption is one pending
//!   `portfolio`/`caption` draft; accepting it stars the sample again through `portfolio.star`,
//!   which fills an empty caption and never replaces one (ADR-138), so the guardian's words win.
//! - **Narrative** (`mode: "narrative"`): a one-page story of the student's term from each
//!   course's record (as code computed it), up to twelve starred samples, the books finished and
//!   attendance. One pending `documents` draft of kind `term_narrative`; accepting it writes nothing.
//!
//! Never a sample starred from a quick note, or a photo attached to a note (`records::samples`).
//! Numbers in the narrative must be ones Hearth gave it, or the inbox says "Check numbers".

use std::collections::BTreeSet;
use std::sync::LazyLock;

use async_trait::async_trait;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::{CoreError, CoreResult, courses};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::records::{self, Depth, SampleOpts};
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::{Proposal, required_text};
use crate::registry::parse;

pub struct PortfolioNarrative;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("portfolio_narrative").expect("portfolio_narrative is in FEATURES"));

/// The most samples one captions run covers, and the most a narrative draws on.
const MAX_CAPTIONS: usize = 40;
const MAX_NARRATIVE_SAMPLES: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Captions,
    Narrative,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    student_id: String,
    term_id: Option<String>,
    mode: Mode,
}

#[async_trait]
impl AiFeature for PortfolioNarrative {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        let mut refs = Refs::default();
        // Household-scoped: another household's student (or term) is NotFound.
        let (student, s) = records::student_brief(ctx, req.student_id.trim(), &mut refs).await?;
        let scope = records::term_scope(ctx, req.term_id.as_deref()).await?;
        let narrative = req.mode == Mode::Narrative;
        let mut courses = vec![];
        let (mut reading, mut attendance) = (vec![], json!({}));
        if narrative {
            for c in courses::list(ctx.pool(), &ctx.actor()?.household_id, Some(&s.id))
                .await?
                .iter()
                .take(records::MAX_COURSES)
            {
                courses.push(records::course_record(ctx, &s, c, Some(&scope), Depth::Performance, &mut refs).await?);
            }
        }
        let opts = SampleOpts {
            with_captions: narrative,
            with_text: true,
            only_uncaptioned: !narrative,
            captionable_only: !narrative,
            max: if narrative { MAX_NARRATIVE_SAMPLES } else { MAX_CAPTIONS },
        };
        let samples = records::samples(ctx, &s, &scope, opts, &mut refs).await?;
        if narrative {
            reading = records::reading_done(ctx, &s, &scope).await?;
            attendance = records::attendance(ctx, &s, &scope).await?;
            if courses.is_empty() && samples.is_empty() && reading.is_empty() {
                return Err(CoreError::invalid(
                    "studentId",
                    format!("{} has no courses, samples or finished books this term yet", s.display_name),
                ));
            }
        } else if samples.is_empty() {
            // Nothing to describe: no model call.
            return Err(CoreError::invalid("studentId", "Every work sample this term already has a caption"));
        }
        let mut items = Map::new();
        for x in &samples {
            items.insert(
                x.value["ref"].as_str().unwrap_or_default().to_string(),
                json!({
                    "sourceType": x.item.source_type,
                    "sourceId": x.item.source_id,
                    "work": x.work,
                    "date": x.item.on_date,
                    "subject": x.item.subject_name,
                }),
            );
        }
        let prompt = json!({
            "mode": if narrative { "narrative" } else { "captions" },
            "student": student,
            "term": scope.brief(),
            "samples": samples.into_iter().map(|x| x.value).collect::<Vec<_>>(),
            "courses": courses,
            "reading": reading,
            "attendance": attendance,
        });
        let keep = json!({
            "mode": prompt["mode"],
            "studentId": s.id,
            "name": s.display_name,
            "termId": scope.id,
            "termName": scope.name.trim(),
            "items": items,
        });
        Ok(Context::new(prompt, DataClass::D2, vec![s.id.clone()], refs).with_keep(keep))
    }

    /// Captions: one `portfolio`/`caption` draft per sample (exactly `portfolio.star`'s request).
    /// Narrative: one `documents` draft. The part of the answer the mode didn't ask for is ignored.
    async fn drafts(&self, _ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let k = &c.keep;
        if k["mode"] == "narrative" {
            let n = &out["narrative"];
            let body = required_text("narrative.body", n["body"].as_str().unwrap_or(""))?;
            let title = match n["title"].as_str().map(str::trim).filter(|t| !t.is_empty()) {
                Some(t) => t.to_string(),
                None => format!("{}: {}", k["name"].as_str().unwrap_or(""), k["termName"].as_str().unwrap_or("")),
            };
            let extra = json!({ "studentIds": [k["studentId"]], "termId": k["termId"] });
            let mut p = Proposal::document("term_narrative", &title, &body, extra);
            p.meta = json!({ "summary": title, "studentIds": [k["studentId"]] });
            return Ok(vec![p]);
        }
        let list = out["captions"].as_array().map(Vec::as_slice).unwrap_or_default();
        if list.is_empty() {
            return Err(CoreError::invalid("captions", "The AI wrote no captions"));
        }
        let mut seen = BTreeSet::new();
        let mut drafts = vec![];
        for (i, x) in list.iter().enumerate() {
            let field = format!("captions[{i}].sample");
            let r = x["sample"].as_str().unwrap_or("");
            let item_id = c.refs.id("p", r, &field)?.to_string();
            if !seen.insert(item_id.clone()) {
                return Err(CoreError::invalid(field, "Each sample once"));
            }
            let caption = required_text(&format!("captions[{i}].caption"), x["caption"].as_str().unwrap_or(""))?;
            let it = &k["items"][r.trim()];
            drafts.push(Proposal {
                target_type: "portfolio",
                target_id: Some(item_id),
                op: "caption",
                data: json!({
                    "studentId": k["studentId"],
                    "sourceType": it["sourceType"],
                    "sourceId": it["sourceId"],
                    "caption": caption,
                }),
                meta: json!({ "summary": it["work"], "date": it["date"], "subject": it["subject"] }),
            });
        }
        Ok(drafts)
    }

    fn numbers_from_evidence(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;

    use super::*;
    use crate::ai_features::report_comments::tests::setup;
    use crate::ai_features::testing::AiKit;

    fn input(a: &AiKit, mode: &str) -> Value {
        json!({ "studentId": a.k.eli, "mode": mode })
    }

    /// A photo attached to a quick note for Eli, starred (it must never be sent or captioned).
    async fn note_photo(a: &AiKit) -> String {
        let k = &a.k;
        let note = hearth_core::notes::create(
            &k.app.pool,
            &k.guardian,
            hearth_core::notes::NewNote {
                student_id: k.eli.clone(),
                subject_id: None,
                body: "Doctor's letter about the eyes".into(),
                on_date: Some("2026-11-12".into()),
            },
            chrono::NaiveDate::from_ymd_opt(2026, 11, 12).unwrap(),
        )
        .await
        .unwrap();
        let png = include_bytes!("../../../../fixtures/uploads/tiny.png");
        let photo = hearth_core::attachments::create(
            &k.app.pool,
            &k.app.blobs,
            &k.guardian,
            "note",
            &note.id,
            png,
            Some("image/png"),
            Some("letter.png"),
        )
        .await
        .unwrap()
        .id;
        let item = k
            .guardian(
                "portfolio.star",
                json!({ "studentId": k.eli, "sourceType": "attachment", "sourceId": photo, "onDate": "2026-11-12" }),
            )
            .await
            .unwrap();
        item["id"].as_str().unwrap().to_string()
    }

    /// The portfolio item of Eli's starred Section 4.3 work.
    async fn work_item(a: &AiKit) -> String {
        let list = a.k.guardian("portfolio.list", json!({ "studentId": a.k.eli })).await.unwrap();
        let item = list.as_array().unwrap().iter().find(|i| i["sourceType"] == "submission").unwrap();
        item["id"].as_str().unwrap().to_string()
    }

    async fn caption_of(a: &AiKit, item: &str) -> Value {
        let list = a.k.guardian("portfolio.list", json!({ "studentId": a.k.eli })).await.unwrap();
        list.as_array().unwrap().iter().find(|i| i["id"] == item).unwrap()["caption"].clone()
    }

    /// The S339 Check for captions: one `portfolio`/`caption` draft (exactly `portfolio.star`'s
    /// request) for the uncaptioned work; nothing changes before accept; accepting fills the empty
    /// caption through `portfolio.star`. The note and the note's photo are never sent.
    #[tokio::test]
    async fn portfolio_captions_land_and_fill_only_empty_captions() {
        let a = AiKit::new("portfolio_narrative").await;
        setup(&a).await;
        let photo_item = note_photo(&a).await;
        let item = work_item(&a).await;
        let before = a.live_counts().await;

        let out = a.run(&a.k.guardian, "portfolio_narrative", input(&a, "captions")).await.unwrap();
        let drafts = a.pending("portfolio_narrative").await;
        assert_eq!(drafts.len(), 1, "{drafts:#?}");
        assert_eq!(out["draftIds"], json!([drafts[0]["id"]]));
        let d = &drafts[0];
        assert_eq!((d["source"].as_str(), d["promptVersion"].as_str()), (Some("ai"), Some("portfolio_narrative@1")));
        assert_eq!((d["targetType"].as_str(), d["payload"]["op"].as_str()), (Some("portfolio"), Some("caption")));
        assert_eq!(d["targetId"], json!(item));
        assert_eq!(
            d["payload"]["data"],
            json!({ "studentId": a.k.eli, "sourceType": "submission", "sourceId": a.k.eli_submission,
                    "caption": "Long division with every step shown" })
        );
        assert_eq!(d["payload"]["meta"]["summary"], "Section 4.3");
        assert_eq!(caption_of(&a, &item).await, Value::Null, "the caption is empty before accept");
        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");

        let sent = a.sent();
        for want in ["I divided 156 by 12", "Section 4.3", "p1", "captions"] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }
        for never in ["anxious", "Doctor", "letter.png", "Eli", a.k.eli_submission.as_str(), item.as_str()] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        assert!(!sent.contains("p2"), "only the one uncaptioned piece of work was offered: {sent}");
        assert!(drafts.iter().all(|d| d["targetId"] != json!(photo_item)));

        // Accept: `portfolio.star` fills the empty caption, on the same item.
        let r = a.k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap();
        assert_eq!(r["result"]["id"], json!(item));
        assert_eq!(caption_of(&a, &item).await, "Long division with every step shown");
        assert_eq!(caption_of(&a, &photo_item).await, Value::Null, "the note's photo is untouched");
    }

    /// A caption the guardian writes while the AI's draft waits is never replaced by accepting it.
    #[tokio::test]
    async fn portfolio_captions_never_replace_the_guardians() {
        let a = AiKit::new("portfolio_narrative").await;
        setup(&a).await;
        let item = work_item(&a).await;
        a.run(&a.k.guardian, "portfolio_narrative", input(&a, "captions")).await.unwrap();
        let drafts = a.pending("portfolio_narrative").await;
        assert_eq!(drafts.len(), 1);
        a.k.guardian(
            "portfolio.star",
            json!({ "studentId": a.k.eli, "sourceType": "submission", "sourceId": a.k.eli_submission,
                    "caption": "Our long division morning" }),
        )
        .await
        .unwrap();
        let r = a.k.guardian("draft.accept", json!({ "id": drafts[0]["id"] })).await.unwrap();
        assert_eq!(r["draft"]["status"], "accepted");
        assert_eq!(caption_of(&a, &item).await, "Our long division morning", "the guardian's words win");
    }

    /// With no uncaptioned work to describe, captions mode never calls a model.
    #[tokio::test]
    async fn every_sample_captioned_calls_no_model() {
        let a = AiKit::new("portfolio_narrative").await;
        setup(&a).await;
        note_photo(&a).await;
        a.k.guardian(
            "portfolio.star",
            json!({ "studentId": a.k.eli, "sourceType": "submission", "sourceId": a.k.eli_submission,
                    "caption": "Long division, every step shown" }),
        )
        .await
        .unwrap();
        let e = a.run(&a.k.guardian, "portfolio_narrative", input(&a, "captions")).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "studentId"), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// The S339 Check for the term narrative: one pending `documents` draft of kind
    /// `term_narrative`; the model saw code's attendance days, grades and the guardian's caption,
    /// never the note, the note's photo, a name or an id; accepting writes nothing.
    #[tokio::test]
    async fn term_narrative_lands_in_the_drafts_inbox() {
        let a = AiKit::new("portfolio_narrative").await;
        setup(&a).await;
        note_photo(&a).await;
        let before = a.live_counts().await;
        let out = a.run(&a.k.guardian, "portfolio_narrative", input(&a, "narrative")).await.unwrap();
        let drafts = a.pending("portfolio_narrative").await;
        assert_eq!(drafts.len(), 1, "{drafts:#?}");
        assert_eq!(out["draftIds"], json!([drafts[0]["id"]]));
        let d = &drafts[0];
        assert_eq!(d["targetType"], "documents");
        let data = &d["payload"]["data"];
        assert_eq!(data["kind"], "term_narrative");
        assert_eq!(data["title"], "Eli's fall term");
        assert!(data["body"].as_str().unwrap().starts_with("This term Eli studied Math 5"), "{data}");
        assert_eq!(data["studentIds"], json!([a.k.eli]));
        assert!(data["termId"].as_str().is_some());
        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");

        // The attendance days figure code computed for the term.
        let terms = hearth_core::terms::list(&a.k.app.pool, &a.k.guardian.household_id).await.unwrap();
        let today = crate::ai_features::testing::local_today(&a.k).await;
        let from = hearth_core::time::parse_date(&terms[0].term.start_date).unwrap();
        let to = hearth_core::time::parse_date(&terms[0].term.end_date).unwrap().min(today);
        let att = hearth_core::attendance::summary(
            &a.k.app.pool,
            &a.k.guardian.household_id,
            hearth_core::household::get(&a.k.app.pool, &a.k.guardian.household_id).await.unwrap().tz(),
            &a.k.eli,
            from,
            to,
        )
        .await
        .unwrap();
        let sent = a.sent();
        for want in [format!(r#"\"days\": \"{}\""#, att.days), "5 / 6".into(), "Math 5".into(), "narrative".into()] {
            assert!(sent.contains(&want), "{want} not in {sent}");
        }
        for never in ["anxious", "Doctor", "Eli", a.k.eli.as_str(), a.k.course.as_str()] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        let r = a.k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap();
        assert_eq!(r["result"], Value::Null);
        assert_eq!(a.live_counts().await, before);
    }

    /// A sample ref the model wasn't given, or one captioned twice, stores nothing; the narrative
    /// part of an answer in captions mode is ignored.
    #[tokio::test]
    async fn portfolio_captions_refuse_unknown_or_repeated_samples() {
        for captions in [
            json!([{ "sample": "p7", "caption": "A page of sums" }]),
            json!([{ "sample": "p1", "caption": "A page of sums" }, { "sample": "p1", "caption": "Again" }]),
            json!([]),
        ] {
            let mut a = AiKit::new("portfolio_narrative").await;
            setup(&a).await;
            let reply = json!({ "captions": captions, "narrative": { "title": "T", "body": "B" } });
            a.mock_with(|m| m.on("portfolio_narrative@1", [MockReply::Json(reply)]));
            assert!(a.run(&a.k.guardian, "portfolio_narrative", input(&a, "captions")).await.is_err());
            assert_eq!(a.count("ai_draft").await, 0);
        }
    }

    /// Household B's guardian naming A's student is NotFound, and nothing is sent (framework FC4).
    #[tokio::test]
    async fn portfolio_narrative_refuses_another_households_ids() {
        let mut a = AiKit::new("portfolio_narrative").await;
        setup(&a).await;
        let b = a.other_household("portfolio_narrative").await;
        for mode in ["captions", "narrative"] {
            let e = a.run(&b, "portfolio_narrative", input(&a, mode)).await.unwrap_err();
            assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        }
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);
    }
}
