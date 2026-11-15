//! S341 · Research explainer (`research_explainer`, D0, adults): "Explain (AI)" on a study in
//! Library → Research. The model gets one study from the shared research library (its title,
//! authors, venue, year, evidence label, design, categories and summary), never household data,
//! and explains it in plain language. Code renders the document: the headings, then the study's
//! own evidence label and citation line (from the library, never the model). Numbers in the
//! explanation must be ones the study record holds, or the inbox says "Check numbers".
//!
//! It is one pending `documents` draft in the guardian's inbox (a co-teacher's run goes there
//! too); accepting it writes nothing. D0 and cacheable: asking about the same study again returns
//! the draft already waiting.

use std::sync::LazyLock;

use async_trait::async_trait;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::library::research;
use hearth_core::{CoreError, CoreResult};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::common::{cut, host};
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::{Proposal, required_text};
use crate::registry::parse;

pub struct ResearchExplainer;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("research_explainer").expect("research_explainer is in FEATURES"));

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    study_id: String,
}

/// What the mapper needs besides the answer (never sent).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Keep {
    study_id: String,
    title: String,
    /// "Kunzman & Gaither (2020). Homeschooling: …. Other Education 9(1)."
    citation: String,
    evidence_label: String,
    url: Option<String>,
    doi: Option<String>,
}

/// The study's citation line, from the library record only.
fn citation(s: &research::Study) -> String {
    let mut out = s.authors.trim().to_string();
    if let Some(y) = s.year {
        out.push_str(&format!(" ({y})"));
    }
    if !out.is_empty() {
        out.push_str(". ");
    }
    out.push_str(s.title.trim().trim_end_matches('.'));
    out.push('.');
    if let Some(v) = s.venue.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        out.push_str(&format!(" {}.", v.trim_end_matches('.')));
    }
    out
}

/// The link a source opens: the study's URL, else its DOI.
fn link(url: Option<&str>, doi: Option<&str>) -> Option<String> {
    url.map(str::trim).filter(|u| !u.is_empty()).map(str::to_string).or_else(|| {
        doi.map(str::trim)
            .filter(|d| !d.is_empty())
            .map(|d| if d.starts_with("http") { d.to_string() } else { format!("https://doi.org/{d}") })
    })
}

impl ResearchExplainer {
    async fn build(&self, ctx: &Ctx, req: Req) -> CoreResult<Context> {
        // The shared research library and the household's own packs (ADR-177).
        let (_, list) = research::studies(ctx.pool(), &ctx.actor()?.household_id).await?;
        let s = list.into_iter().find(|s| s.id == req.study_id.trim()).ok_or_else(|| CoreError::not_found("study"))?;
        let categories: Vec<String> = serde_json::from_str::<Vec<String>>(&s.categories_json)
            .unwrap_or_default()
            .iter()
            .take(10)
            .map(|c| cut(c, 80))
            .collect();
        let prompt = json!({
            "study": {
                "title": cut(&s.title, 300),
                "authors": cut(&s.authors, 300),
                "venue": cut(s.venue.as_deref().unwrap_or_default(), 200),
                "year": s.year.filter(|y| (1000..=9999).contains(y)).map(|y| y.to_string()).unwrap_or_default(),
                "evidenceLabel": cut(&s.evidence_label, 60),
                "design": cut(s.design.as_deref().unwrap_or_default(), 120),
                "categories": categories,
                "summary": cut(&s.summary, 2000),
            }
        });
        let keep = Keep {
            study_id: s.id.clone(),
            title: s.title.clone(),
            citation: citation(&s),
            evidence_label: s.evidence_label.clone(),
            url: s.url.clone(),
            doi: s.doi.clone(),
        };
        let keep = serde_json::to_value(keep).map_err(CoreError::internal)?;
        Ok(Context::new(prompt, DataClass::D0, vec![], Refs::default()).with_keep(keep))
    }
}

