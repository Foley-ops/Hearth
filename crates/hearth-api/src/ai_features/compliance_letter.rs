//! S338 · Compliance letters (`compliance_letter`, D1, guardian): "Write it in my words (AI)" on a
//! Compliance requirement that has a letter in the state's pack (Texas: the withdrawal letter).
//!
//! The model never writes a letter from scratch. Code fills the pack's own template first
//! (`documents::letter_parts`), with the dates as tokens (`[[DATE]]`, `[[START]]`) that code puts
//! back afterwards, so every date comes from household data (never the model, never hard-coded).
//! The model only re-words that letter in the tone the guardian picked, given the requirement's
//! own pack text. Then two code checks run, and either refuses the whole answer (no draft is
//! stored, and the cached answer is forgotten so "Try again" asks again):
//!
//! 1. every `[BLANK]` and `[[TOKEN]]` of the prepared letter is still there
//!    ([`compliance_guard::missing_blanks`]);
//! 2. no sentence states a legal duty that isn't in the pack text it was given
//!    ([`compliance_guard::extra_requirements`]): Hearth never invents a legal requirement.
//!
//! The draft is a `messages` letter; accepting it sends and writes nothing. The guardian prints and
//! sends it, then completes the compliance task with its usual evidence. The draft keeps the pack's
//! sources and its "not legal advice" note.

use std::sync::LazyLock;

use async_trait::async_trait;
use chrono::Utc;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::compliance::{documents, evaluate};
use hearth_core::{CoreError, CoreResult};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::common::{cut, local_today};
use super::compliance_guard::{added_blanks, extra_requirements, missing_blanks};
use super::evidence::unsourced_numbers;
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::{self, Proposal};
use crate::registry::parse;

pub struct ComplianceLetter;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("compliance_letter").expect("compliance_letter is in FEATURES"));

/// The tokens code fills after the model answers.
const DATE: &str = "[[DATE]]";
const START: &str = "[[START]]";

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Tone {
    Warm,
    #[default]
    Brief,
    Formal,
}

impl Tone {
    fn as_str(self) -> &'static str {
        match self {
            Tone::Warm => "warm",
            Tone::Brief => "brief",
            Tone::Formal => "formal",
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    requirement_key: String,
    student_id: Option<String>,
    #[serde(default)]
    tone: Tone,
}

/// A pack source as the draft lists it.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Source {
    title: String,
    url: String,
}

/// What the mapper needs besides the answer (never sent).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Keep {
    /// The prepared letter, as sent.
    letter: String,
    /// The pack text the letter may draw on: the letter and the requirement's task and rule.
    allowed: String,
    state: String,
    /// What `[[DATE]]` and `[[START]]` become.
    date: String,
    start: Option<String>,
    requirement_key: String,
    student_ids: Vec<String>,
    sources: Vec<Source>,
    note: String,
    pack_version: String,
    last_verified: Option<String>,
    /// Code's dates, which the restored letter cites (framework evidence).
    evidence: Vec<String>,
}

/// "tea.texas.gov" for "https://tea.texas.gov/about-tea/…".
fn host(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split(['/', '?', '#']).next().unwrap_or(rest).trim_start_matches("www.").to_string()
}

/// "isn't in your state's pack" before any model call.
fn no_letter() -> CoreError {
    CoreError::invalid("requirementKey", "This requirement has no letter in your state's pack")
}

