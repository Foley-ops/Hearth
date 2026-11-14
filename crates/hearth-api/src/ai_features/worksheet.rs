//! S333 · Printable worksheets (`worksheet`, D1, small tier, adult): "Printable worksheet (AI)" on an
//! assignment's row of the Gradebook. The model lays out the assignment's problems as one
//! worksheet: a title, short instructions, one new worked example, and sections grouping the
//! problems by type. Accepting writes nothing; the guardian prints the accepted worksheet as a PDF
//! (`draft.pdf`, `hearth_core::drafts::print`).
//!
//! Only practice Hearth wrote or the family typed is laid out: an assignment from a book's pages
//! (a `templateKey`, or a `structureNodeId`; AI materials never set one) is refused, so a book's
//! problem numbers never become a worksheet. The model sees the assignment's title, its course's
//! title, the student's grade label (never a name, an age or the date of birth), which layout this
//! is (`materials::round`) and each problem's own text under a ref (`it1`, …), all fenced as data.
//! It never sees an id, an answer, the guardian's private key or any book text (Hearth stores none).
//!
//! The model refers to problems only by ref, and code puts each problem's own text on the sheet,
//! so the model can't alter, add or drop one: every ref must appear exactly once, or the whole
//! answer is refused and nothing is stored. The worked example must be new (`materials::original`
//! against the problems) and no text may carry a placeholder name. The answer becomes one pending
//! `documents`/`create` draft (`kind: "worksheet"`) about the assignment.

use std::sync::LazyLock;

use async_trait::async_trait;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::ai::pseudo::leftover_label;
use hearth_core::{CoreError, CoreResult, assignments, students};
use serde::Deserialize;
use serde_json::{Value, json};

use super::common::cut;
use super::materials;
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::{Proposal, compact, required_text};
use crate::registry::parse;

pub struct Worksheet;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("worksheet").expect("worksheet is in FEATURES"));

/// The most problems one worksheet holds (the input schema's `maxItems`).
pub const MAX_ITEMS: usize = 40;
/// The longest title, course title and problem text a prompt carries (input schema `maxLength`).
const TITLE_MAX: usize = 200;
const ITEM_MAX: usize = 500;
/// The ref kind of an assignment's problems (feature-local, two letters; ADR-114's ref table).
const ITEM: &str = "it";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    /// One of the household's assignments, with problems Hearth wrote or the family typed.
    assignment_id: String,
}

#[derive(Deserialize)]
struct SheetOut {
    title: String,
    #[serde(default)]
    instructions: String,
    #[serde(default)]
    example: Option<Example>,
    sections: Vec<SectionOut>,
}

#[derive(Deserialize)]
struct Example {
    problem: String,
    solution: String,
}

#[derive(Deserialize)]
struct SectionOut {
    heading: String,
    items: Vec<String>,
}

/// What the gateway sends for a name word it can't give a label (one two people share).
const UNNAMED: &str = "[name]";

/// A text a child reads never carries a placeholder label left unrestored, or the "[name]" the
/// gateway sends for a shared name word.
fn no_label(field: &str, s: &str) -> CoreResult<()> {
    match leftover_label(s).or_else(|| s.contains(UNNAMED).then(|| UNNAMED.to_string())) {
        Some(l) => Err(CoreError::invalid(field, format!("The AI used a placeholder name ({l})"))),
        None => Ok(()),
    }
}

const ONCE: &str = "Every problem must appear once";

