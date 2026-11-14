//! S343 · Table-of-contents to structure (`toc_to_structure`, D1, vision tier, needs images, adult,
//! cacheable): "Draft the structure from photos (AI)" on the structure page of a textbook that has
//! no structure yet. The model reads 1 to 4 photos of the book's contents page and lists its
//! entries; Hearth turns them into a structure pack for the guardian to accept.
//!
//! The model sees the photos and the book's title and publisher (D1, through a data fence). Never
//! a student (the textbook's student is not read into the prompt), an id, the answer key or any
//! other record. The photos travel inside the `ai.run` input as base64, are checked
//! (`images::from_base64`), sent and forgotten: they never become an attachment or a blob, and the
//! cache keys on their hashes and keeps only the extracted entries (ADR-142).
//!
//! The answer is a flat list with levels (no recursive schema). Code builds the tree (the first
//! entry is top level, a level rises by at most one, a problem set has no parts, each entry has a
//! number or a title, and a title of more than 20 words is book text, not a title), computes every
//! page range from the start pages the model read, and checks the result with the structure-pack
//! no-content check (`pack::validate`, `pack::find_forbidden`). The draft is one pending
//! `structure`/`import` draft; accepting it imports the pack through `structure.importPack` with
//! `onlyIfEmpty`, so it never replaces a structure the guardian built meanwhile.

use std::sync::LazyLock;

use async_trait::async_trait;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::books::{pack, structure, textbooks};
use hearth_core::{CoreError, CoreResult};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::common::cut;
use super::images;
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::Proposal;
use crate::registry::parse;

pub struct TocToStructure;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("toc_to_structure").expect("toc_to_structure is in FEATURES"));

/// The most photos of a contents page one run reads.
pub const MAX_PHOTOS: usize = 4;
/// A "title" longer than this is text copied from the book, not a title (the output schema's
/// pattern says the same; this is the backstop).
pub const MAX_TITLE_WORDS: usize = 20;
/// Set in `meta.warnings` when the start pages go backwards: ranges are left out ("Check pages").
pub const PAGES_OUT_OF_ORDER: &str = "pages_out_of_order";
/// The structure kinds a contents page lists, in the order the summary counts them.
const KINDS: [&str; 4] = ["part", "chapter", "section", "problem_set"];
/// The longest title and publisher sent (the input schema's `maxLength`).
const TITLE_MAX: usize = 300;
const PUBLISHER_MAX: usize = 200;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    /// One of the household's textbooks, with no structure yet.
    textbook_id: String,
    /// 1 to 4 photos of its contents page, base64 (JPEG, PNG or WebP). Never stored.
    photos: Vec<String>,
}

/// One entry of the contents page as the model listed it, checked.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub level: u64,
    pub kind: &'static str,
    pub number: Option<String>,
    pub title: Option<String>,
    pub page: Option<i64>,
}

fn text_field(e: &Value, k: &str) -> Option<String> {
    e[k].as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from)
}

/// The model's entries, each checked on its own (Invalid names `entries[i].…`).
pub fn entries(out: &Value) -> CoreResult<Vec<Entry>> {
    let list = out["entries"]
        .as_array()
        .filter(|l| !l.is_empty())
        .ok_or_else(|| CoreError::invalid("entries", "The answer lists no entries"))?;
    let mut v = Vec::with_capacity(list.len());
    for (i, e) in list.iter().enumerate() {
        let field = |k: &str| format!("entries[{i}].{k}");
        let level = e["level"]
            .as_u64()
            .filter(|l| (1..=3).contains(l))
            .ok_or_else(|| CoreError::invalid(field("level"), "A level is 1 to 3"))?;
        let kind = KINDS
            .iter()
            .find(|k| e["kind"].as_str() == Some(**k))
            .copied()
            .ok_or_else(|| CoreError::invalid(field("kind"), "Not a part, chapter, section or problem set"))?;
        let number = text_field(e, "number");
        let title = text_field(e, "title");
        if number.is_none() && title.is_none() {
            return Err(CoreError::invalid(field("title"), "Each entry needs a number or a title"));
        }
        if title.as_deref().is_some_and(|t| t.split_whitespace().count() > MAX_TITLE_WORDS) {
            return Err(CoreError::invalid(field("title"), "That looks like text from the book, not a title"));
        }
        let page = match &e["page"] {
            Value::Null => None,
            p => Some(
                p.as_i64()
                    .filter(|p| (1..=5000).contains(p))
                    .ok_or_else(|| CoreError::invalid(field("page"), "A page is 1 to 5000"))?,
            ),
        };
        v.push(Entry { level, kind, number, title, page });
    }
    Ok(v)
}