impl ComplianceLetter {
    async fn build(&self, ctx: &Ctx, req: Req) -> CoreResult<Context> {
        let actor = ctx.actor()?;
        let pool = ctx.pool();
        let key = req.requirement_key.trim();
        if key.is_empty() || key.chars().count() > 80 {
            return Err(no_letter());
        }
        let today = local_today(ctx, Utc::now()).await?;
        // The pack's own template and the household's values; refused before any model call when
        // the requirement has no letter or no student is previously enrolled.
        let parts = match documents::letter_parts(pool, actor, key, req.student_id.as_deref(), today).await {
            Err(CoreError::NotFound(_)) => return Err(no_letter()),
            other => other?,
        };
        let start = parts.start.map(documents::long_date);
        // Dates go as tokens code fills; a start Hearth doesn't know stays a blank the parent fills.
        let vars = [
            ("date", DATE.to_string()),
            ("students", parts.students.clone()),
            ("start", if start.is_some() { START.to_string() } else { "[START DATE]".to_string() }),
        ];
        let letter = documents::render(parts.template, &vars);

        // The requirement's task and rule, word for word from the pack (the same as opening the
        // Compliance page: due tasks are created).
        let status = evaluate::evaluate(pool, &actor.household_id).await?;
        let r = status.requirements.iter().find(|r| r.key == parts.requirement_key).ok_or_else(no_letter)?;
        let state = status.jurisdiction.name.clone();
        let prompt = json!({
            "letter": letter,
            "requirement": { "title": cut(&r.title, 300), "body": cut(&r.body, 1000) },
            "state": cut(&state, 60),
            "tone": req.tone.as_str(),
        });
        let date = documents::long_date(today);
        let keep = Keep {
            allowed: format!("{letter}\n{}\n{}", r.title, r.body),
            letter,
            state,
            evidence: [Some(date.clone()), start.clone()].into_iter().flatten().collect(),
            date,
            start,
            requirement_key: parts.requirement_key.to_string(),
            student_ids: parts.student_ids.clone(),
            sources: r.sources.iter().map(|u| Source { title: host(u), url: u.clone() }).collect(),
            note: parts.note.to_string(),
            pack_version: status.jurisdiction.pack_version.clone(),
            last_verified: r.last_verified.clone().or(status.jurisdiction.last_verified.clone()),
        };
        let keep = serde_json::to_value(keep).map_err(CoreError::internal)?;
        Ok(Context::new(prompt, DataClass::D1, parts.student_ids, Refs::default()).with_keep(keep))
    }
}