#[async_trait]
impl AiFeature for Worksheet {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        let actor = ctx.actor()?;
        let pool = ctx.pool();
        // Household-scoped: another household's assignment is NotFound before anything else is read.
        let a = assignments::get(pool, &actor.household_id, &req.assignment_id).await?;
        if a.row.template_key.is_some() || a.row.structure_node_id.is_some() {
            return Err(CoreError::invalid(
                "assignmentId",
                "This assignment comes from the book's pages; worksheets are for practice Hearth wrote or you typed",
            ));
        }
        if a.items.is_empty() {
            return Err(CoreError::invalid("assignmentId", "This assignment has no problems to put on a worksheet"));
        }
        if a.items.len() > MAX_ITEMS {
            return Err(CoreError::invalid("assignmentId", format!("Up to {MAX_ITEMS} problems fit on one worksheet")));
        }
        let student = students::get_in(pool, actor, &a.row.student_id).await?;
        let mut refs = Refs::default();
        let mut items = vec![];
        let mut kept = vec![];
        for (n, item) in a.items.iter().enumerate() {
            let r = refs.add(ITEM, &item.id);
            let label = item.label.trim();
            let text = match cut(label, ITEM_MAX) {
                t if t.is_empty() => format!("Problem {}", n + 1),
                t => t,
            };
            items.push(json!({ "ref": r, "text": text }));
            kept.push(json!({ "ref": r, "label": if label.is_empty() { text.clone() } else { label.to_string() } }));
        }
        let round = materials::round(ctx, self.key(), &a.row.id).await?;
        let title = cut(a.row.title.trim(), TITLE_MAX);
        let prompt = json!({
            "title": if title.is_empty() { "Practice".to_string() } else { title },
            "course": cut(a.course_title.trim(), TITLE_MAX),
            "level": materials::level(&student),
            "items": items,
            "round": round.to_string(),
        });
        let keep = json!({
            "assignmentId": a.row.id,
            "studentId": student.id,
            "courseId": a.row.course_id,
            "items": kept,
        });
        Ok(Context::new(prompt, DataClass::D1, vec![student.id.clone()], refs).with_keep(keep))
    }

    /// Every ref exactly once across the sections, each replaced by the problem's own text (from
    /// code, never the answer); a new worked example; no placeholder names. The assignment, the
    /// student and the course come from code.
    async fn drafts(&self, _ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let k = &c.keep;
        let answer: SheetOut = serde_json::from_value(out.clone())
            .map_err(|_| CoreError::invalid("sections", "The answer isn't a worksheet layout"))?;
        let title = cut(&required_text("title", &answer.title)?, 120);
        no_label("title", &title)?;
        let instructions = answer.instructions.trim().to_string();
        no_label("instructions", &instructions)?;

        let labels: Vec<(String, String)> = k["items"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|i| {
                (i["ref"].as_str().unwrap_or_default().to_string(), i["label"].as_str().unwrap_or_default().to_string())
            })
            .collect();
        let mut seen: Vec<String> = vec![];
        let mut sections = vec![];
        for (i, sec) in answer.sections.iter().enumerate() {
            let heading = required_text(&format!("sections[{i}].heading"), &sec.heading)?;
            no_label(&format!("sections[{i}].heading"), &heading)?;
            let mut items = vec![];
            for (j, r) in sec.items.iter().enumerate() {
                c.refs.id(ITEM, r, &format!("sections[{i}].items[{j}]"))?;
                let r = r.trim().to_string();
                if seen.contains(&r) {
                    return Err(CoreError::invalid("sections", ONCE));
                }
                let label = labels.iter().find(|(x, _)| *x == r).map(|(_, l)| l.clone()).unwrap_or_default();
                seen.push(r);
                items.push(label);
            }
            sections.push(json!({ "heading": heading, "items": items }));
        }
        if seen.len() != labels.len() {
            return Err(CoreError::invalid("sections", ONCE));
        }

        let example = match &answer.example {
            Some(e) => {
                let problem = required_text("example.problem", &e.problem)?;
                let solution = required_text("example.solution", &e.solution)?;
                no_label("example.problem", &problem)?;
                no_label("example.solution", &solution)?;
                let problems: Vec<String> = labels.iter().map(|(_, l)| l.clone()).collect();
                materials::original("example", &[problem.as_str()], &problems)?;
                json!({ "problem": problem, "solution": solution })
            }
            None => Value::Null,
        };
        let extra = compact(json!({
            "instructions": instructions,
            "example": example,
            "sections": sections,
            "assignmentId": k["assignmentId"],
            "studentIds": [k["studentId"]],
            "courseId": k["courseId"],
        }));
        let mut doc = Proposal::document("worksheet", &title, &instructions, extra);
        doc.target_id = k["assignmentId"].as_str().map(String::from);
        Ok(vec![doc])
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;
    use hearth_core::assignments::{AssignmentInput, ItemInput};
    use hearth_core::drafts;
    use hearth_core::drafts::{NewDraft, Source};

    use super::*;
    use crate::ai_features::testing::AiKit;

    const LABELS: [&str; 3] = [
        "Find 1/2 + 1/4.",
        "Find 2/3 - 1/3.",
        "Eli shares 3/4 of a pizza equally with 2 friends. How much does each get?",
    ];

    /// A 3-item assignment of Eli's with original problems typed by hand (no book link).
    async fn typed_assignment(a: &AiKit, labels: &[&str], template: Option<&str>, node: Option<&str>) -> String {
        assignments::create(
            &a.k.app.pool,
            &a.k.guardian,
            AssignmentInput {
                course_id: a.k.course.clone(),
                student_id: a.k.eli.clone(),
                title: "Fraction practice".into(),
                template_key: template.map(String::from),
                structure_node_id: node.map(String::from),
                answer_mode: Some("answer".into()),
                items: labels.iter().map(|l| ItemInput { label: l.to_string(), ..Default::default() }).collect(),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .row
        .id
    }

    fn sheet(sections: Value) -> MockReply {
        MockReply::Json(json!({ "title": "Sheet", "instructions": "Show your work.", "sections": sections }))
    }

    /// The template check: a worksheet lands in the guardian's drafts inbox as one document draft
    /// whose sections hold the assignment's own problems, each exactly once (code put them there
    /// from the refs); nothing changes until or after the guardian accepts it.
    #[tokio::test]
    async fn worksheet_lands_in_the_drafts_inbox() {
        let a = AiKit::new("worksheet").await;
        let id = typed_assignment(&a, &LABELS, None, None).await;
        let before = a.live_counts().await;
        let out = a.run(&a.k.guardian, "worksheet", json!({ "assignmentId": id })).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"]);
        let drafts = a.pending("worksheet").await;
        assert_eq!(drafts.len(), 1);
        assert_eq!(out["draftIds"], json!([drafts[0]["id"]]));
        let d = &drafts[0];
        assert_eq!((d["source"].as_str(), d["promptVersion"].as_str()), (Some("ai"), Some("worksheet@1")));
        assert_eq!((d["targetType"].as_str(), d["payload"]["op"].as_str()), (Some("documents"), Some("create")));
        assert_eq!(d["targetId"], json!(id));
        let data = &d["payload"]["data"];
        assert_eq!(
            (data["kind"].as_str(), data["title"].as_str()),
            (Some("worksheet"), Some("Fractions practice sheet"))
        );
        assert_eq!(data["instructions"], "Show your work.");
        assert_eq!(data["body"], "Show your work.");
        assert_eq!(data["example"], json!({ "problem": "1/5 + 2/5", "solution": "Same bottoms: add the tops. 3/5" }));
        assert_eq!(
            data["sections"],
            json!([
                { "heading": "Warm up", "items": [LABELS[0], LABELS[1]] },
                { "heading": "Word problems", "items": [LABELS[2]] },
            ])
        );
        assert_eq!((data["assignmentId"].clone(), data["studentIds"].clone()), (json!(id), json!([a.k.eli])));
        assert_eq!(data["courseId"], json!(a.k.course));
        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");

        // The model saw the problems under refs, the titles and the level; never an id or a name.
        let sent = a.sent();
        let items = assignments::get(&a.k.app.pool, &a.k.guardian.household_id, &id).await.unwrap().items;
        for never in [id.as_str(), items[0].id.as_str(), a.k.eli.as_str(), a.k.course.as_str(), "Eli"] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        for want in ["it1", "it3", "Find 2/3 - 1/3.", "Student A shares 3/4", "Fraction practice", "Math 5", "layout 1"]
        {
            assert!(sent.contains(want), "{want} not in {sent}");
        }

        // Accepting writes nothing.
        a.k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap();
        assert_eq!(a.live_counts().await, before);
    }

    /// A layout that leaves a problem out, repeats one, names one Hearth didn't give, copies a
    /// problem as the "new" example or uses a placeholder name stores nothing.
    #[tokio::test]
    async fn worksheet_refuses_missing_or_repeated_items() {
        let mut a = AiKit::new("worksheet").await;
        let id = typed_assignment(&a, &LABELS, None, None).await;
        let copied = MockReply::Json(json!({
            "title": "Sheet", "instructions": "", "example": { "problem": "find 1/2 + 1/4", "solution": "3/4" },
            "sections": [{ "heading": "All", "items": ["it1", "it2", "it3"] }],
        }));
        a.mock_with(|m| {
            m.on(
                "worksheet@1",
                [
                    sheet(json!([{ "heading": "A", "items": ["it1", "it2"] }])),
                    sheet(json!([{ "heading": "A", "items": ["it1", "it2"] }, { "heading": "B", "items": ["it3", "it1"] }])),
                    sheet(json!([{ "heading": "A", "items": ["it1", "it2", "it3", "it9"] }])),
                    copied,
                    sheet(json!([{ "heading": "Student B's problems", "items": ["it1", "it2", "it3"] }])),
                    sheet(json!([{ "heading": "[name]'s problems", "items": ["it1", "it2", "it3"] }])),
                ],
            )
        });
        let cases = [
            ("output.sections", "Every problem must appear once"),
            ("output.sections", "Every problem must appear once"),
            ("output.sections[0].items[3]", "isn't one of the records"),
            ("output.example[0].text", "word for word"),
            ("output.sections[0].heading", "placeholder name"),
            ("output.sections[0].heading", "[name]"),
        ];
        for (i, (field, words)) in cases.iter().enumerate() {
            let e = a.run(&a.k.guardian, "worksheet", json!({ "assignmentId": id })).await.unwrap_err();
            let msg = e.to_string();
            assert!(matches!(e, CoreError::Unavailable(_)), "case {i}: {e:?}");
            assert!(msg.contains(field) && msg.contains(words), "case {i}: {msg}");
            assert_eq!(a.count("ai_draft").await, 0, "case {i}: nothing stored");
        }
        assert_eq!(a.requests().len(), 6, "each refused answer was forgotten");
    }

    /// Work from a book's pages (a template key or a structure node) is refused before any model
    /// call, as is an assignment with no problems or too many; so is another household's.
    #[tokio::test]
    async fn worksheet_refuses_textbook_assignments() {
        let mut a = AiKit::new("worksheet").await;
        let book = typed_assignment(&a, &LABELS, Some("aops-section"), Some(&a.k.eli_node.clone())).await;
        let node_only = typed_assignment(&a, &LABELS, None, Some(&a.k.eli_node.clone())).await;
        let empty = typed_assignment(&a, &[], None, None).await;
        let many: Vec<String> = (1..=41).map(|i| format!("Find {i} + {i}.")).collect();
        let too_many = typed_assignment(&a, &many.iter().map(String::as_str).collect::<Vec<_>>(), None, None).await;
        for (id, words) in [
            (&book, "from the book's pages"),
            (&node_only, "from the book's pages"),
            (&empty, "no problems"),
            (&too_many, "Up to 40 problems"),
        ] {
            let e = a.run(&a.k.guardian, "worksheet", json!({ "assignmentId": id })).await.unwrap_err();
            assert!(
                matches!(&e, CoreError::Invalid { field, message } if field == "assignmentId" && message.contains(words)),
                "{e:?}"
            );
        }
        let e = a.run(&a.k.guardian, "worksheet", json!({ "assignmentId": book, "bookText": "…" })).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "payload"), "{e:?}");

        let mine = typed_assignment(&a, &LABELS, None, None).await;
        let b = a.other_household("worksheet").await;
        let e = a.run(&b, "worksheet", json!({ "assignmentId": mine })).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);

        // A co-teacher (an adult feature) may ask, and learns only that a draft waits in the inbox.
        let out = a.run(&a.k.coteacher, "worksheet", json!({ "assignmentId": mine })).await.unwrap();
        assert_eq!(out, json!({ "status": "pending", "where": crate::commands::proposals::INBOX, "count": 1 }));
    }

    /// The printable PDF: a pending worksheet doesn't print; once accepted it prints as
    /// `fractions-practice-sheet.pdf`; a draft that isn't a document never prints; an edited accept
    /// prints the guardian's version and says which symbols the PDF fonts can't show.
    #[tokio::test]
    async fn accepted_worksheet_prints() {
        use base64::Engine;
        let a = AiKit::new("worksheet").await;
        let id = typed_assignment(&a, &LABELS, None, None).await;
        let out = a.run(&a.k.guardian, "worksheet", json!({ "assignmentId": id })).await.unwrap();
        let draft = out["draftIds"][0].clone();
        let e = a.k.guardian("draft.pdf", json!({ "id": draft })).await.unwrap_err();
        assert!(
            matches!(&e, CoreError::Invalid { message, .. } if message.contains("Accept this draft first")),
            "{e:?}"
        );

        a.k.guardian("draft.accept", json!({ "id": draft })).await.unwrap();
        let p = a.k.guardian("draft.pdf", json!({ "id": draft })).await.unwrap();
        assert_eq!(
            (p["mime"].as_str(), p["fileName"].as_str()),
            (Some("application/pdf"), Some("fractions-practice-sheet.pdf"))
        );
        let bytes = base64::engine::general_purpose::STANDARD.decode(p["dataBase64"].as_str().unwrap()).unwrap();
        assert!(bytes.starts_with(b"%PDF"));
        assert_eq!(p["unprintable"], json!([]));
        // Students and co-teachers never print drafts.
        assert!(matches!(
            a.k.as_actor(&a.k.coteacher, "draft.pdf", json!({ "id": draft })).await,
            Err(CoreError::Forbidden(_))
        ));

        // An assignments draft (accepted without applying) has nothing to print.
        let other = drafts::create(
            &a.k.app.pool,
            &a.k.guardian.household_id,
            NewDraft {
                source: Source::Ai,
                feature_key: "practice_set".into(),
                plugin_id: None,
                target_type: "assignments".into(),
                target_id: None,
                payload: json!({ "op": "create", "data": { "title": "Practice" } }),
                provenance: None,
                mcp_app_id: None,
            },
        )
        .await
        .unwrap();
        drafts::claim(&a.k.app.pool, &a.k.guardian, &other, false).await.unwrap();
        let e = a.k.guardian("draft.pdf", json!({ "id": other })).await.unwrap_err();
        assert!(matches!(e, CoreError::Invalid { .. }), "{e:?}");

        // An edited accept prints the guardian's version (`keep_edit`).
        let second = typed_assignment(&a, &LABELS, None, None).await;
        let out = a.run(&a.k.guardian, "worksheet", json!({ "assignmentId": second })).await.unwrap();
        let draft = out["draftIds"][0].clone();
        let mut data = a.k.guardian("draft.get", json!({ "id": draft })).await.unwrap()["payload"]["data"].clone();
        data["title"] = json!("Our own sheet");
        data["sections"][0]["items"][0] = json!("Find \u{221A}16.");
        a.k.guardian("draft.accept", json!({ "id": draft, "data": data })).await.unwrap();
        let p = a.k.guardian("draft.pdf", json!({ "id": draft })).await.unwrap();
        assert_eq!(p["fileName"], "our-own-sheet.pdf");
        assert_eq!(p["unprintable"], json!(["\u{221A}"]));
    }
}
