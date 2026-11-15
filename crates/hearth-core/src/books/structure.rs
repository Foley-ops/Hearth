//! A textbook's structure tree: chapters, sections, problem sets, page ranges and lesson steps.
//! Structure only; Hearth never stores a book's text or problems.

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::textbooks;
use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::{CoreError, CoreResult, audit};

pub const KINDS: [&str; 6] = ["part", "chapter", "section", "problem_set", "page_range", "lesson_step"];
pub const STATUSES: [&str; 3] = ["todo", "in_progress", "done"];

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub id: String,
    pub textbook_id: String,
    pub parent_id: Option<String>,
    pub kind: String,
    pub position: i64,
    pub number: Option<String>,
    pub title: Option<String>,
    pub numbering: Option<String>,
    pub problem_count: Option<i64>,
    pub page_from: Option<i64>,
    pub page_to: Option<i64>,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Tree {
    #[serde(flatten)]
    pub node: Node,
    pub children: Vec<Tree>,
}

pub async fn nodes(pool: &Pool, textbook_id: &str) -> CoreResult<Vec<Node>> {
    Ok(sqlx::query_as("SELECT * FROM structure_node WHERE textbook_id=? ORDER BY position, rowid")
        .bind(textbook_id)
        .fetch_all(pool)
        .await?)
}

pub fn build_tree(all: &[Node]) -> Vec<Tree> {
    fn kids(all: &[Node], parent: Option<&str>) -> Vec<Tree> {
        all.iter()
            .filter(|n| n.parent_id.as_deref() == parent)
            .map(|n| Tree { node: n.clone(), children: kids(all, Some(&n.id)) })
            .collect()
    }
    kids(all, None)
}

