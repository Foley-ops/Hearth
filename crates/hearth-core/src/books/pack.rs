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
/// How far a shared structure has been checked. A household export can only claim the first two;
/// the others come from curated packs.
pub const REVIEW_STATUSES: [&str; 4] = ["unreviewed", "self_checked", "community_reviewed", "verified"];
/// Keys an answer key could travel under; never allowed in a pack.
const ANSWER_KEYS: [&str; 3] = ["answer", "answers", "answer_key"];

/// First forbidden key found anywhere in the document, with its JSON path.
pub fn find_forbidden(v: &Value, path: &str) -> Option<String> {
    match v {
        Value::Object(m) => m.iter().find_map(|(k, child)| {
            let p = format!("{path}.{k}");
            let k = k.to_ascii_lowercase();
            if FORBIDDEN_KEYS.contains(&k.as_str()) || ANSWER_KEYS.contains(&k.as_str()) {
                Some(p)
            } else {
                find_forbidden(child, &p)
            }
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
    if let Some(r) = doc.get("review_status")
        && !r.as_str().is_some_and(|r| REVIEW_STATUSES.contains(&r))
    {
        return Err(CoreError::invalid(
            "review_status",
            format!("review_status is one of {}", REVIEW_STATUSES.join(", ")),
        ));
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
    let review = doc.get("review_status").and_then(Value::as_str).unwrap_or("unreviewed");
    sqlx::query("UPDATE textbook SET structure_pack_id=? WHERE id=?")
        .bind(format!("review:{review}"))
        .bind(textbook_id)
        .execute(pool)
        .await?;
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

fn outline_tree(t: &Tree) -> Value {
    json!({
        "id": t.node.id,
        "kind": t.node.kind,
        "number": t.node.number,
        "title": t.node.title,
        "numbering": t.node.numbering,
        "problemCount": t.node.problem_count,
        "pageFrom": t.node.page_from,
        "pageTo": t.node.page_to,
        "children": t.children.iter().map(outline_tree).collect::<Vec<_>>(),
    })
}

/// A textbook's structure for a connected AI app (`hearth_get_textbook_structure`): chapters,
/// sections, page ranges and problem numbers with their ids, so the app can refer to them. An
/// allow-list: no progress status, never the answer key, and never book text (checked again before
/// it leaves).
pub async fn outline(pool: &Pool, actor: &Actor, textbook_id: &str) -> CoreResult<Value> {
    let tb = textbooks::get(pool, actor, textbook_id).await?;
    let t = tree(pool, actor, textbook_id).await?;
    let out = json!({
        "textbook": { "id": tb.row.id, "studentId": tb.row.student_id, "courseId": tb.row.course_id },
        "book": { "title": tb.book.title, "publisher": tb.book.publisher, "isbn": tb.book.isbn },
        "nodes": t.iter().map(outline_tree).collect::<Vec<_>>(),
    });
    if let Some(p) = find_forbidden(&out, "$") {
        return Err(CoreError::internal(format!("forbidden key {p} in a textbook outline")));
    }
    Ok(out)
}

/// The textbook's structure as a pack (no answer keys, no progress). A household can mark it
/// "unreviewed" (the default) or "self_checked" (checked against their own copy).
pub async fn export(pool: &Pool, actor: &Actor, textbook_id: &str, review_status: Option<&str>) -> CoreResult<Value> {
    let tb = textbooks::get(pool, actor, textbook_id).await?;
    let review = review_status.unwrap_or("unreviewed");
    if !["unreviewed", "self_checked"].contains(&review) {
        return Err(CoreError::invalid("reviewStatus", "Exports are unreviewed or self_checked"));
    }
    let t = super::structure::build_tree(&nodes(pool, textbook_id).await?);
    Ok(json!({
        "format": FORMAT,
        "review_status": review,
        "exported_at": crate::time::now_iso(),
        "made_with": format!("Hearth {}", env!("CARGO_PKG_VERSION")),
        "book": { "title": tb.book.title, "publisher": tb.book.publisher, "isbn": tb.book.isbn },
        "nodes": t.iter().map(export_tree).collect::<Vec<_>>(),
    }))
}

/// The pack as an `.hpack` content pack (provides "structure"), for sharing like any other pack.
pub fn to_hpack(doc: &Value, id_hint: &str) -> CoreResult<Vec<u8>> {
    validate(doc)?;
    let slug: String = id_hint
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let title = doc["book"]["title"].as_str().unwrap_or("Textbook");
    let manifest = json!({
        "id": format!("org.hearth.shared.structure.{}", if slug.is_empty() { "textbook" } else { &slug }),
        "version": "1.0.0",
        "kind": "content-pack",
        "title": format!("{title} (structure, {})", doc["review_status"].as_str().unwrap_or("unreviewed").replace('_', " ")),
        "provides": ["structure"],
        "license": "CC0-1.0",
        "files": { "structure": "structure.json" },
    });
    let m = serde_json::to_string_pretty(&manifest).map_err(CoreError::internal)?;
    let d = serde_json::to_string_pretty(doc).map_err(CoreError::internal)?;
    Ok(crate::plugins::build(&[("manifest.json", &m), ("structure.json", &d)]))
}

/// The structure document inside an `.hpack`.
pub fn from_hpack(bytes: &[u8]) -> CoreResult<Value> {
    use std::io::Read;
    let bad = || CoreError::invalid("pack", "Not a structure pack");
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|_| bad())?;
    let mut read = |n: &str| -> CoreResult<String> {
        let mut s = String::new();
        z.by_name(n).map_err(|_| bad())?.read_to_string(&mut s).map_err(|_| bad())?;
        Ok(s)
    };
    let manifest: Value = serde_json::from_str(&read("manifest.json")?).map_err(|_| bad())?;
    let file = manifest["files"]["structure"].as_str().ok_or_else(bad)?.to_string();
    if file.contains("..") {
        return Err(bad());
    }
    let doc: Value = serde_json::from_str(&read(&file)?).map_err(|_| bad())?;
    validate(&doc)?;
    Ok(doc)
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

    #[tokio::test]
    async fn shared_hpack_round_trip_keeps_review_status_and_never_answers() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let a = sample_textbook(&pool, &w).await;
        let b = sample_textbook(&pool, &w).await;
        import(&pool, &w.actor, &a, &sample()).await.unwrap();
        sqlx::query("INSERT INTO answer_key (id,household_id,textbook_id,problem_label,answer) VALUES ('k9',?,?,'1.1.2','x=17')")
            .bind(&w.actor.household_id)
            .bind(&a)
            .execute(&pool)
            .await
            .unwrap();
        assert!(export(&pool, &w.actor, &a, Some("verified")).await.is_err(), "a household cannot verify its own");
        let doc = export(&pool, &w.actor, &a, Some("self_checked")).await.unwrap();
        assert_eq!(doc["review_status"], "self_checked");
        let bytes = to_hpack(&doc, "Sample Math 5").unwrap();
        let raw = String::from_utf8_lossy(&bytes).to_string();
        assert!(!raw.contains("x=17") && !raw.contains("answer"), "answer keys are absent from the shared file");
        let back = from_hpack(&bytes).unwrap();
        assert_eq!(back["nodes"], doc["nodes"]);
        import(&pool, &w.actor, &b, &back).await.unwrap();
        let tb = crate::books::textbooks::get(&pool, &w.actor, &b).await.unwrap();
        assert_eq!(tb.row.structure_pack_id.as_deref(), Some("review:self_checked"));
        // The same file installs as a content pack too.
        let blobs =
            crate::blobs::BlobStore::new(&std::env::temp_dir().join(format!("hearth-sp-{}", crate::ids::new_id())));
        let v = crate::plugins::install(
            &pool,
            &blobs,
            &w.actor,
            &bytes,
            &crate::plugins::InstallOptions { allow_unsigned: true, ..Default::default() },
        )
        .await
        .unwrap();
        assert_eq!(v.provides, ["structure"]);
        // Answer keys smuggled into a pack are refused.
        let mut evil = doc.clone();
        evil["nodes"][0]["answers"] = json!(["17"]);
        assert!(validate(&evil).is_err());
        let mut odd = doc.clone();
        odd["review_status"] = json!("trust me");
        assert!(validate(&odd).is_err());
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
            "INSERT INTO answer_key (id,household_id,textbook_id,problem_label,answer) VALUES ('k1',?,?,'1.1.1','secret-answer-forty-two')",
        )
        .bind(&w.actor.household_id)
        .bind(&a)
        .execute(&pool)
        .await
        .unwrap();
        let exported = export(&pool, &w.actor, &a, None).await.unwrap();
        assert!(!exported.to_string().contains("secret-answer"), "answer keys are never exported");
        validate(&exported).unwrap();
        import(&pool, &w.actor, &b, &exported).await.unwrap();
        let again = export(&pool, &w.actor, &b, None).await.unwrap();
        assert_eq!(exported["nodes"], again["nodes"]);
    }

    #[tokio::test]
    async fn outline_is_structure_only() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let a = sample_textbook(&pool, &w).await;
        import(&pool, &w.actor, &a, &sample()).await.unwrap();
        sqlx::query(
            "INSERT INTO answer_key (id,household_id,textbook_id,problem_label,answer) VALUES ('k1',?,?,'1.1.1','secret-answer-forty-two')",
        )
        .bind(&w.actor.household_id)
        .bind(&a)
        .execute(&pool)
        .await
        .unwrap();
        let o = outline(&pool, &w.actor, &a).await.unwrap();
        assert_eq!(o["textbook"]["id"], json!(a));
        assert_eq!(o["nodes"][0]["children"][0]["children"][0]["problemCount"], json!(8));
        assert!(o["nodes"][0]["id"].is_string());
        let text = o.to_string();
        assert!(!text.contains("secret-answer"), "never the answer key");
        for key in ["\"status\"", "\"textbookId\"", "\"parentId\"", "\"position\""] {
            assert!(!text.contains(key), "{key} is not part of an outline");
        }
        assert!(find_forbidden(&o, "$").is_none());
    }
}
