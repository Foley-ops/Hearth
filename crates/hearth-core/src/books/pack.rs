//! `hearth-structure/1` packs: a textbook's structure, shareable because it carries no
//! content. The loader rejects any key that could hold book text, and exports never include
//! the guardian's answer key.

use serde_json::{Map, Value, json};

use super::structure::{NodeInput, Tree, insert, nodes, tree};
use super::textbooks;
use crate::auth::Actor;
use crate::db::Pool;
use crate::{CoreError, CoreResult, audit};

pub const FORMAT: &str = "hearth-structure/1";
pub const FORBIDDEN_KEYS: [&str; 5] = ["text", "problem_text", "content", "solution", "body"];

/// First forbidden key found anywhere in the document, with its JSON path.
pub fn find_forbidden(v: &Value, path: &str) -> Option<String> {
    match v {
        Value::Object(m) => m.iter().find_map(|(k, child)| {
            let p = format!("{path}.{k}");
            if FORBIDDEN_KEYS.contains(&k.to_ascii_lowercase().as_str()) { Some(p) } else { find_forbidden(child, &p) }
        }),
        Value::Array(a) => a.iter().enumerate().find_map(|(i, c)| find_forbidden(c, &format!("{path}[{i}]"))),
        _ => None,
    }
}

/// Validate a pack document (format and content-free).
pub fn validate(doc: &Value) -> CoreResult<()> {
    if doc.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err(CoreError::invalid("format", format!("Not a {FORMAT} pack")));
    }
    if let Some(p) = find_forbidden(doc, "$") {
        return Err(CoreError::invalid("pack", format!("Structure packs may not contain book text ({p})")));
    }
    if !doc.get("nodes").is_some_and(Value::is_array) {
        return Err(CoreError::invalid("nodes", "The pack has no nodes"));
    }
    Ok(())
}

fn str_field(n: &Value, k: &str) -> Option<String> {
    n.get(k).and_then(|v| match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(x) => Some(x.to_string()),
        _ => None,
    })
}

async fn import_nodes(pool: &Pool, textbook_id: &str, parent: Option<String>, list: &[Value]) -> CoreResult<usize> {
    let mut count = 0;
    for (i, n) in list.iter().enumerate() {
        let kind = str_field(n, "kind").ok_or_else(|| CoreError::invalid("nodes", "Every node needs a kind"))?;
        let created = insert(
            pool,
            &NodeInput {
                textbook_id: textbook_id.into(),
                parent_id: parent.clone(),
                kind,
                position: Some(i as i64 + 1),
                number: str_field(n, "number"),
                title: str_field(n, "title"),
                numbering: str_field(n, "numbering"),
                problem_count: n.get("problem_count").and_then(Value::as_i64),
                page_from: n.get("page_from").and_then(Value::as_i64),
                page_to: n.get("page_to").and_then(Value::as_i64),
                ..Default::default()
            },
        )
        .await?;
        count += 1;
        let mut kids: Vec<Value> = Vec::new();
        for key in ["children", "problem_sets", "page_ranges", "steps"] {
            if let Some(a) = n.get(key).and_then(Value::as_array) {
                kids.extend(a.iter().cloned());
            }
        }
        count += Box::pin(import_nodes(pool, textbook_id, Some(created.id), &kids)).await?;
    }
    Ok(count)
}

/// Replace a textbook's structure with the pack's. Returns the new tree.
pub async fn import(pool: &Pool, actor: &Actor, textbook_id: &str, doc: &Value) -> CoreResult<Vec<Tree>> {
    textbooks::get(pool, actor, textbook_id).await?;
    validate(doc)?;
    sqlx::query("DELETE FROM structure_node WHERE textbook_id=?").bind(textbook_id).execute(pool).await?;
    let list = doc["nodes"].as_array().cloned().unwrap_or_default();
    let n = import_nodes(pool, textbook_id, None, &list).await?;
    if let Some(review) = doc.get("review_status").and_then(Value::as_str) {
        sqlx::query("UPDATE textbook SET structure_pack_id=? WHERE id=?")
            .bind(format!("review:{review}"))
            .bind(textbook_id)
            .execute(pool)
            .await?;
    }
    audit::record(pool, Some(actor), "structure.importPack", textbook_id, json!({ "nodes": n })).await?;
    tree(pool, actor, textbook_id).await
}