pub async fn tree(pool: &Pool, actor: &Actor, textbook_id: &str) -> CoreResult<Vec<Tree>> {
    textbooks::get(pool, actor, textbook_id).await?;
    Ok(build_tree(&nodes(pool, textbook_id).await?))
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeInput {
    pub id: Option<String>,
    pub textbook_id: String,
    pub parent_id: Option<String>,
    pub kind: String,
    pub position: Option<i64>,
    pub number: Option<String>,
    pub title: Option<String>,
    pub numbering: Option<String>,
    pub problem_count: Option<i64>,
    pub page_from: Option<i64>,
    pub page_to: Option<i64>,
    pub status: Option<String>,
}

fn validate(n: &NodeInput) -> CoreResult<()> {
    if !KINDS.contains(&n.kind.as_str()) {
        return Err(CoreError::invalid("kind", "Unknown structure kind"));
    }
    if n.status.as_deref().is_some_and(|s| !STATUSES.contains(&s)) {
        return Err(CoreError::invalid("status", "Unknown status"));
    }
    if n.problem_count.is_some_and(|c| !(0..=1000).contains(&c)) {
        return Err(CoreError::invalid("problemCount", "Problem count is 0 to 1000"));
    }
    if let (Some(a), Some(b)) = (n.page_from, n.page_to)
        && b < a
    {
        return Err(CoreError::invalid("pageTo", "The last page comes after the first"));
    }
    Ok(())
}

/// Insert without access checks (callers check the textbook).
pub async fn insert(pool: &Pool, n: &NodeInput) -> CoreResult<Node> {
    validate(n)?;
    let id = n.id.clone().unwrap_or_else(new_id);
    let pos =
        match n.position {
            Some(p) => p,
            None => sqlx::query_scalar(
                "SELECT COALESCE(MAX(position), 0) + 1 FROM structure_node WHERE textbook_id=?1 AND parent_id IS NOT DISTINCT FROM ?2",
            )
            .bind(&n.textbook_id)
            .bind(&n.parent_id)
            .fetch_one(pool)
            .await?,
        };
    sqlx::query(
        "INSERT INTO structure_node (id,textbook_id,parent_id,kind,position,number,title,numbering,problem_count,page_from,page_to,status)
         VALUES (?,?,?,?,?,?,?,?,?,?,?,?)",
    )
    .bind(&id)
    .bind(&n.textbook_id)
    .bind(&n.parent_id)
    .bind(&n.kind)
    .bind(pos)
    .bind(&n.number)
    .bind(&n.title)
    .bind(&n.numbering)
    .bind(n.problem_count)
    .bind(n.page_from)
    .bind(n.page_to)
    .bind(n.status.as_deref().unwrap_or("todo"))
    .execute(pool)
    .await?;
    Ok(sqlx::query_as("SELECT * FROM structure_node WHERE id=?").bind(&id).fetch_one(pool).await?)
}

pub async fn get_node(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<Node> {
    let n: Node = sqlx::query_as("SELECT * FROM structure_node WHERE id=?")
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("structure node"))?;
    textbooks::get(pool, actor, &n.textbook_id).await?;
    Ok(n)
}

/// Create (no `id`, or an unknown one) or update a node.
pub async fn upsert(pool: &Pool, actor: &Actor, n: NodeInput) -> CoreResult<Node> {
    textbooks::get(pool, actor, &n.textbook_id).await?;
    validate(&n)?;
    if let Some(p) = &n.parent_id {
        let parent = get_node(pool, actor, p).await?;
        if parent.textbook_id != n.textbook_id {
            return Err(CoreError::invalid("parentId", "Parent belongs to another book"));
        }
    }
    let existing = match &n.id {
        Some(id) => {
            sqlx::query_as::<_, Node>("SELECT * FROM structure_node WHERE id=? AND textbook_id=?")
                .bind(id)
                .bind(&n.textbook_id)
                .fetch_optional(pool)
                .await?
        }
        None => None,
    };
    let node = match existing {
        None => insert(pool, &n).await?,
        Some(cur) => {
            sqlx::query(
                "UPDATE structure_node SET parent_id=?, kind=?, position=?, number=?, title=?, numbering=?, problem_count=?, page_from=?, page_to=?, status=? WHERE id=?",
            )
            .bind(&n.parent_id)
            .bind(&n.kind)
            .bind(n.position.unwrap_or(cur.position))
            .bind(&n.number)
            .bind(&n.title)
            .bind(&n.numbering)
            .bind(n.problem_count)
            .bind(n.page_from)
            .bind(n.page_to)
            .bind(n.status.as_deref().unwrap_or(&cur.status))
            .bind(&cur.id)
            .execute(pool)
            .await?;
            let node: Node =
                sqlx::query_as("SELECT * FROM structure_node WHERE id=?").bind(&cur.id).fetch_one(pool).await?;
            // An edit that changes the status counts like `set_status` (history and the event).
            status_changed(pool, actor, &cur, &node.status).await?;
            node
        }
    };
    audit::record(pool, Some(actor), "structure.upsertNode", &node.id, json!({})).await?;
    Ok(node)
}

pub async fn delete(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<()> {
    get_node(pool, actor, id).await?;
    sqlx::query("DELETE FROM structure_node WHERE id=?").bind(id).execute(pool).await?;
    audit::record(pool, Some(actor), "structure.deleteNode", id, json!({})).await
}

pub async fn set_status(pool: &Pool, actor: &Actor, id: &str, status: &str) -> CoreResult<Node> {
    if !STATUSES.contains(&status) {
        return Err(CoreError::invalid("status", "Unknown status"));
    }
    let before = get_node(pool, actor, id).await?;
    sqlx::query("UPDATE structure_node SET status=? WHERE id=?").bind(status).bind(id).execute(pool).await?;
    status_changed(pool, actor, &before, status).await?;
    get_node(pool, actor, id).await
}

/// After a node's status changed from `before.status` to `status`: keep its history, and tell
/// plugins when a section is done.
async fn status_changed(pool: &Pool, actor: &Actor, before: &Node, status: &str) -> CoreResult<()> {
    if before.status == status {
        return Ok(());
    }
    record_event(pool, &before.id, status).await?;
    if status == "done" {
        let student: Option<String> = sqlx::query_scalar("SELECT student_id FROM textbook WHERE id=?")
            .bind(&before.textbook_id)
            .fetch_optional(pool)
            .await?;
        let ev = json!({ "textbook_id": before.textbook_id, "node_id": before.id, "student_id": student });
        crate::plugins::events::emit(pool, &actor.household_id, "textbook.section_done", ev).await;
    }
    Ok(())
}

/// Record that a section moved to `status` (PROGRESS_ANALYTICS §2), for the textbook's student.
pub async fn record_event(pool: &Pool, node_id: &str, status: &str) -> CoreResult<()> {
    sqlx::query(
        "INSERT INTO structure_event (id, node_id, student_id, kind, at)
         SELECT ?, n.id, t.student_id, ?, ? FROM structure_node n JOIN textbook t ON t.id = n.textbook_id WHERE n.id = ?",
    )
    .bind(crate::ids::new_id())
    .bind(status)
    .bind(crate::time::now_iso())
    .bind(node_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// "A few minutes" structure entry for a book the guardian owns.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickEntry {
    pub textbook_id: String,
    pub chapters: u32,
    /// Optional chapter titles, in order (blanks allowed).
    #[serde(default)]
    pub chapter_titles: Vec<String>,
    /// Sections in each chapter (the last value repeats for later chapters; empty = none).
    #[serde(default)]
    pub sections_per_chapter: Vec<u32>,
    /// Exercises in each section across the whole book, in order (last value repeats).
    #[serde(default)]
    pub exercises_per_section: Vec<u32>,
    /// Problem sets that close every chapter, e.g. "Review Problems", "Challenge Problems".
    #[serde(default)]
    pub chapter_end_sets: Vec<String>,
    /// Remove the existing structure first.
    #[serde(default)]
    pub replace: bool,
}

fn nth_or_last(v: &[u32], i: usize) -> u32 {
    v.get(i).or(v.last()).copied().unwrap_or(0)
}

pub async fn quick_entry(pool: &Pool, actor: &Actor, q: QuickEntry) -> CoreResult<Vec<Tree>> {
    textbooks::get(pool, actor, &q.textbook_id).await?;
    if q.chapters == 0 || q.chapters > 200 {
        return Err(CoreError::invalid("chapters", "Chapters must be 1 to 200"));
    }
    if q.replace {
        sqlx::query("DELETE FROM structure_node WHERE textbook_id=?").bind(&q.textbook_id).execute(pool).await?;
    }
    let base = |kind: &str, parent: Option<String>, pos: i64| NodeInput {
        textbook_id: q.textbook_id.clone(),
        parent_id: parent,
        kind: kind.into(),
        position: Some(pos),
        ..Default::default()
    };
    let mut section_index = 0usize;
    for c in 1..=q.chapters {
        let title = q.chapter_titles.get(c as usize - 1).map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
        let ch =
            insert(pool, &NodeInput { number: Some(c.to_string()), title, ..base("chapter", None, c as i64) }).await?;
        let sections = nth_or_last(&q.sections_per_chapter, c as usize - 1);
        for s in 1..=sections {
            let number = format!("{c}.{s}");
            let sec = insert(
                pool,
                &NodeInput { number: Some(number.clone()), ..base("section", Some(ch.id.clone()), s as i64) },
            )
            .await?;
            let ex = nth_or_last(&q.exercises_per_section, section_index);
            section_index += 1;
            if ex > 0 {
                insert(
                    pool,
                    &NodeInput {
                        title: Some("Exercises".into()),
                        numbering: Some(format!("{number}.{{n}}")),
                        problem_count: Some(ex as i64),
                        ..base("problem_set", Some(sec.id.clone()), 1)
                    },
                )
                .await?;
            }
        }
        for (i, set) in q.chapter_end_sets.iter().filter(|s| !s.trim().is_empty()).enumerate() {
            insert(
                pool,
                &NodeInput {
                    title: Some(set.trim().to_string()),
                    ..base("problem_set", Some(ch.id.clone()), (sections + 1 + i as u32) as i64)
                },
            )
            .await?;
        }
    }
    audit::record(pool, Some(actor), "structure.quickEntry", &q.textbook_id, json!({ "chapters": q.chapters })).await?;
    tree(pool, actor, &q.textbook_id).await
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::books::BookInput;
    use crate::books::textbooks::{TextbookInput, add};
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::{Week, week};

    pub async fn sample_textbook(pool: &Pool, w: &Week) -> String {
        add(
            pool,
            &w.actor,
            TextbookInput {
                book: Some(BookInput { title: "Sample Math 5".into(), kind: "textbook".into(), ..Default::default() }),
                student_id: w.eli.clone(),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .row
        .id
    }

    #[tokio::test]
    async fn quick_entry_builds_the_expected_tree() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let tb = sample_textbook(&pool, &w).await;
        let q = QuickEntry {
            textbook_id: tb.clone(),
            chapters: 2,
            chapter_titles: vec!["Ratios".into(), "".into()],
            sections_per_chapter: vec![3, 2],
            exercises_per_section: vec![6, 8, 10],
            chapter_end_sets: vec!["Review Problems".into(), "Challenge Problems".into()],
            replace: false,
        };
        let t = quick_entry(&pool, &w.actor, q).await.unwrap();
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].node.title.as_deref(), Some("Ratios"));
        assert_eq!(t[1].node.title, None);
        let ch1: Vec<_> =
            t[0].children.iter().map(|c| (c.node.kind.as_str(), c.node.number.clone(), c.node.title.clone())).collect();
        assert_eq!(
            ch1,
            vec![
                ("section", Some("1.1".into()), None),
                ("section", Some("1.2".into()), None),
                ("section", Some("1.3".into()), None),
                ("problem_set", None, Some("Review Problems".into())),
                ("problem_set", None, Some("Challenge Problems".into())),
            ]
        );
        let ex = &t[0].children[1].children[0].node;
        assert_eq!((ex.numbering.as_deref(), ex.problem_count), (Some("1.2.{n}"), Some(8)));
        // The last exercise count repeats for later sections.
        assert_eq!(t[1].children[1].children[0].node.problem_count, Some(10));
        assert_eq!(nodes(&pool, &tb).await.unwrap().len(), 2 + 5 + 5 + 4);
        // Editing and deleting nodes.
        let sec = t[0].children[0].node.clone();
        let mut input = NodeInput {
            id: Some(sec.id.clone()),
            textbook_id: tb.clone(),
            parent_id: sec.parent_id.clone(),
            kind: "section".into(),
            number: sec.number.clone(),
            ..Default::default()
        };
        input.title = Some("Ratio tables".into());
        assert_eq!(upsert(&pool, &w.actor, input).await.unwrap().title.as_deref(), Some("Ratio tables"));
        delete(&pool, &w.actor, &t[1].node.id).await.unwrap();
        assert_eq!(tree(&pool, &w.actor, &tb).await.unwrap().len(), 1);
    }

    /// S262: a section's status changes are recorded with the textbook's student.
    #[tokio::test]
    async fn section_status_changes_are_recorded() {
        let pool = crate::db::open_in_memory().await.unwrap();
        let fx = crate::submissions::tests::fixture(&pool, "parent").await;
        let node = fx.assignment.row.structure_node_id.clone().unwrap();
        for s in ["in_progress", "in_progress", "done", "todo"] {
            set_status(&pool, &fx.w.actor, &node, s).await.unwrap();
        }
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT student_id, kind FROM structure_event WHERE node_id=? ORDER BY at, rowid")
                .bind(&node)
                .fetch_all(&pool)
                .await
                .unwrap();
        let kinds: Vec<&str> = rows.iter().map(|(_, k)| k.as_str()).collect();
        assert_eq!(kinds, ["in_progress", "done", "todo"]);
        assert!(rows.iter().all(|(s, _)| *s == fx.w.eli));
        // Editing the node with a new status counts the same way; an edit that keeps it adds nothing.
        let cur = get_node(&pool, &fx.w.actor, &node).await.unwrap();
        let edit = |status: &str| NodeInput {
            id: Some(cur.id.clone()),
            textbook_id: cur.textbook_id.clone(),
            parent_id: cur.parent_id.clone(),
            kind: cur.kind.clone(),
            number: cur.number.clone(),
            title: cur.title.clone(),
            status: Some(status.into()),
            ..Default::default()
        };
        upsert(&pool, &fx.w.actor, edit("done")).await.unwrap();
        upsert(&pool, &fx.w.actor, edit("done")).await.unwrap();
        let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM structure_event WHERE node_id=? AND kind='done'")
            .bind(&node)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(n, 2);
    }
}