#[async_trait]
impl AiFeature for ResearchExplainer {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        self.build(ctx, req).await
    }

    /// One `documents` draft, rendered by code: the explanation under fixed headings, then the
    /// study's evidence label and citation from the library.
    async fn drafts(&self, _ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let k: Keep = serde_json::from_value(c.keep.clone()).map_err(CoreError::internal)?;
        let points = |field: &str| -> CoreResult<String> {
            let list: Vec<String> = out[field]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(|p| format!("- {p}"))
                .collect();
            if list.is_empty() {
                return Err(CoreError::invalid(field, "Give at least one point"));
            }
            Ok(list.join("\n"))
        };
        let sections = vec![
            json!({ "heading": "What it found", "body": required_text("summary", out["summary"].as_str().unwrap_or(""))? }),
            json!({ "heading": "What it shows", "body": points("shows")? }),
            json!({ "heading": "What it doesn't show", "body": points("doesNotShow")? }),
            json!({ "heading": "At home", "body": required_text("forParents", out["forParents"].as_str().unwrap_or(""))? }),
            json!({ "heading": "Source", "body": format!("Evidence: {}\n{}", k.evidence_label, k.citation) }),
        ];
        let body = sections
            .iter()
            .map(|s| format!("{}\n{}", s["heading"].as_str().unwrap_or(""), s["body"].as_str().unwrap_or("")))
            .collect::<Vec<_>>()
            .join("\n\n");
        let title = format!("About: {}", cut(&k.title, 120));
        let link = link(k.url.as_deref(), k.doi.as_deref());
        let sources: Vec<Value> = link.iter().map(|u| json!({ "title": host(u), "url": u })).collect();
        let mut p = Proposal::document(
            "research_explainer",
            &title,
            &body,
            json!({ "studyId": k.study_id, "url": k.url, "doi": k.doi, "sections": sections, "sources": sources }),
        );
        p.meta = json!({ "summary": title, "evidenceLabel": k.evidence_label });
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
    use crate::ai_features::testing::AiKit;

    const STUDY: &str = "core-research:kunzman-gaither-2020";

    fn input() -> Value {
        json!({ "studyId": STUDY })
    }

    /// The Check: a co-teacher's "Explain (AI)" lands in the guardian's drafts inbox as one
    /// `documents` draft with code's evidence label and citation line; nothing about the household
    /// is sent; nothing changes, before or after accept. Asking again is a cache hit that returns
    /// the same draft.
    #[tokio::test]
    async fn research_explainer_lands_in_the_drafts_inbox() {
        let a = AiKit::new("research_explainer").await;
        let before = a.live_counts().await;
        let out = a.run(&a.k.coteacher, "research_explainer", input()).await.unwrap();
        assert_eq!(out["count"], 1, "{out}");
        assert!(out.get("draftIds").is_none() && out.get("summary").is_none(), "a co-teacher learns only the count");
        let drafts = a.pending("research_explainer").await;
        assert_eq!(drafts.len(), 1, "{drafts:#?}");
        let d = &drafts[0];
        assert_eq!((d["source"].as_str(), d["promptVersion"].as_str()), (Some("ai"), Some("research_explainer@1")));
        assert_eq!((d["targetType"].as_str(), d["payload"]["op"].as_str()), (Some("documents"), Some("create")));
        let data = &d["payload"]["data"];
        assert_eq!(data["kind"], "research_explainer");
        assert_eq!(data["studyId"], STUDY);
        assert_eq!(data["title"], "About: Homeschooling: An Updated Comprehensive Survey of the Research");
        let body = data["body"].as_str().unwrap();
        for want in [
            "What it found\nThis review gathers",
            "What it shows\n- Where the research",
            "What it doesn't show\n- That homeschooling",
            "At home\n",
            "Evidence: Peer-reviewed journal",
            "Kunzman & Gaither (2020). Homeschooling: An Updated Comprehensive Survey of the Research. Other Education 9(1).",
        ] {
            assert!(body.contains(want), "{want} not in {body}");
        }
        assert!(d["payload"]["meta"].get("warnings").is_none(), "{}", d["payload"]["meta"]);
        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");

        let sent = a.sent();
        assert!(sent.contains("Systematic review") && sent.contains("Peer-reviewed journal"), "{sent}");
        for never in ["Eli", "June", "Demo Homeschool", "Nick", a.k.eli.as_str(), STUDY] {
            assert!(!sent.contains(never), "{never} was sent");
        }

        // The same study again: the cached answer, and the draft already waiting.
        let again = a.run(&a.k.guardian, "research_explainer", input()).await.unwrap();
        assert_eq!(again["draftIds"], json!([d["id"]]));
        assert_eq!(a.outcomes().await, ["ok", "cache_hit"]);
        assert_eq!(a.pending("research_explainer").await.len(), 1);

        let r = a.k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap();
        assert_eq!((r["draft"]["status"].as_str(), &r["result"]), (Some("accepted"), &Value::Null));
        assert_eq!(a.live_counts().await, before, "accepting an explanation writes nothing");
    }

    /// A number the study record doesn't hold (an effect size the model made up) is marked
    /// "Check numbers"; the study's own year is not.
    #[tokio::test]
    async fn research_explainer_number_warning() {
        let mut a = AiKit::new("research_explainer").await;
        let reply = json!({
            "summary": "This 2020 review found homeschooled children scored 37 points higher.",
            "shows": ["A large effect"], "doesNotShow": ["Why"], "forParents": "Read it."
        });
        a.mock_with(|m| m.on("research_explainer@1", [MockReply::Json(reply)]));
        a.run(&a.k.guardian, "research_explainer", input()).await.unwrap();
        let d = &a.pending("research_explainer").await[0];
        assert_eq!(d["payload"]["meta"]["warnings"], json!(["number_not_in_evidence"]));
        assert_eq!(d["payload"]["meta"]["unsourced"], json!(["37"]));
    }

    /// An unknown study is NotFound before anything is sent; a student never reaches it.
    #[tokio::test]
    async fn research_explainer_needs_a_library_study() {
        let a = AiKit::new("research_explainer").await;
        let e = a.run(&a.k.guardian, "research_explainer", json!({ "studyId": "made-up" })).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        let e = a.run(&a.k.guardian, "research_explainer", json!({ "studyId": STUDY, "extra": 1 })).await.unwrap_err();
        assert!(matches!(e, CoreError::Invalid { .. }), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
    }

    #[test]
    fn citation_and_link_come_from_the_record() {
        let s = research::Study {
            id: "x".into(),
            pack_id: "p".into(),
            title: "A study.".into(),
            authors: "Smith".into(),
            venue: None,
            year: None,
            evidence_label: "Government report".into(),
            design: None,
            categories_json: "[]".into(),
            summary: "s".into(),
            url: None,
            doi: Some("10.1/abc".into()),
        };
        assert_eq!(citation(&s), "Smith. A study.");
        assert_eq!(link(s.url.as_deref(), s.doi.as_deref()).as_deref(), Some("https://doi.org/10.1/abc"));
        assert_eq!(link(Some(" "), None), None);
    }
}