#[async_trait]
impl AiFeature for ComplianceLetter {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        self.build(ctx, req).await
    }

    /// The re-worded letter, checked against the pack (every blank kept, no duty that isn't in the
    /// pack text), with code's dates put back: one `messages` letter.
    async fn drafts(&self, _ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let k: Keep = serde_json::from_value(c.keep.clone()).map_err(CoreError::internal)?;
        let subject = out["subject"].as_str().unwrap_or("").trim();
        let body = out["body"].as_str().unwrap_or("");
        if let Some(b) = missing_blanks(&k.letter, body).first() {
            return Err(CoreError::invalid("body", format!("The draft dropped a blank you need to fill: {b}")));
        }
        let text = format!("{subject}\n{body}");
        if let Some(b) = added_blanks(&k.letter, &text).first() {
            let why = if b.starts_with("[[") { "Hearth can't fill" } else { "isn't in the pack's letter" };
            return Err(CoreError::invalid("body", format!("The draft added a blank {why}: {b}")));
        }
        // Dates are code's tokens and the model is told never to write one: a number the pack text
        // doesn't have ("by May 1", "§ 25.086", "10 days") is refused, not only marked.
        if let Some(n) = unsourced_numbers(&text, &k.allowed).first() {
            return Err(CoreError::invalid(
                "body",
                format!(
                    "The draft added a number or date that isn't in the {} pack, so Hearth didn't keep it: {n}",
                    k.state
                ),
            ));
        }
        if let Some(s) = extra_requirements(&text, &k.allowed).first() {
            return Err(CoreError::invalid(
                "body",
                format!(
                    "The draft added wording about legal requirements that isn't in the {} pack, so Hearth didn't keep it: \"{s}\"",
                    k.state
                ),
            ));
        }
        let mut body = body.replace(DATE, &k.date);
        if let Some(start) = &k.start {
            body = body.replace(START, start);
        }
        let mut p = proposals::message("letter", None, Some(subject), &body)?;
        p.meta = json!({
            "summary": if subject.is_empty() { "Letter" } else { subject },
            "requirementKey": k.requirement_key,
            "studentIds": k.student_ids,
            "sources": k.sources,
            "note": k.note,
            "packVersion": k.pack_version,
            "lastVerified": k.last_verified,
        });
        Ok(vec![p])
    }

    fn numbers_from_evidence(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;
    use hearth_core::students::{self, StudentPatch};

    use super::*;
    use crate::ai_features::testing::{AiKit, fixtures, local_today};

    /// Eli: 5th grade, previously enrolled in a public school, homeschooling from August 17, 2026.
    async fn withdrawing(a: &AiKit) {
        let patch = StudentPatch {
            grade_label: Some(Some("5th grade".into())),
            previously_enrolled: Some(true),
            homeschool_start: Some(Some("2026-08-17".into())),
            ..Default::default()
        };
        students::update(&a.k.app.pool, &a.k.guardian, &a.k.eli, patch).await.unwrap();
    }

    fn input() -> Value {
        json!({ "requirementKey": "tx-withdrawal-letter", "tone": "warm" })
    }

    /// The fixture's body with `extra` appended.
    fn fixture_with(extra: &str) -> MockReply {
        let text = std::fs::read_to_string(fixtures("compliance_letter").join("compliance_letter_1.json")).unwrap();
        let mut v: Value = serde_json::from_str(&text).unwrap();
        let body = format!("{}{extra}", v["json"]["body"].as_str().unwrap());
        v["json"]["body"] = json!(body);
        MockReply::Json(v["json"].clone())
    }

    /// The S338 Check for letters: the letter lands in the drafts inbox as a `messages` letter, with
    /// the student's name restored and the dates from code; it keeps the pack's sources and note;
    /// nothing changes before or after accept; the model saw tokens and masked names, never a date.
    #[tokio::test]
    async fn compliance_letter_lands_in_the_drafts_inbox() {
        let a = AiKit::new("compliance_letter").await;
        withdrawing(&a).await;
        let today = documents::long_date(local_today(&a.k).await);
        let before = a.live_counts().await;

        let out = a.run(&a.k.guardian, "compliance_letter", input()).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"]);
        let drafts = a.pending("compliance_letter").await;
        assert_eq!(drafts.len(), 1, "{drafts:#?}");
        assert_eq!(out["summary"], "Withdrawal letter");
        let d = &drafts[0];
        assert_eq!(d["promptVersion"], "compliance_letter@1");
        assert_eq!((d["targetType"].as_str(), d["payload"]["op"].as_str()), (Some("messages"), Some("create")));
        let data = &d["payload"]["data"];
        assert_eq!(data["kind"], "letter");
        assert_eq!(data["subject"], "Withdrawal letter");
        let body = data["body"].as_str().unwrap();
        for want in
            ["Eli [LAST NAME] (grade 5)", "Starting August 17, 2026, Eli", &format!("{today}\n\n"), "[PRINCIPAL NAME]"]
        {
            assert!(body.contains(want), "{want} not in {body}");
        }
        assert!(!body.contains("[[") && !body.contains("Student A"), "{body}");
        let meta = &d["payload"]["meta"];
        assert_eq!(meta["requirementKey"], "tx-withdrawal-letter");
        assert_eq!(meta["studentIds"], json!([a.k.eli]));
        assert_eq!(meta["sources"][0]["title"], "tea.texas.gov");
        assert!(meta["sources"][0]["url"].as_str().unwrap().contains("tea.texas.gov"));
        assert!(meta["note"].as_str().unwrap().contains("not legal advice"));
        assert_eq!(meta["packVersion"], "2026.11.0");
        assert!(meta.get("warnings").is_none(), "code's dates are not invented numbers: {meta}");
        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");

        let sent = a.sent();
        for want in ["[[DATE]]", "[[START]]", "[PRINCIPAL NAME]", "Student A [LAST NAME] (grade 5)", "Texas", "warm"] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }
        for never in ["Eli", a.k.eli.as_str(), "August 17", "2026-08-17", today.as_str()] {
            assert!(!sent.contains(never), "{never} was sent");
        }

        let r = a.k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap();
        assert_eq!((r["draft"]["status"].as_str(), &r["result"]), (Some("accepted"), &Value::Null));
        assert_eq!(a.live_counts().await, before, "accepting a letter sends and writes nothing");
    }

    /// The S338 Check: a rewrite that adds a legal requirement the pack doesn't state is refused,
    /// and nothing is stored. The model did answer (the log says `ok`); Hearth refused the draft.
    #[tokio::test]
    async fn compliance_letter_refuses_requirements_not_in_the_pack() {
        let mut a = AiKit::new("compliance_letter").await;
        withdrawing(&a).await;
        for extra in [
            "\n\nTexas law requires you to keep this letter for two years.",
            "\n\nYou must also register with the district.",
        ] {
            a.mock_with(|m| m.on("compliance_letter@1", [fixture_with(extra)]));
            let e = a.run(&a.k.guardian, "compliance_letter", input()).await.unwrap_err();
            let msg = e.to_string();
            assert!(msg.contains("isn't in the Texas pack"), "{msg}");
            assert!(msg.contains(&format!("\"{}\"", extra.trim())), "the sentence is quoted: {msg}");
            assert_eq!(a.count("ai_draft").await, 0, "nothing is stored");
        }
        assert_eq!(a.outcomes().await, ["ok", "ok"]);
        assert_eq!(a.count("ai_cache").await, 0, "a refused answer is not kept");
    }

    /// A refused answer is not cached: "Try again" asks the model again and keeps the good answer.
    #[tokio::test]
    async fn compliance_letter_refusal_is_not_cached() {
        let mut a = AiKit::new("compliance_letter").await;
        withdrawing(&a).await;
        let bad = fixture_with("\n\nTexas law requires you to keep this letter for two years.");
        let good = fixture_with("");
        a.mock_with(|m| m.on("compliance_letter@1", [bad, good]));
        assert!(a.run(&a.k.guardian, "compliance_letter", input()).await.is_err());
        a.run(&a.k.guardian, "compliance_letter", input()).await.unwrap();
        assert_eq!(a.requests().len(), 2, "the second run asked the model again");
        assert!(!a.outcomes().await.iter().any(|o| o == "cache_hit"));
        assert_eq!(a.pending("compliance_letter").await.len(), 1);
    }

    /// A rewrite that loses a blank the parent fills, or makes up a token, is refused.
    #[tokio::test]
    async fn compliance_letter_keeps_every_blank() {
        let mut a = AiKit::new("compliance_letter").await;
        withdrawing(&a).await;
        let MockReply::Json(good) = fixture_with("") else { unreachable!() };
        let dropped = json!({ "subject": "Withdrawal letter",
                              "body": good["body"].as_str().unwrap().replace("[PRINCIPAL NAME]", "Principal") });
        let with = |extra: &str| {
            json!({ "subject": "Withdrawal letter",
                                         "body": format!("{}\n{extra}", good["body"].as_str().unwrap()) })
        };
        for (reply, want) in [
            (dropped, "dropped a blank you need to fill: [PRINCIPAL NAME]"),
            (with("[[SCHOOL DISTRICT]]"), "can't fill: [[SCHOOL DISTRICT]]"),
            (with("District ID: [DISTRICT ID NUMBER]"), "isn't in the pack's letter: [DISTRICT ID NUMBER]"),
            // The model never writes a date or a deadline: code's tokens are the only dates.
            (with("Please update your records by May 1."), "number or date that isn't in the Texas pack"),
        ] {
            a.mock_with(|m| m.on("compliance_letter@1", [MockReply::Json(reply)]));
            let e = a.run(&a.k.guardian, "compliance_letter", input()).await.unwrap_err();
            assert!(e.to_string().contains(want), "{e}");
        }
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// Without a homeschool start, the start stays a blank the parent fills (never a made-up date).
    #[tokio::test]
    async fn compliance_letter_without_a_start_keeps_the_blank() {
        let mut a = AiKit::new("compliance_letter").await;
        withdrawing(&a).await;
        let patch = StudentPatch { homeschool_start: Some(None), ..Default::default() };
        students::update(&a.k.app.pool, &a.k.guardian, &a.k.eli, patch).await.unwrap();
        let MockReply::Json(good) = fixture_with("") else { unreachable!() };
        let body = good["body"].as_str().unwrap().replace("[[START]]", "[START DATE]");
        a.mock_with(|m| {
            m.on("compliance_letter@1", [MockReply::Json(json!({ "subject": "Withdrawal letter", "body": body }))])
        });
        a.run(&a.k.guardian, "compliance_letter", input()).await.unwrap();
        assert!(a.sent().contains("Beginning [START DATE]") && !a.sent().contains("[[START]]"));
        let d = &a.pending("compliance_letter").await[0];
        assert!(d["payload"]["data"]["body"].as_str().unwrap().contains("Starting [START DATE]"));
    }

    /// Only a requirement with a letter in the pack, and only with a previously enrolled student:
    /// refused before any model call.
    #[tokio::test]
    async fn compliance_letter_needs_a_pack_template() {
        let a = AiKit::new("compliance_letter").await;
        let e = a.run(&a.k.guardian, "compliance_letter", input()).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "studentId"), "no one is withdrawing: {e:?}");
        withdrawing(&a).await;
        for key in ["tx-bona-fide-curriculum", "tx-tefa-application", "made-up"] {
            let e = a.run(&a.k.guardian, "compliance_letter", json!({ "requirementKey": key })).await.unwrap_err();
            assert!(e.to_string().contains("has no letter"), "{key}: {e:?}");
        }
        assert!(a.requests().is_empty(), "nothing was sent");
    }

    /// Household B's guardian naming A's student gets no letter, and nothing is sent (FC4).
    #[tokio::test]
    async fn compliance_letter_refuses_another_households_ids() {
        let mut a = AiKit::new("compliance_letter").await;
        withdrawing(&a).await;
        let b = a.other_household("compliance_letter").await;
        let e = a
            .run(&b, "compliance_letter", json!({ "requirementKey": "tx-withdrawal-letter", "studentId": a.k.eli }))
            .await
            .unwrap_err();
        assert!(
            matches!(&e, CoreError::Invalid { field, .. } if field == "studentId" || field == "requirementKey"),
            "{e:?}"
        );
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);
    }
}
