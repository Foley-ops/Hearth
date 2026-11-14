//! S339 · Transcript course descriptions (`course_descriptions`, D1, guardian, cacheable): "Course
//! descriptions (AI)" on the transcript page. For a school year's transcript lines, the model gets
//! each line's title, grade level and credits and, for a line filled from a course, that course's
//! planning record (subject, grade band, textbook titles, how much work was assigned and done) and
//! the textbook's top-level structure titles (structure only, never book text). It writes a 60 to
//! 120 word description of what was studied and how.
//!
//! Never the final grade (D2) or the line's private notes. The answer becomes one pending
//! `documents` draft of kind `course_descriptions`, one section per line, for the transcript packet.
//! Accepting it writes nothing: the guardian copies the descriptions; the transcript's notes are
//! the guardian's own and are never overwritten.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use async_trait::async_trait;
use chrono::Utc;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::books::{structure, textbooks};
use hearth_core::grading::transcript;
use hearth_core::{CoreError, CoreResult, courses};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::common::{self, cut};
use super::records::{self, Depth};
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::{Proposal, required_text};
use crate::registry::parse;

pub struct CourseDescriptions;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("course_descriptions").expect("course_descriptions is in FEATURES"));

/// The most transcript lines, and the most structure titles per course, one run sends.
const MAX_ENTRIES: usize = 20;
const MAX_OUTLINE: usize = 20;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    student_id: String,
    /// "2026–27"; the current school year when absent (as `transcript.list` says).
    school_year: Option<String>,
}

/// A credit count as a person writes it: "1", "0.5".
fn credits(x: f64) -> String {
    let r = (x * 100.0).round() / 100.0;
    if r.fract() == 0.0 { format!("{r:.0}") } else { format!("{r}") }
}

/// A structure node's label: its title, else its kind and number ("Chapter 3").
fn label(n: &structure::Node) -> Option<String> {
    let title = n.title.as_deref().map(str::trim).filter(|t| !t.is_empty());
    let number = n.number.as_deref().map(str::trim).filter(|t| !t.is_empty());
    let kind = {
        let mut c = n.kind.chars();
        c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
    };
    match (number, title) {
        (Some(no), Some(t)) => Some(format!("{kind} {no}: {t}")),
        (None, Some(t)) => Some(t.to_string()),
        (Some(no), None) => Some(format!("{kind} {no}")),
        (None, None) => None,
    }
}