/// The list makes a tree: it starts at level 1, a level rises by at most one, and a problem set
/// has nothing inside it.
pub fn check_tree(entries: &[Entry]) -> CoreResult<()> {
    let mut prev: Option<&Entry> = None;
    for (i, e) in entries.iter().enumerate() {
        let ok = match prev {
            None => e.level == 1,
            Some(p) => e.level <= p.level || (e.level == p.level + 1 && p.kind != "problem_set"),
        };
        if !ok {
            let why = match prev {
                None => "The first entry is a top-level entry",
                Some(p) if p.kind == "problem_set" && e.level > p.level => "A problem set has no parts",
                Some(_) => "An entry goes at most one level deeper than the one before it",
            };
            return Err(CoreError::invalid(format!("entries[{i}].level"), why));
        }
        prev = Some(e);
    }
    Ok(())
}

/// Each entry's last page, computed in code from the start pages: one before the start of the
/// next entry at the same or a higher level (when it starts later), otherwise unknown. When start
/// pages go backwards in document order no range is trusted: every last page is `None` and the
/// second value is true.
pub fn page_ends(entries: &[Entry]) -> (Vec<Option<i64>>, bool) {
    let pages: Vec<i64> = entries.iter().filter_map(|e| e.page).collect();
    if pages.windows(2).any(|w| w[1] < w[0]) {
        return (vec![None; entries.len()], true);
    }
    let ends = entries
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let from = e.page?;
            let next = entries[i + 1..].iter().find(|n| n.level <= e.level && n.page.is_some())?.page?;
            (next > from).then_some(next - 1)
        })
        .collect();
    (ends, false)
}

/// The checked list as pack nodes (`hearth-structure/1`), nested by level.
fn nodes(entries: &[Entry], ends: &[Option<i64>], i: &mut usize, level: u64) -> Vec<Value> {
    let mut out = vec![];
    while *i < entries.len() && entries[*i].level == level {
        let e = &entries[*i];
        let mut m = Map::new();
        m.insert("kind".into(), json!(e.kind));
        if let Some(n) = &e.number {
            m.insert("number".into(), json!(n));
        }
        if let Some(t) = &e.title {
            m.insert("title".into(), json!(t));
        }
        if let Some(p) = e.page {
            m.insert("page_from".into(), json!(p));
        }
        if let Some(p) = ends[*i] {
            m.insert("page_to".into(), json!(p));
        }
        *i += 1;
        if *i < entries.len() && entries[*i].level > level {
            m.insert("children".into(), Value::Array(nodes(entries, ends, i, level + 1)));
        }
        out.push(Value::Object(m));
    }
    out
}