fn export_tree(t: &Tree) -> Value {
    let mut m = Map::new();
    m.insert("kind".into(), json!(t.node.kind));
    for (k, v) in [("number", &t.node.number), ("title", &t.node.title), ("numbering", &t.node.numbering)] {
        if let Some(s) = v {
            m.insert(k.into(), json!(s));
        }
    }
    for (k, v) in
        [("problem_count", t.node.problem_count), ("page_from", t.node.page_from), ("page_to", t.node.page_to)]
    {
        if let Some(x) = v {
            m.insert(k.into(), json!(x));
        }
    }
    if !t.children.is_empty() {
        m.insert("children".into(), Value::Array(t.children.iter().map(export_tree).collect()));
    }
    Value::Object(m)
}

/// The textbook's structure as a pack (no answer keys, no progress).
pub async fn export(pool: &Pool, actor: &Actor, textbook_id: &str) -> CoreResult<Value> {
    let tb = textbooks::get(pool, actor, textbook_id).await?;
    let t = super::structure::build_tree(&nodes(pool, textbook_id).await?);
    Ok(json!({
        "format": FORMAT,
        "book": { "title": tb.book.title, "publisher": tb.book.publisher, "isbn": tb.book.isbn },
        "nodes": t.iter().map(export_tree).collect::<Vec<_>>(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::books::structure::tests::sample_textbook;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    fn sample() -> Value {
        json!({
            "format": "hearth-structure/1",
            "book": { "title": "Sample Math 5", "publisher": "Example Press", "isbn": null },
            "nodes": [
                { "kind": "chapter", "number": "1", "title": "Chapter title (optional)", "children": [
                    { "kind": "section", "number": "1.1", "problem_sets": [ { "kind": "problem_set", "numbering": "1.1.{n}", "problem_count": 8 } ] },
                    { "kind": "page_range", "page_from": 34, "page_to": 37 }
                ] }
            ]
        })
    }

    #[test]
    fn rejects_text_anywhere() {
        let mut bad = sample();
        bad["nodes"][0]["children"][0]["problem_sets"][0]["problem_text"] = json!("What is 3/4 of 12?");
        let err = validate(&bad).unwrap_err();
        assert!(err.to_string().contains("problem_text"));
        for key in ["text", "content", "solution", "body"] {
            let mut b = sample();
            b["nodes"][0][key] = json!("x");
            assert!(validate(&b).is_err(), "{key} must be rejected");
        }
        assert!(validate(&json!({ "format": "other", "nodes": [] })).is_err());
    }

    #[tokio::test]
    async fn import_export_round_trip_without_answer_keys() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let a = sample_textbook(&pool, &w).await;
        let b = sample_textbook(&pool, &w).await;
        let t = import(&pool, &w.actor, &a, &sample()).await.unwrap();
        assert_eq!(t[0].children[0].children[0].node.problem_count, Some(8));
        sqlx::query(
            "INSERT INTO answer_key (id,household_id,textbook_id,problem_label,answer) VALUES ('k1',?,?,'1.1.1','42')",
        )
        .bind(&w.actor.household_id)
        .bind(&a)
        .execute(&pool)
        .await
        .unwrap();
        let exported = export(&pool, &w.actor, &a).await.unwrap();
        assert!(!exported.to_string().contains("42"), "answer keys are never exported");
        validate(&exported).unwrap();
        import(&pool, &w.actor, &b, &exported).await.unwrap();
        let again = export(&pool, &w.actor, &b).await.unwrap();
        assert_eq!(exported["nodes"], again["nodes"]);
    }
}