#[async_trait]
impl AiFeature for CourseDescriptions {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        let actor = ctx.actor()?;
        let pool = ctx.pool();
        let mut refs = Refs::default();
        // Household-scoped: another household's student is NotFound.
        let (student, s) = records::student_brief(ctx, req.student_id.trim(), &mut refs).await?;
        let year = match req.school_year.as_deref().map(str::trim).filter(|y| !y.is_empty()) {
            Some(y) => y.replace('-', "–"),
            None => transcript::school_year_of(common::local_today(ctx, Utc::now()).await?),
        };
        let entries: Vec<transcript::Entry> =
            transcript::list(pool, actor, &s.id).await?.into_iter().filter(|e| e.school_year == year).collect();
        if entries.is_empty() {
            return Err(CoreError::invalid(
                "schoolYear",
                "Add this year's courses to the transcript first (Fill from gradebook)",
            ));
        }
        let enrolled = courses::list(pool, &actor.household_id, Some(&s.id)).await?;
        let shelf = textbooks::list(pool, actor, Some(&s.id)).await?;
        let mut lines = vec![];
        let mut titles = Map::new();
        for e in entries.iter().take(MAX_ENTRIES) {
            let r = refs.add("e", &e.id);
            let mut v = json!({
                "ref": r,
                "title": cut(e.title.trim(), 120),
                "gradeLabel": cut(e.grade_label.as_deref().unwrap_or_default().trim(), 40),
                "credits": credits(e.credits),
            });
            if let Some(c) = e.course_id.as_deref().and_then(|id| enrolled.iter().find(|c| c.row.id == id)) {
                v["course"] = records::course_record(ctx, &s, c, None, Depth::Planning, &mut refs).await?;
                let mut outline = vec![];
                for tb in shelf.iter().filter(|t| t.row.course_id.as_deref() == Some(c.row.id.as_str())) {
                    // Top-level structure only (chapters, units): never book text.
                    for t in structure::tree(pool, actor, &tb.row.id).await? {
                        if let Some(l) = label(&t.node).filter(|_| outline.len() < MAX_OUTLINE) {
                            outline.push(json!(cut(&l, 120)));
                        }
                    }
                }
                v["outline"] = json!(outline);
            }
            titles.insert(r, json!(e.title.trim()));
            lines.push(v);
        }
        let prompt = json!({ "student": student, "schoolYear": year, "courses": lines });
        let keep = json!({ "studentId": s.id, "name": s.display_name, "schoolYear": year, "entries": titles });
        Ok(Context::new(prompt, DataClass::D1, vec![s.id.clone()], refs).with_keep(keep))
    }

    /// One `documents` draft: a section per transcript line (its title from Hearth, the model's
    /// description), and the sections joined as its body.
    async fn drafts(&self, _ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let k = &c.keep;
        let mut seen = BTreeSet::new();
        let mut sections = vec![];
        for (i, x) in out["courses"].as_array().map(Vec::as_slice).unwrap_or_default().iter().enumerate() {
            let field = format!("courses[{i}].entry");
            let r = x["entry"].as_str().unwrap_or("");
            let id = c.refs.id("e", r, &field)?;
            if !seen.insert(id.to_string()) {
                return Err(CoreError::invalid(field, "Each course once"));
            }
            let description =
                required_text(&format!("courses[{i}].description"), x["description"].as_str().unwrap_or(""))?;
            sections.push(json!({ "heading": k["entries"][r.trim()], "body": description }));
        }
        if sections.is_empty() {
            return Err(CoreError::invalid("courses", "The AI wrote no descriptions"));
        }
        let body = sections
            .iter()
            .map(|s| format!("{}\n\n{}", s["heading"].as_str().unwrap_or(""), s["body"].as_str().unwrap_or("")))
            .collect::<Vec<_>>()
            .join("\n\n");
        let year = k["schoolYear"].as_str().unwrap_or("");
        let title = format!("Course descriptions: {} · {year}", k["name"].as_str().unwrap_or(""));
        let extra = json!({ "studentIds": [k["studentId"]], "schoolYear": year, "sections": sections });
        let mut p = Proposal::document("course_descriptions", &title, &body, extra);
        p.meta = json!({ "summary": title, "studentIds": [k["studentId"]] });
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

    /// Eli's transcript for this school year, filled from the gradebook (so the Math 5 line knows
    /// its course), then given a final grade, a credit and a private note. Returns the year.
    async fn transcript_line(a: &AiKit) -> String {
        let k = &a.k;
        k.guardian("grade.set", json!({ "assignmentId": k.eli_assignment, "score": 5 })).await.unwrap();
        k.guardian("transcript.fill", json!({ "studentId": k.eli })).await.unwrap();
        let list = k.guardian("transcript.list", json!({ "studentId": k.eli })).await.unwrap();
        let year = list["currentYear"].as_str().unwrap().to_string();
        let e = list["entries"].as_array().unwrap().iter().find(|e| e["title"] == "Math 5").unwrap().clone();
        assert_eq!(e["courseId"], json!(k.course));
        k.guardian(
            "transcript.upsert",
            json!({ "id": e["id"], "studentId": k.eli, "schoolYear": year, "title": "Math 5", "finalGrade": "A",
                    "credits": 1, "notes": "private-note-xyz" }),
        )
        .await
        .unwrap();
        year
    }

    /// The S339 Check for course descriptions: one pending `documents` draft with a section per
    /// line; the model saw the course's structure and work counts, never the final grade, the
    /// private note, a name or an id; accepting writes nothing.
    #[tokio::test]
    async fn course_descriptions_lands_in_the_drafts_inbox() {
        let a = AiKit::new("course_descriptions").await;
        let year = transcript_line(&a).await;
        let before = a.live_counts().await;
        let out = a.run(&a.k.guardian, "course_descriptions", json!({ "studentId": a.k.eli })).await.unwrap();
        let drafts = a.pending("course_descriptions").await;
        assert_eq!(drafts.len(), 1, "{drafts:#?}");
        assert_eq!(out["draftIds"], json!([drafts[0]["id"]]));
        let d = &drafts[0];
        assert_eq!((d["source"].as_str(), d["promptVersion"].as_str()), (Some("ai"), Some("course_descriptions@1")));
        assert_eq!(d["targetType"], "documents");
        let data = &d["payload"]["data"];
        assert_eq!(data["kind"], "course_descriptions");
        assert_eq!(data["title"], format!("Course descriptions: Eli · {year}"));
        assert_eq!(data["schoolYear"], json!(year));
        assert_eq!(data["studentIds"], json!([a.k.eli]));
        assert_eq!(data["sections"][0]["heading"], "Math 5");
        assert!(data["sections"][0]["body"].as_str().unwrap().starts_with("Math 5 covered fractions"));
        assert!(data["body"].as_str().unwrap().starts_with("Math 5\n\nMath 5 covered"));
        let warnings = d["payload"]["meta"]["warnings"].as_array().cloned().unwrap_or_default();
        assert!(!warnings.contains(&json!("number_not_in_evidence")), "{}", d["payload"]["meta"]);
        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");

        let sent = a.sent();
        for want in ["Math 5", "Sample Math 5", "Chapter 1", "e1", "\\\"credits\\\": \\\"1\\\"", "\\\"assigned\\\": 1"]
        {
            assert!(sent.contains(want), "{want} not in {sent}");
        }
        for never in
            ["private-note-xyz", "finalGrade", "Eli", "averageToDate", "5 / 6", a.k.eli.as_str(), a.k.course.as_str()]
        {
            assert!(!sent.contains(never), "{never} was sent");
        }
        let r = a.k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap();
        assert_eq!(r["result"], Value::Null);
        assert_eq!(a.live_counts().await, before);
        let list = a.k.guardian("transcript.list", json!({ "studentId": a.k.eli })).await.unwrap();
        let e = list["entries"].as_array().unwrap().iter().find(|e| e["title"] == "Math 5").unwrap().clone();
        assert_eq!((e["notes"].as_str(), e["finalGrade"].as_str()), (Some("private-note-xyz"), Some("A")));
    }

    /// A year with no transcript lines is refused before any model call; a line ref the model
    /// wasn't given stores nothing.
    #[tokio::test]
    async fn course_descriptions_checks_the_year_and_the_refs() {
        let mut a = AiKit::new("course_descriptions").await;
        let e = a.run(&a.k.guardian, "course_descriptions", json!({ "studentId": a.k.eli })).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "schoolYear"), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        transcript_line(&a).await;
        let e = a
            .run(&a.k.guardian, "course_descriptions", json!({ "studentId": a.k.eli, "schoolYear": "1999-00" }))
            .await
            .unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "schoolYear"), "{e:?}");
        let reply = json!({ "courses": [{ "entry": "e4", "description": "A course." }] });
        a.mock_with(|m| m.on("course_descriptions@1", [MockReply::Json(reply)]));
        assert!(a.run(&a.k.guardian, "course_descriptions", json!({ "studentId": a.k.eli })).await.is_err());
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// Household B's guardian naming A's student is NotFound, and nothing is sent (framework FC4).
    #[tokio::test]
    async fn course_descriptions_refuses_another_households_ids() {
        let mut a = AiKit::new("course_descriptions").await;
        transcript_line(&a).await;
        let b = a.other_household("course_descriptions").await;
        let e = a.run(&b, "course_descriptions", json!({ "studentId": a.k.eli })).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);
    }
}