/// "2 chapters, 4 sections, 1 problem set", from code's counts.
fn counted(counts: &Map<String, Value>) -> String {
    KINDS
        .iter()
        .filter_map(|k| {
            let n = counts[*k].as_u64().unwrap_or(0);
            let word = k.replace('_', " ");
            (n > 0).then(|| format!("{n} {word}{}", if n == 1 { "" } else { "s" }))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[async_trait]
impl AiFeature for TocToStructure {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        let actor = ctx.actor()?;
        let pool = ctx.pool();
        // Household-scoped: another household's textbook is NotFound before anything is read.
        let tb = textbooks::get(pool, actor, &req.textbook_id).await?;
        // Importing replaces every node, so Hearth drafts a structure only for a book without one,
        // before any photo is read or sent (accepting checks again: `onlyIfEmpty`).
        if !structure::nodes(pool, &tb.row.id).await?.is_empty() {
            return Err(CoreError::invalid(
                "textbookId",
                "This textbook already has a structure. Hearth drafts one only for a textbook without one.",
            ));
        }
        if req.photos.is_empty() || req.photos.len() > MAX_PHOTOS {
            return Err(CoreError::invalid("photos", "Add 1 to 4 photos of the contents page"));
        }
        let photos = req
            .photos
            .iter()
            .enumerate()
            .map(|(i, p)| images::from_base64(p, &format!("photos[{i}]")))
            .collect::<CoreResult<Vec<_>>>()?;

        let title = cut(tb.book.title.trim(), TITLE_MAX);
        let publisher = tb
            .book
            .publisher
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map_or_else(|| "unknown publisher".to_string(), |p| cut(p, PUBLISHER_MAX));
        let prompt = json!({ "title": title, "publisher": publisher });
        let keep = json!({
            "textbookId": tb.row.id,
            "book": { "title": tb.book.title, "publisher": tb.book.publisher, "isbn": tb.book.isbn },
        });
        // Book metadata only: no student is part of this prompt.
        Ok(Context::new(prompt, DataClass::D1, vec![], Refs::default()).with_keep(keep).with_images(photos))
    }

    /// The entries → one structure pack, built and checked in code (tree, page ranges, no
    /// content), as one `structure`/`import` draft for the textbook.
    async fn drafts(&self, _ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let list = entries(out)?;
        check_tree(&list)?;
        let (ends, out_of_order) = page_ends(&list);
        let doc = json!({
            "format": pack::FORMAT,
            "review_status": "unreviewed",
            "book": c.keep["book"],
            "nodes": nodes(&list, &ends, &mut 0, 1),
        });
        let textbook_id = c.keep["textbookId"].as_str().unwrap_or_default().to_string();
        let data = json!({ "textbookId": textbook_id, "pack": doc, "onlyIfEmpty": true });
        // The schema and the checks above make these impossible; failing them is a Hearth bug, and
        // nothing is stored.
        pack::validate(&data["pack"])
            .map_err(|e| CoreError::Internal(format!("toc_to_structure built a pack that fails its check: {e}")))?;
        if let Some(p) = pack::find_forbidden(&data, "$") {
            return Err(CoreError::Internal(format!("toc_to_structure built a draft with book text at {p}")));
        }

        let mut counts = Map::new();
        for k in KINDS {
            counts.insert(k.into(), json!(list.iter().filter(|e| e.kind == k).count()));
        }
        let book = c.keep["book"]["title"].as_str().unwrap_or("the textbook");
        let mut meta = json!({
            "summary": format!("Contents of {}: {}", cut(book, 120), counted(&counts)),
            "counts": counts,
        });
        if out_of_order {
            meta["warnings"] = json!([PAGES_OUT_OF_ORDER]);
        }
        Ok(vec![Proposal { target_type: "structure", target_id: Some(textbook_id), op: "import", data, meta }])
    }
}

#[cfg(test)]
mod tests {
    use base64::Engine;
    use hearth_core::ai::mock::MockReply;
    use hearth_core::ai::types::Part;
    use hearth_core::books;

    use super::*;
    use crate::ai_features::testing::{AiKit, fixtures};
    use crate::commands::proposals::INBOX;

    const KEY: &str = "toc_to_structure";
    const TINY_PNG: &[u8] = include_bytes!("../../../../fixtures/uploads/tiny.png");

    fn page() -> Vec<u8> {
        std::fs::read(fixtures(KEY).join("contents-page.png")).unwrap()
    }

    fn b64(bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    fn input(textbook: &str, photos: &[&[u8]]) -> Value {
        json!({ "textbookId": textbook, "photos": photos.iter().map(|p| b64(p)).collect::<Vec<_>>() })
    }

    fn fixture() -> Value {
        let text = std::fs::read_to_string(fixtures(KEY).join("toc_to_structure_1.json")).unwrap();
        serde_json::from_str::<Value>(&text).unwrap()["json"].clone()
    }

    /// The fixture's entries with one changed by `f`.
    fn changed(i: usize, f: impl FnOnce(&mut Value)) -> Value {
        let mut v = fixture();
        f(&mut v["entries"][i]);
        v
    }

    /// "Sample Math 5" (Example Press) for Eli, with no structure. Returns the textbook id.
    async fn textbook(a: &AiKit) -> String {
        let tb = books::textbooks::add(
            &a.k.app.pool,
            &a.k.guardian,
            books::textbooks::TextbookInput {
                book: Some(books::BookInput {
                    title: "Sample Math 5".into(),
                    publisher: Some("Example Press".into()),
                    kind: "textbook".into(),
                    ..Default::default()
                }),
                student_id: a.k.eli.clone(),
                course_id: Some(a.k.course.clone()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        tb.row.id
    }

    async fn node_count(a: &AiKit, tb: &str) -> usize {
        structure::nodes(&a.k.app.pool, tb).await.unwrap().len()
    }

    /// The pack the fixture becomes: start pages as read, last pages computed in code.
    fn expected_nodes() -> Value {
        json!([
            { "kind": "chapter", "number": "1", "title": "Whole numbers", "page_from": 1, "page_to": 23, "children": [
                { "kind": "section", "number": "1.1", "title": "Place value", "page_from": 2, "page_to": 7 },
                { "kind": "section", "number": "1.2", "title": "Rounding", "page_from": 8, "page_to": 13 },
                { "kind": "section", "number": "1.3", "title": "Estimating", "page_from": 14, "page_to": 19 },
                { "kind": "problem_set", "title": "Review Problems", "page_from": 20, "page_to": 23 },
            ] },
            { "kind": "chapter", "number": "2", "title": "Fractions", "page_from": 24, "children": [
                { "kind": "section", "number": "2.1", "title": "Equal parts", "page_from": 25 },
            ] },
        ])
    }

    /// The template check and the S343 Check: the answer lands in the drafts inbox as one pending
    /// `structure`/`import` draft for the textbook that passes the structure-pack no-content
    /// check, with page ranges computed in code; nothing changes before accept; the model got the
    /// photo (before the text) and the book's title and publisher, never an id or a name.
    #[tokio::test]
    async fn toc_to_structure_lands_in_the_drafts_inbox() {
        let a = AiKit::new(KEY).await;
        let tb = textbook(&a).await;
        let before = a.live_counts().await;

        let out = a.run(&a.k.guardian, KEY, input(&tb, &[&page()])).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"]);
        let drafts = a.pending(KEY).await;
        assert_eq!(drafts.len(), 1, "{drafts:#?}");
        let d = &drafts[0];
        assert_eq!(out["draftIds"], json!([d["id"]]));
        let summary = "Contents of Sample Math 5: 2 chapters, 4 sections, 1 problem set";
        assert_eq!(out["summary"], summary);
        assert!(d["source"] == "ai" && d["promptVersion"] == "toc_to_structure@1");
        assert_eq!((d["targetType"].as_str(), d["payload"]["op"].as_str()), (Some("structure"), Some("import")));
        assert_eq!(d["targetId"], json!(tb));
        let data = &d["payload"]["data"];
        assert_eq!(data["textbookId"], json!(tb));
        assert_eq!(data["onlyIfEmpty"], json!(true));
        // The Check: the structure-pack no-content check passes, and no key anywhere in the draft
        // could hold book text or an answer.
        pack::validate(&data["pack"]).unwrap();
        assert_eq!(pack::find_forbidden(&d["payload"], "$"), None);
        assert_eq!(data["pack"]["format"], "hearth-structure/1");
        assert_eq!(data["pack"]["review_status"], "unreviewed");
        assert_eq!(
            data["pack"]["book"],
            json!({ "title": "Sample Math 5", "publisher": "Example Press", "isbn": null })
        );
        assert_eq!(data["pack"]["nodes"], expected_nodes());
        assert_eq!(
            d["payload"]["meta"],
            json!({ "summary": summary, "counts": { "part": 0, "chapter": 2, "section": 4, "problem_set": 1 } })
        );

        // A pending draft changes nothing.
        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");
        assert_eq!(node_count(&a, &tb).await, 0);

        // The photo reached the model as sent, before the text; only the book went with it.
        let reqs = a.requests();
        assert_eq!(reqs.len(), 1);
        let parts = &reqs[0].messages[0].parts;
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0], Part::Image { media_type: "image/png".into(), data: page() });
        let Part::Text(text) = &parts[1] else { panic!("the text comes last") };
        assert!(text.contains("<data>\nSample Math 5\n</data>"), "{text}");
        assert!(text.contains("<data>\nExample Press\n</data>"), "{text}");
        let sent = a.sent();
        for never in ["Eli", tb.as_str(), a.k.eli.as_str(), a.k.course.as_str()] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        let log: Vec<String> =
            sqlx::query_scalar("SELECT data_class FROM ai_call_log").fetch_all(&a.k.app.pool).await.unwrap();
        assert_eq!(log, ["D1"]);
    }

    /// Accepting imports the pack through `structure.importPack`: the tree is the draft's, with
    /// the computed pages, marked as an unreviewed structure.
    #[tokio::test]
    async fn accepting_imports_the_structure() {
        let a = AiKit::new(KEY).await;
        let tb = textbook(&a).await;
        a.run(&a.k.guardian, KEY, input(&tb, &[&page()])).await.unwrap();
        let d = a.pending(KEY).await.remove(0);
        let r = a.k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap();
        assert_eq!(r["draft"]["status"], "accepted");

        let tree = structure::tree(&a.k.app.pool, &a.k.guardian, &tb).await.unwrap();
        fn as_pack(t: &structure::Tree) -> Value {
            let n = &t.node;
            let mut m = Map::new();
            m.insert("kind".into(), json!(n.kind));
            for (k, v) in [("number", &n.number), ("title", &n.title)] {
                if let Some(s) = v {
                    m.insert(k.into(), json!(s));
                }
            }
            for (k, v) in [("page_from", n.page_from), ("page_to", n.page_to)] {
                if let Some(p) = v {
                    m.insert(k.into(), json!(p));
                }
            }
            if !t.children.is_empty() {
                m.insert("children".into(), Value::Array(t.children.iter().map(as_pack).collect()));
            }
            Value::Object(m)
        }
        let imported: Vec<Value> = tree.iter().map(as_pack).collect();
        assert_eq!(json!(imported), d["payload"]["data"]["pack"]["nodes"], "the tree is the draft's");
        assert_eq!(tree.len(), 2);
        assert_eq!((tree[0].children.len(), tree[1].children.len()), (4, 1));
        let book = textbooks::get(&a.k.app.pool, &a.k.guardian, &tb).await.unwrap();
        assert_eq!(book.row.structure_pack_id.as_deref(), Some("review:unreviewed"));
    }

    /// An answer carrying book text never becomes a draft: an extra `text` field, a title longer
    /// than a title and a 25-word "title" all fail the output schema (one repair, then refused),
    /// and nothing is stored or cached.
    #[tokio::test]
    async fn toc_output_with_book_text_is_refused() {
        let mut a = AiKit::new(KEY).await;
        let tb = textbook(&a).await;
        let words = vec!["word"; 25].join(" ");
        let cases = [
            changed(1, |e| e["text"] = json!("Solve 3x + 5 = 20")),
            changed(1, |e| e["title"] = json!("a".repeat(130))),
            changed(0, |e| e["title"] = json!(words)),
        ];
        for bad in cases {
            a.mock_with(|m| m.on("toc_to_structure@1", [MockReply::Json(bad.clone())]));
            let e = a.run(&a.k.guardian, KEY, input(&tb, &[&page()])).await;
            assert!(e.is_err(), "{bad}: {e:?}");
            assert_eq!(a.requests().len(), 2, "{bad}: one repair, then refused");
            assert_eq!(a.outcomes().await.last().map(String::as_str), Some("invalid_output"));
            assert_eq!(a.count("ai_draft").await, 0);
            assert_eq!(a.count("ai_cache").await, 0);
            assert_eq!(node_count(&a, &tb).await, 0);
        }
    }

    /// Hearth drafts a structure only for a textbook without one, refused before anything is
    /// sent; and if the guardian builds one while the draft waits, accepting it is a conflict that
    /// leaves both the structure and the draft as they were.
    #[tokio::test]
    async fn toc_needs_an_empty_structure() {
        let a = AiKit::new(KEY).await;
        let tb = textbook(&a).await;
        a.k.guardian("structure.quickEntry", json!({ "textbookId": tb, "chapters": 2 })).await.unwrap();
        let e = a.run(&a.k.guardian, KEY, input(&tb, &[&page()])).await.unwrap_err();
        assert!(
            matches!(&e, CoreError::Invalid { field, message } if field == "textbookId" && message.contains("already has a structure")),
            "{e:?}"
        );
        assert!(a.requests().is_empty(), "nothing was sent");

        // The race: a structure appears after the draft was made.
        let tb2 = textbook(&a).await;
        a.run(&a.k.guardian, KEY, input(&tb2, &[&page()])).await.unwrap();
        let d = a.pending(KEY).await.remove(0);
        a.k.guardian("structure.quickEntry", json!({ "textbookId": tb2, "chapters": 3 })).await.unwrap();
        let built = structure::nodes(&a.k.app.pool, &tb2).await.unwrap();
        let e = a.k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap_err();
        assert!(matches!(&e, CoreError::Conflict(m) if m.contains("already has a structure")), "{e:?}");
        assert_eq!(structure::nodes(&a.k.app.pool, &tb2).await.unwrap(), built, "the guardian's structure stays");
        let again = a.pending(KEY).await;
        assert_eq!(again.len(), 1);
        assert_eq!(again[0]["id"], d["id"], "the draft is pending again");
    }

    /// A list that isn't a tree is refused (no draft), and the refused answer is not cached: asking
    /// again with the same photos asks the model again (grading C9).
    #[tokio::test]
    async fn toc_level_jump_is_refused_and_not_cached() {
        let mut a = AiKit::new(KEY).await;
        let tb = textbook(&a).await;
        let jump = changed(1, |e| e["level"] = json!(3));
        a.mock_with(|m| m.on("toc_to_structure@1", [MockReply::Json(jump), MockReply::Json(fixture())]));
        let e = a.run(&a.k.guardian, KEY, input(&tb, &[&page()])).await.unwrap_err();
        assert!(e.to_string().contains("output.entries[1].level"), "{e}");
        assert_eq!(a.count("ai_draft").await, 0);
        assert_eq!(a.count("ai_cache").await, 0, "a refused answer is forgotten");

        a.run(&a.k.guardian, KEY, input(&tb, &[&page()])).await.unwrap();
        assert_eq!(a.requests().len(), 2, "the model was asked again");
        assert!(!a.outcomes().await.iter().any(|o| o == "cache_hit"));
        assert_eq!(a.pending(KEY).await.len(), 1);
    }

    /// Recursively, the files under a folder.
    fn files_in(dir: &std::path::Path) -> usize {
        std::fs::read_dir(dir)
            .map(|d| d.filter_map(Result::ok).map(|e| if e.path().is_dir() { files_in(&e.path()) } else { 1 }).sum())
            .unwrap_or(0)
    }

    /// The photos are never stored: no attachment, no blob, and neither the draft nor the cache
    /// holds them, before or after accept.
    #[tokio::test]
    async fn toc_photos_are_never_stored() {
        let a = AiKit::new(KEY).await;
        let tb = textbook(&a).await;
        let pool = &a.k.app.pool;
        let attachments =
            || async { sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM attachment").fetch_one(pool).await.unwrap() };
        let root = a.k.app.blobs_for(&a.k.guardian.household_id).root().to_path_buf();
        let (rows, blobs) = (attachments().await, files_in(&root));

        a.run(&a.k.guardian, KEY, input(&tb, &[&page(), TINY_PNG])).await.unwrap();
        let d = a.pending(KEY).await.remove(0);
        a.k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap();

        assert_eq!(attachments().await, rows, "no attachment");
        assert_eq!(files_in(&root), blobs, "no blob");
        let stored: Vec<String> =
            sqlx::query_scalar("SELECT payload_json FROM ai_draft UNION ALL SELECT output_json FROM ai_cache")
                .fetch_all(pool)
                .await
                .unwrap();
        assert_eq!(stored.len(), 2, "the draft and the cached entries");
        for s in stored {
            assert!(!s.contains("iVBOR") && !s.contains("photos"), "{s}");
        }
    }

    /// D1 is cacheable: the same photos again return the same pending draft from the cache; other
    /// photos are a new call.
    #[tokio::test]
    async fn toc_repeat_hits_the_cache() {
        let a = AiKit::new(KEY).await;
        let tb = textbook(&a).await;
        let first = a.run(&a.k.guardian, KEY, input(&tb, &[&page()])).await.unwrap();
        let again = a.run(&a.k.guardian, KEY, input(&tb, &[&page()])).await.unwrap();
        assert_eq!(again["draftIds"], first["draftIds"]);
        assert_eq!(a.outcomes().await, ["ok", "cache_hit"]);
        a.run(&a.k.guardian, KEY, input(&tb, &[TINY_PNG])).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok", "cache_hit", "ok"], "other photos: a new call");
        assert_eq!(a.requests().len(), 2);
    }

    /// No photo, too many, HEIC, too large, unreadable base64 or an unknown field: refused before
    /// anything is sent.
    #[tokio::test]
    async fn toc_refuses_bad_photos() {
        let a = AiKit::new(KEY).await;
        let tb = textbook(&a).await;
        let heic = b"\0\0\0\x18ftypheic\0\0\0\0mif1heic\0\0\0\0".to_vec();
        let mut big = TINY_PNG.to_vec();
        big.resize(images::MAX_IMAGE_BYTES + 1, 0);
        let p = page();
        let cases = [
            (input(&tb, &[]), "photos", "1 to 4 photos"),
            (input(&tb, &[&p, &p, &p, &p, &p]), "photos", "1 to 4 photos"),
            (input(&tb, &[&p, &heic]), "photos[1]", "JPEG, PNG or WebP"),
            (input(&tb, &[&big]), "photos[0]", "too large"),
            (json!({ "textbookId": tb, "photos": ["not base64!"] }), "photos[0]", "could not be read"),
        ];
        for (input, field, words) in cases {
            let e = a.run(&a.k.guardian, KEY, input).await.unwrap_err();
            assert!(
                matches!(&e, CoreError::Invalid { field: f, message } if f == field && message.contains(words)),
                "{field}: {e:?}"
            );
        }
        let e = a.run(&a.k.guardian, KEY, json!({ "textbookId": tb, "photos": [b64(&p)], "isbn": "x" })).await;
        assert!(matches!(e, Err(CoreError::Invalid { .. })), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// Another household's textbook is NotFound before anything is read or sent; a co-teacher may
    /// ask (an adult feature) and learns only that a draft waits; a student never reaches it.
    #[tokio::test]
    async fn toc_to_structure_refuses_another_households_ids() {
        let mut a = AiKit::new(KEY).await;
        let tb = textbook(&a).await;
        let b = a.other_household(KEY).await;
        let e = a.run(&b, KEY, input(&tb, &[&page()])).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);

        let out = a.run(&a.k.coteacher, KEY, input(&tb, &[&page()])).await.unwrap();
        assert_eq!(out, json!({ "status": "pending", "where": INBOX, "count": 1 }));
        let student = a.k.student_actor(&a.k.eli);
        let e = a.run(&student, KEY, input(&tb, &[&page()])).await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    }

    fn entry(level: u64, kind: &'static str, number: &str, page: Option<i64>) -> Entry {
        Entry { level, kind, number: Some(number.into()), title: None, page }
    }

    /// The tree rules, in code (the backstop behind the schema).
    #[test]
    fn the_list_must_be_a_tree_of_titles() {
        let field = |r: CoreResult<()>| match r {
            Err(CoreError::Invalid { field, .. }) => field,
            other => panic!("{other:?}"),
        };
        assert!(check_tree(&[entry(1, "chapter", "1", None), entry(2, "section", "1.1", None)]).is_ok());
        assert_eq!(field(check_tree(&[entry(2, "section", "1.1", None)])), "entries[0].level");
        assert_eq!(
            field(check_tree(&[entry(1, "chapter", "1", None), entry(3, "section", "1.1", None)])),
            "entries[1].level"
        );
        let set_with_parts = [entry(1, "problem_set", "R", None), entry(2, "section", "R.1", None)];
        assert_eq!(field(check_tree(&set_with_parts)), "entries[1].level");

        let e = entries(&json!({ "entries": [{ "level": 1, "kind": "chapter", "title": vec!["w"; 21].join(" ") }] }));
        assert!(e.unwrap_err().to_string().contains("text from the book"));
        let e = entries(&json!({ "entries": [{ "level": 1, "kind": "chapter", "number": " ", "page": 3 }] }));
        assert!(matches!(e, Err(CoreError::Invalid { field, .. }) if field == "entries[0].title"));
        let e = entries(&json!({ "entries": [{ "level": 1, "kind": "lesson_step", "number": "1" }] }));
        assert!(matches!(e, Err(CoreError::Invalid { field, .. }) if field == "entries[0].kind"));
        assert!(entries(&json!({ "entries": [] })).is_err());
    }

    /// Page ranges are computed from the next start page at the same or a higher level; pages that
    /// go backwards drop every range.
    #[test]
    fn page_ranges_come_from_the_next_start() {
        let list = [
            entry(1, "part", "I", Some(1)),
            entry(2, "chapter", "1", Some(3)),
            entry(3, "section", "1.1", Some(3)),
            entry(3, "section", "1.2", None),
            entry(3, "section", "1.3", Some(9)),
            entry(2, "chapter", "2", Some(15)),
            entry(1, "part", "II", Some(30)),
        ];
        let (ends, backwards) = page_ends(&list);
        assert!(!backwards);
        // 1.1 starts on the same page as chapter 1 and ends before 1.3 (1.2 has no page).
        assert_eq!(ends, [Some(29), Some(14), Some(8), None, Some(14), Some(29), None]);

        let backwards = [entry(1, "chapter", "1", Some(10)), entry(1, "chapter", "2", Some(4))];
        assert_eq!(page_ends(&backwards), (vec![None, None], true));
    }

    /// Pages out of order still make a draft, with start pages only and "Check pages".
    #[tokio::test]
    async fn toc_pages_out_of_order_are_flagged() {
        let mut a = AiKit::new(KEY).await;
        let tb = textbook(&a).await;
        let swapped = changed(2, |e| e["page"] = json!(1));
        a.mock_with(|m| m.on("toc_to_structure@1", [MockReply::Json(swapped)]));
        a.run(&a.k.guardian, KEY, input(&tb, &[&page()])).await.unwrap();
        let d = a.pending(KEY).await.remove(0);
        assert_eq!(d["payload"]["meta"]["warnings"], json!([PAGES_OUT_OF_ORDER]));
        let pack = d["payload"]["data"]["pack"].to_string();
        assert!(!pack.contains("page_to") && pack.contains("page_from"), "{pack}");
    }
}
