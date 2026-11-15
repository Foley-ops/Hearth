//! Generating assignments from a template and a textbook's structure. Problems are referenced
//! by number or page; Hearth never stores their text.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Template, fill, get as get_template, step_json};
use crate::assignments::ItemInput;
use crate::auth::Actor;
use crate::books::structure::{Node, nodes};
use crate::books::textbooks;
use crate::db::Pool;
use crate::{CoreError, CoreResult};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Range {
    pub from: i64,
    pub to: i64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewRequest {
    pub textbook_id: String,
    pub node_ids: Vec<String>,
    pub template_key: String,
    /// Step ids to include; `None` uses each step's default.
    pub steps_enabled: Option<Vec<String>>,
    /// Problem numbers or pages; `None` uses each node's problem count (1..=count).
    pub range: Option<Range>,
    pub answer_mode: Option<String>,
    pub grading_mode: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub structure_node_id: String,
    pub title: String,
    pub steps: Vec<Value>,
    pub items: Vec<ItemInput>,
    pub range: Option<Range>,
    pub answer_mode: String,
    pub grading_mode: String,
    pub template_key: String,
}

fn check_range(r: Range) -> CoreResult<()> {
    if r.from < 1 || r.to < r.from {
        return Err(CoreError::invalid("range", "The range must start at 1 or more and end after it starts"));
    }
    if r.to - r.from >= 200 {
        return Err(CoreError::invalid("range", "That range is too long for one assignment"));
    }
    Ok(())
}

/// The node's own problem count (or that of its first problem set).
fn default_range(all: &[Node], node: &Node) -> Option<Range> {
    let count = node.problem_count.or_else(|| {
        all.iter()
            .find(|n| n.parent_id.as_deref() == Some(node.id.as_str()) && n.kind == "problem_set")
            .and_then(|n| n.problem_count)
    })?;
    (count > 0).then_some(Range { from: 1, to: count })
}

fn page_range(node: &Node) -> Option<Range> {
    match (node.page_from, node.page_to) {
        (Some(a), Some(b)) => Some(Range { from: a, to: b }),
        _ => None,
    }
}

pub fn draft_for(t: &Template, book_title: &str, all: &[Node], node: &Node, req: &PreviewRequest) -> CoreResult<Draft> {
    let answer_mode = req.answer_mode.clone().unwrap_or_else(|| t.default_answer_mode.clone());
    if !t.answer_modes.contains(&answer_mode) {
        return Err(CoreError::invalid("answerMode", "That answer mode doesn't fit this template"));
    }
    let grading_mode = req.grading_mode.clone().unwrap_or_else(|| t.default_grading_mode.clone());
    if !crate::assignments::GRADING_MODES.contains(&grading_mode.as_str()) {
        return Err(CoreError::invalid("gradingMode", "Unknown grading mode"));
    }
    let number = node.number.clone().unwrap_or_default();
    let range = match (&t.range, req.range) {
        (None, _) => None,
        (Some(_), Some(r)) => Some(r),
        (Some(def), None) if def.kind == "pages" => page_range(node),
        (Some(_), None) => default_range(all, node),
    };
    if let Some(r) = range {
        check_range(r)?;
    }
    let (from, to) = range.map(|r| (r.from.to_string(), r.to.to_string())).unwrap_or_default();
    let vars = [("node.number", number.as_str()), ("range.from", from.as_str()), ("range.to", to.as_str())];
    let enabled = |s: &super::Step| match &req.steps_enabled {
        Some(ids) => ids.contains(&s.id),
        None => s.default,
    };
    let steps: Vec<Value> = t
        .steps
        .iter()
        .filter(|s| enabled(s) || (s.generates_items && range.is_some()))
        .filter(|s| !s.generates_items || range.is_some())
        .map(|s| step_json(&s.id, &fill(&s.label, &vars)))
        .collect();
    let items: Vec<ItemInput> = match (&t.range, range) {
        (Some(def), Some(r)) if def.kind == "problem_numbers" => (r.from..=r.to)
            .map(|n| ItemInput {
                label: fill(&def.label_pattern, &[("node.number", &number), ("n", &n.to_string())]),
                answer_mode: Some(answer_mode.clone()),
                points: Some(1.0),
            })
            .collect(),
        (Some(def), Some(_)) => vec![ItemInput {
            label: fill(&def.label_pattern, &vars),
            answer_mode: Some(answer_mode.clone()),
            points: None,
        }],
        _ => vec![],
    };
    let title = match (&node.kind[..], &node.title) {
        ("chapter", Some(ch)) => format!("{book_title} · {ch}"),
        (_, Some(name)) if node.number.is_none() => format!("{book_title} · {name}"),
        _ => format!("{book_title} {number}").trim().to_string(),
    };
    Ok(Draft {
        structure_node_id: node.id.clone(),
        title,
        steps,
        items,
        range,
        answer_mode,
        grading_mode,
        template_key: t.key.clone(),
    })
}

/// Preview the assignments a template would generate for the chosen structure nodes.
pub async fn preview(pool: &Pool, actor: &Actor, req: &PreviewRequest) -> CoreResult<Vec<Draft>> {
    let tb = textbooks::get(pool, actor, &req.textbook_id).await?;
    let t = get_template(pool, &actor.household_id, &req.template_key).await?;
    if req.node_ids.is_empty() {
        return Err(CoreError::invalid("nodeIds", "Pick at least one part of the book"));
    }
    let all = nodes(pool, &req.textbook_id).await?;
    let mut out = Vec::new();
    for id in &req.node_ids {
        let node = all
            .iter()
            .find(|n| &n.id == id)
            .ok_or_else(|| CoreError::invalid("nodeIds", "That part isn't in this book"))?;
        out.push(draft_for(&t, &tb.book.title, &all, node, req)?);
    }
    Ok(out)
}

/// Draft as JSON for responses.
pub fn draft_json(d: &Draft) -> Value {
    json!(d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::books::structure::{NodeInput, QuickEntry, quick_entry, tests::sample_textbook, upsert};
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    #[tokio::test]
    async fn problem_numbers_and_pages() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let tb = sample_textbook(&pool, &w).await;
        let tree = quick_entry(
            &pool,
            &w.actor,
            QuickEntry {
                textbook_id: tb.clone(),
                chapters: 4,
                sections_per_chapter: vec![3],
                exercises_per_section: vec![9],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let sec43 = tree[3].children[2].node.clone();
        assert_eq!(sec43.number.as_deref(), Some("4.3"));
        let req = PreviewRequest {
            textbook_id: tb.clone(),
            node_ids: vec![sec43.id.clone()],
            template_key: "aops-section".into(),
            range: Some(Range { from: 1, to: 6 }),
            ..Default::default()
        };
        let d = &preview(&pool, &w.actor, &req).await.unwrap()[0];
        let labels: Vec<_> = d.items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, vec!["4.3.1", "4.3.2", "4.3.3", "4.3.4", "4.3.5", "4.3.6"]);
        assert_eq!(d.title, "Sample Math 5 4.3");
        assert_eq!(d.steps[1]["label"], "Read section 4.3");
        assert_eq!(d.steps[3]["label"], "Exercises 4.3.1 to 4.3.6");
        assert_eq!((d.answer_mode.as_str(), d.grading_mode.as_str()), ("answer_photo", "auto"));
        // Default range comes from the section's problem set.
        let dflt = preview(&pool, &w.actor, &PreviewRequest { range: None, ..req.clone() }).await.unwrap();
        assert_eq!(dflt[0].items.len(), 9);
        // Turning a step off leaves it out.
        let fewer = preview(
            &pool,
            &w.actor,
            &PreviewRequest { steps_enabled: Some(vec!["read".into(), "exercises".into()]), ..req.clone() },
        )
        .await
        .unwrap();
        assert_eq!(fewer[0].steps.len(), 2);
        // Invalid ranges are rejected.
        for bad in [Range { from: 0, to: 3 }, Range { from: 5, to: 2 }] {
            assert!(matches!(
                preview(&pool, &w.actor, &PreviewRequest { range: Some(bad), ..req.clone() }).await,
                Err(CoreError::Invalid { .. })
            ));
        }
        assert!(
            preview(&pool, &w.actor, &PreviewRequest { answer_mode: Some("audio".into()), ..req.clone() })
                .await
                .is_err()
        );
        // Page ranges.
        let ch1 = tree[0].node.clone();
        let pages = upsert(
            &pool,
            &w.actor,
            NodeInput {
                textbook_id: tb.clone(),
                parent_id: Some(ch1.id.clone()),
                kind: "page_range".into(),
                page_from: Some(34),
                page_to: Some(37),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let ba = preview(
            &pool,
            &w.actor,
            &PreviewRequest {
                textbook_id: tb.clone(),
                node_ids: vec![pages.id],
                template_key: "beast-academy-lesson".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(ba[0].items.len(), 1);
        assert_eq!(ba[0].items[0].label, "pp. 34–37");
        assert_eq!(ba[0].steps[1]["label"], "Practice pages 34–37");
        assert_eq!(ba[0].answer_mode, "photo");
    }
}
