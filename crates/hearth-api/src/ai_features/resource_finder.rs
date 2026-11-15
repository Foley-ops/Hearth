//! S342 · Resource finder (`resource_finder`, D0, adults): "Find with AI" on Library → Materials.
//! **Code does the search; the model only explains fit, and can only pick among what code gave
//! it.** [`candidates`] filters the shared library by topic words, grade and budget (free / low
//! cost / any) and ranks them; the model gets at most 15 of them by ref (`m<n>`: name, cost, grade
//! labels, tags, subjects, description; never a URL, an id or household data) and picks up to 5
//! with a one-sentence reason each. Code renders the document: each pick's name, cost and link
//! come from the library row, never the model, and a link shows only when the link checker found
//! it working (a link that isn't checked yet, or may be down, says so).
//!
//! It is one pending `documents` draft in the guardian's inbox (a co-teacher's run goes there
//! too); accepting it writes nothing ("Add to a course" stays one click on the Library page). D0
//! and cacheable. No match is refused before any model call.

use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;

use async_trait::async_trait;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::library::{self, Resource};
use hearth_core::{CoreError, CoreResult};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::common::cut;
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::mcp::{any_contains, grade_matches, json_list};
use crate::commands::proposals::{Proposal, required_text};
use crate::registry::parse;

pub struct ResourceFinder;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("resource_finder").expect("resource_finder is in FEATURES"));

/// At most this many candidates go to the model.
const MAX_CANDIDATES: usize = 15;

/// Words that never decide a match.
const STOPWORDS: &[&str] =
    &["the", "and", "for", "with", "about", "from", "into", "that", "this", "some", "our", "your", "how", "what"];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Budget {
    /// Only resources whose cost is "Free".
    Free,
    /// Free or "Low cost" (the library's own word; a `$` price counts only under `Any`).
    Low,
    #[default]
    Any,
}

impl Budget {
    fn allows(self, cost: &str) -> bool {
        let c = cost.trim();
        match self {
            Budget::Free => c.eq_ignore_ascii_case("free"),
            Budget::Low => c.eq_ignore_ascii_case("free") || c.eq_ignore_ascii_case("low cost"),
            Budget::Any => true,
        }
    }

    /// The words the prompt uses.
    fn words(self) -> &'static str {
        match self {
            Budget::Free => "free",
            Budget::Low => "free or low-cost",
            Budget::Any => "any",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Budget::Free => "free",
            Budget::Low => "low",
            Budget::Any => "any",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Req {
    pub topic: String,
    #[serde(default)]
    pub grade: Option<String>,
    #[serde(default)]
    pub budget: Budget,
}

impl Req {
    fn grade(&self) -> Option<String> {
        self.grade.as_deref().map(str::trim).filter(|g| !g.is_empty()).map(str::to_lowercase)
    }
}

/// The lower-cased topic words that decide a match (3 letters or more, no stopwords, no repeats).
fn topic_words(topic: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for w in topic.to_lowercase().split(|c: char| !c.is_alphanumeric()) {
        if w.chars().count() >= 3 && !STOPWORDS.contains(&w) && !out.iter().any(|o| o == w) {
            out.push(w.to_string());
        }
    }
    out
}

/// The library resources that fit the request, best first: a resource matches when one topic word
/// is in its name, description, subjects or approaches; when a grade is given, one of its grade
/// labels or tags covers it; and its cost fits the budget. A link the checker found broken is never
/// offered. Ranked by matched words (most first), then name, then id. At most 15.
pub fn candidates<'a>(resources: &'a [Resource], req: &Req) -> Vec<&'a Resource> {
    let words = topic_words(&req.topic);
    let grade = req.grade();
    let mut hits: Vec<(usize, &Resource)> = resources
        .iter()
        .filter(|r| r.link_status != "broken" && req.budget.allows(&r.cost))
        .filter(|r| {
            grade.as_deref().is_none_or(|g| {
                let formats = json_list(&r.formats_json);
                grade_matches(g, r.grades.as_deref().into_iter().chain(formats.iter().map(String::as_str)))
            })
        })
        .filter_map(|r| {
            let (subjects, approaches) = (json_list(&r.subjects_json), json_list(&r.approaches_json));
            let text: Vec<&str> = [r.name.as_str(), r.description.as_str()]
                .into_iter()
                .chain(subjects.iter().map(String::as_str))
                .chain(approaches.iter().map(String::as_str))
                .collect();
            let n = words.iter().filter(|w| any_contains(w, text.iter().copied())).count();
            (n > 0).then_some((n, r))
        })
        .collect();
    hits.sort_by(|(na, a), (nb, b)| nb.cmp(na).then_with(|| (&a.name, &a.id).cmp(&(&b.name, &b.id))));
    hits.into_iter().take(MAX_CANDIDATES).map(|(_, r)| r).collect()
}

/// One candidate as the mapper needs it (never sent).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    name: String,
    url: String,
    cost: String,
    link_status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Keep {
    /// By ref ("m1").
    items: BTreeMap<String, Item>,
    topic: String,
    grade: Option<String>,
    budget: Budget,
}

impl ResourceFinder {
    async fn build(&self, ctx: &Ctx, req: Req) -> CoreResult<Context> {
        let topic = req.topic.trim().to_string();
        let n = topic.chars().count();
        if !(2..=120).contains(&n) {
            return Err(CoreError::invalid("topic", "Say what the materials are for (2 to 120 characters)"));
        }
        if req.grade.as_deref().is_some_and(|g| g.trim().chars().count() > 20) {
            return Err(CoreError::invalid("grade", "A grade is at most 20 characters"));
        }
        // The library's shared catalog and the household's own content packs (ADR-177), never
        // another household's. With the link check off, stored results are stale and read as
        // unchecked, as on the Library page.
        let mut all = library::resources(ctx.pool(), &ctx.actor()?.household_id).await?;
        if !ctx.app.config.library.link_check {
            all.iter_mut().for_each(Resource::forget_link_check);
        }
        let found = candidates(&all, &req);
        if found.is_empty() {
            return Err(CoreError::invalid("topic", "No materials in the library match that topic, grade and budget."));
        }
        let mut refs = Refs::default();
        let mut items = BTreeMap::new();
        let mut materials = vec![];
        for r in found {
            let m = refs.add("m", &r.id);
            refs.set_title(&m, &r.name);
            let subjects: Vec<String> = json_list(&r.subjects_json).iter().take(10).map(|s| cut(s, 60)).collect();
            let tags: Vec<String> = json_list(&r.formats_json).iter().take(10).map(|s| cut(s, 60)).collect();
            materials.push(json!({
                "ref": m,
                "name": cut(&r.name, 120),
                "cost": cut(&r.cost, 60),
                "grades": cut(r.grades.as_deref().unwrap_or_default(), 60),
                "tags": tags,
                "subjects": subjects,
                "description": cut(&r.description, 400),
            }));
            items.insert(
                m,
                Item {
                    name: r.name.clone(),
                    url: r.url.clone(),
                    cost: r.cost.clone(),
                    link_status: r.link_status.clone(),
                },
            );
        }
        let grade = req.grade.as_deref().map(str::trim).filter(|g| !g.is_empty()).map(str::to_string);
        let prompt = json!({
            "topic": cut(&topic, 120),
            "grade": grade.clone().unwrap_or_else(|| "any grade".into()),
            "budget": req.budget.words(),
            "materials": materials,
        });
        let keep = Keep { items, topic, grade, budget: req.budget };
        let keep = serde_json::to_value(keep).map_err(CoreError::internal)?;
        Ok(Context::new(prompt, DataClass::D0, vec![], refs).with_keep(keep))
    }
}

/// "https://…" when the link checker found it working; otherwise what the Library page says.
fn link_line(item: &Item) -> String {
    match item.link_status.as_str() {
        "ok" => item.url.clone(),
        "unchecked" => "link not checked yet".into(),
        _ => "link may be down".into(),
    }
}

#[async_trait]
impl AiFeature for ResourceFinder {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    /// What the asker typed (or said), checked against the sensitive-terms list (ADR-179).
    fn typed_fields(&self) -> &'static [&'static str] {
        &["topic"]
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        self.build(ctx, req).await
    }

    /// One `documents` draft, rendered by code: for each pick, "{name} — {cost} — {link}" from the
    /// library row, then the model's reason; then its note. A pick Hearth never offered, or the
    /// same one twice, refuses the answer.
    async fn drafts(&self, _ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let k: Keep = serde_json::from_value(c.keep.clone()).map_err(CoreError::internal)?;
        let picks = out["picks"]
            .as_array()
            .filter(|p| !p.is_empty())
            .ok_or_else(|| CoreError::invalid("picks", "Pick at least one"))?;
        let mut seen = HashSet::new();
        let mut ids = vec![];
        let mut lines = vec![];
        for (i, p) in picks.iter().enumerate() {
            let field = format!("picks[{i}].resource");
            let r = p["resource"].as_str().unwrap_or_default().trim();
            let id = c.refs.id("m", r, &field)?;
            if !seen.insert(id.to_string()) {
                return Err(CoreError::invalid(field, "The same material was picked twice"));
            }
            let item = k
                .items
                .get(r)
                .ok_or_else(|| CoreError::invalid(field.clone(), "That isn't one of the records Hearth gave the AI"))?;
            let why = required_text(&format!("picks[{i}].why"), p["why"].as_str().unwrap_or(""))?;
            ids.push(id.to_string());
            lines.push(format!("{} — {} — {}\n{}", item.name, item.cost, link_line(item), why));
        }
        let mut body = lines.join("\n\n");
        if let Some(note) = out["note"].as_str().map(str::trim).filter(|n| !n.is_empty()) {
            body.push_str("\n\n");
            body.push_str(note);
        }
        let title = format!("Materials for {}", cut(&k.topic, 120));
        let mut p = Proposal::document(
            "resource_finder",
            &title,
            &body,
            json!({ "resourceIds": ids, "topic": k.topic, "grade": k.grade, "budget": k.budget.key() }),
        );
        p.meta = json!({ "summary": title });
        Ok(vec![p])
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;

    use super::*;
    use crate::ai_features::testing::{AiKit, warnings};

    const KEY: &str = "resource_finder@1";

    fn input() -> Value {
        json!({ "topic": "math placement", "grade": "5", "budget": "free" })
    }

    fn row(id: &str, name: &str, cost: &str, grades: Option<&str>, subjects: &[&str], link: &str) -> Resource {
        Resource {
            id: id.into(),
            pack_id: "p".into(),
            name: name.into(),
            url: format!("https://example.org/{id}"),
            description: format!("{name} lessons."),
            cost: cost.into(),
            grades: grades.map(str::to_string),
            subjects_json: serde_json::to_string(subjects).unwrap(),
            formats_json: "[]".into(),
            approaches_json: "[]".into(),
            license: None,
            link_status: link.into(),
            link_checked_at: None,
        }
    }

    fn req(topic: &str, grade: Option<&str>, budget: Budget) -> Req {
        Req { topic: topic.into(), grade: grade.map(str::to_string), budget }
    }

    /// The library's own rows and the course links "Add to a course" writes.
    async fn library_counts(a: &AiKit) -> (i64, i64) {
        let n = |sql: &'static str| sqlx::query_scalar::<_, i64>(sql).fetch_one(&a.k.app.pool);
        (n("SELECT COUNT(*) FROM resource").await.unwrap(), n("SELECT COUNT(*) FROM course_resource").await.unwrap())
    }

    fn names<'a>(list: &[&'a Resource]) -> Vec<&'a str> {
        list.iter().map(|r| r.name.as_str()).collect()
    }

    /// The Check: a co-teacher's "Find with AI" lands in the guardian's drafts inbox as one
    /// `documents` draft naming real library resources (the first two candidates), with name, cost
    /// and link from the library; nothing about the household and no URL is sent; nothing changes,
    /// before or after accept.
    #[tokio::test]
    async fn resource_finder_lands_in_the_drafts_inbox() {
        let a = AiKit::with_config("resource_finder", |c| c.library.link_check = true).await;
        sqlx::query("UPDATE resource SET link_status='ok'").execute(&a.k.app.pool).await.unwrap();
        let before = a.live_counts().await;
        let library = library_counts(&a).await;
        let drafts_before = a.count("ai_draft").await;
        let out = a.run(&a.k.coteacher, "resource_finder", input()).await.unwrap();
        assert_eq!(out["count"], 1, "{out}");
        assert!(out.get("draftIds").is_none() && out.get("summary").is_none(), "a co-teacher learns only the count");
        let drafts = a.pending("resource_finder").await;
        assert_eq!(drafts.len(), 1, "{drafts:#?}");
        let d = &drafts[0];
        assert_eq!((d["source"].as_str(), d["promptVersion"].as_str()), (Some("ai"), Some("resource_finder@1")));
        assert_eq!((d["targetType"].as_str(), d["payload"]["op"].as_str()), (Some("documents"), Some("create")));
        let data = &d["payload"]["data"];
        assert_eq!(data["kind"], "resource_finder");
        assert_eq!(data["title"], "Materials for math placement");
        assert_eq!(
            (data["topic"].as_str(), data["grade"].as_str(), data["budget"].as_str()),
            (Some("math placement"), Some("5"), Some("free"))
        );

        // The ids are the first two candidates, real library rows.
        let all = library::resources(&a.k.app.pool, &a.k.guardian.household_id).await.unwrap();
        let req: Req = serde_json::from_value(input()).unwrap();
        let found = candidates(&all, &req);
        assert_eq!(
            names(&found),
            ["Easy Peasy All-in-One Homeschool", "Khan Academy", "Singapore Math placement tests"],
            "the free grade-5 math placement resources, by name"
        );
        assert_eq!(data["resourceIds"], json!([found[0].id, found[1].id]));
        let body = data["body"].as_str().unwrap();
        for r in &found[..2] {
            assert!(body.contains(&format!("{} — {} — {}\n", r.name, r.cost, r.url)), "{} not in {body}", r.url);
        }
        assert!(
            body.contains("Free placement tests across several subjects.") && body.ends_with("Both are free."),
            "{body}"
        );
        assert!(!body.contains(&found[2].name), "only the picks");
        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");
        assert_eq!(library_counts(&a).await, library, "nor the library");

        // The one model call is in the AI log, at D0.
        assert_eq!(a.outcomes().await, ["ok"]);
        let log: Vec<(String, String)> =
            sqlx::query_as("SELECT feature_key, data_class FROM ai_call_log").fetch_all(&a.k.app.pool).await.unwrap();
        assert_eq!(log, [("resource_finder".to_string(), "D0".to_string())]);

        let sent = a.sent();
        assert!(sent.contains("Easy Peasy") && sent.contains("Budget: free") && sent.contains("m3"), "{sent}");
        for never in ["Eli", "June", "Demo Homeschool", "Nick", a.k.eli.as_str(), found[0].id.as_str()] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        for r in &all {
            let host = r.url.trim_start_matches("https://").trim_start_matches("www.");
            assert!(!sent.contains(host), "{} was sent: links are code's", r.url);
        }
        assert!(!sent.contains("Let’s Go Learn") && !sent.contains("MAP Growth"), "code's filter decides what is sent");

        let r = a.k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap();
        assert_eq!((r["draft"]["status"].as_str(), &r["result"]), (Some("accepted"), &Value::Null));
        assert_eq!(a.live_counts().await, before, "accepting a list of materials writes nothing");
        assert_eq!(library_counts(&a).await, library, "nor adds to a course");
        assert_eq!(a.count("ai_draft").await, drafts_before + 1);
    }

    /// A link the checker hasn't confirmed is never written as a live link: the draft says what
    /// the Library page says.
    #[tokio::test]
    async fn resource_finder_names_unchecked_links() {
        let a = AiKit::with_config("resource_finder", |c| c.library.link_check = true).await;
        sqlx::query("UPDATE resource SET link_status='unreachable' WHERE id='core-resources:khan-academy'")
            .execute(&a.k.app.pool)
            .await
            .unwrap();
        a.run(&a.k.guardian, "resource_finder", input()).await.unwrap();
        let body = a.pending("resource_finder").await[0]["payload"]["data"]["body"].as_str().unwrap().to_string();
        assert!(body.contains("Easy Peasy All-in-One Homeschool — Free — link not checked yet\n"), "{body}");
        assert!(body.contains("Khan Academy — Free — link may be down\n"), "{body}");
        assert!(!body.contains("https://"), "{body}");
    }

    /// With the link check off (the default), stored results from an older version are stale:
    /// neither a year-old "ok" nor an old "unreachable" is trusted, so every link is "not checked
    /// yet" (the finder gives no URL for it; the Library page has Open).
    #[tokio::test]
    async fn resource_finder_ignores_stale_results_while_the_check_is_off() {
        let a = AiKit::new("resource_finder").await;
        sqlx::query("UPDATE resource SET link_status='ok', link_checked_at='2025-11-01T00:00:00Z'")
            .execute(&a.k.app.pool)
            .await
            .unwrap();
        sqlx::query("UPDATE resource SET link_status='unreachable' WHERE id='core-resources:khan-academy'")
            .execute(&a.k.app.pool)
            .await
            .unwrap();
        a.run(&a.k.guardian, "resource_finder", input()).await.unwrap();
        let body = a.pending("resource_finder").await[0]["payload"]["data"]["body"].as_str().unwrap().to_string();
        assert!(body.contains("Easy Peasy All-in-One Homeschool — Free — link not checked yet\n"), "{body}");
        assert!(body.contains("Khan Academy — Free — link not checked yet\n"), "{body}");
        assert!(!body.contains("https://") && !body.contains("may be down"), "{body}");
    }

    #[test]
    fn resource_finder_filters_in_code() {
        let rows = vec![
            row("a", "Algebra Free", "Free", Some("K–12"), &["Math"], "ok"),
            row("b", "Bright Math", "Low cost", Some("3-8"), &["math"], "unchecked"),
            row("c", "Coding Club", "$60 / season", Some("High school"), &["Math", "Coding"], "ok"),
            row("d", "Deluxe Math", "$300", None, &["Math"], "unreachable"),
        ];
        let n = |topic: &str, grade: Option<&str>, b: Budget| names(&candidates(&rows, &req(topic, grade, b)));
        assert_eq!(n("math", None, Budget::Free), ["Algebra Free"]);
        assert_eq!(n("math", None, Budget::Low), ["Algebra Free", "Bright Math"]);
        assert_eq!(n("math", None, Budget::Any), ["Algebra Free", "Bright Math", "Coding Club", "Deluxe Math"]);
        // Grade 5 leaves out "High school" and a resource with no grade label.
        assert_eq!(n("math", Some("5"), Budget::Any), ["Algebra Free", "Bright Math"]);
        assert_eq!(n("math", Some("high school"), Budget::Any), ["Coding Club"]);
        // A topic word matches subjects, any case; short words and stopwords never decide.
        assert_eq!(n("CODING", None, Budget::Any), ["Coding Club"]);
        assert!(n("of a", None, Budget::Any).is_empty());
        assert!(n("the and for", None, Budget::Any).is_empty());
        // More matched words rank first; ties go by name.
        assert_eq!(n("math coding", None, Budget::Any), ["Coding Club", "Algebra Free", "Bright Math", "Deluxe Math"]);
        // A broken link is never offered.
        let mut broken = rows.clone();
        broken[0].link_status = "broken".into();
        assert_eq!(names(&candidates(&broken, &req("math", None, Budget::Free))), Vec::<&str>::new());
        // Stable: the same input gives the same order.
        assert_eq!(
            candidates(&rows, &req("math", None, Budget::Any)),
            candidates(&rows, &req("math", None, Budget::Any))
        );
        // At most 15.
        let many: Vec<Resource> =
            (0..20).map(|i| row(&format!("r{i:02}"), &format!("Math {i:02}"), "Free", None, &["Math"], "ok")).collect();
        assert_eq!(candidates(&many, &req("math", None, Budget::Any)).len(), 15);
    }

    /// A pick Hearth never offered, or the same one twice, refuses the answer: nothing is stored
    /// or cached.
    #[tokio::test]
    async fn resource_finder_cannot_pick_what_it_was_not_given() {
        let mut a = AiKit::new("resource_finder").await;
        a.mock_with(|m| {
            m.on(KEY, [MockReply::Json(json!({ "picks": [{ "resource": "m9", "why": "Great." }], "note": "" }))])
        });
        let e = a.run(&a.k.guardian, "resource_finder", input()).await.unwrap_err();
        assert!(e.to_string().contains("picks[0].resource"), "{e}");
        assert_eq!(a.count("ai_draft").await, 0);
        assert_eq!(a.count("ai_cache").await, 0, "a refused answer is not kept");

        let mut a = AiKit::new("resource_finder").await;
        let twice =
            json!({ "picks": [{ "resource": "m1", "why": "A." }, { "resource": "m1", "why": "B." }], "note": "" });
        a.mock_with(|m| m.on(KEY, [MockReply::Json(twice)]));
        let e = a.run(&a.k.guardian, "resource_finder", input()).await.unwrap_err();
        assert!(e.to_string().contains("picks[1].resource"), "{e}");
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// Nothing in the library fits: refused before any model call. So is a bad request.
    #[tokio::test]
    async fn resource_finder_with_no_match_calls_no_model() {
        let a = AiKit::new("resource_finder").await;
        let e = a.run(&a.k.guardian, "resource_finder", json!({ "topic": "zzzz" })).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "topic"), "{e:?}");
        assert!(e.to_string().contains("No materials in the library match"), "{e}");
        // The only placement resource with a price ("$60 / season") is not free.
        let e = a
            .run(&a.k.guardian, "resource_finder", json!({ "topic": "adaptive", "budget": "free" }))
            .await
            .unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "topic"), "{e:?}");
        let e = a.run(&a.k.guardian, "resource_finder", json!({ "topic": "m" })).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "topic"), "{e:?}");
        let e =
            a.run(&a.k.guardian, "resource_finder", json!({ "topic": "math", "budget": "cheap" })).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { .. }), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);
        // "adaptive" under any budget does reach the model.
        assert_eq!(
            candidates(
                &library::resources(&a.k.app.pool, &a.k.guardian.household_id).await.unwrap(),
                &req("adaptive", None, Budget::Any)
            )
            .len(),
            1
        );
    }

    /// The topic is typed by an adult and may name a student: the gateway masks it before it is
    /// sent, and the draft keeps what was typed.
    #[tokio::test]
    async fn resource_finder_masks_a_name_typed_in_the_topic() {
        let a = AiKit::new("resource_finder").await;
        a.run(&a.k.guardian, "resource_finder", json!({ "topic": "math placement for Eli", "budget": "free" }))
            .await
            .unwrap();
        assert!(!a.sent().contains("Eli"), "{}", a.sent());
        let d = &a.pending("resource_finder").await[0];
        assert_eq!(d["payload"]["data"]["title"], "Materials for math placement for Eli");
    }

    /// Without a grade the prompt still gets a string ("any grade"), never null.
    #[tokio::test]
    async fn resource_finder_without_a_grade() {
        let a = AiKit::new("resource_finder").await;
        a.run(&a.k.guardian, "resource_finder", json!({ "topic": "math placement", "budget": "low" })).await.unwrap();
        assert!(a.sent().contains("any grade") && a.sent().contains("free or low-cost"), "{}", a.sent());
        let d = &a.pending("resource_finder").await[0];
        assert_eq!(
            (&d["payload"]["data"]["grade"], d["payload"]["data"]["budget"].as_str()),
            (&Value::Null, Some("low"))
        );
    }

    /// ADR-179: a topic that names a learning difference still finds materials; the draft records
    /// D3. A plain topic gets no such warning.
    #[tokio::test]
    async fn resource_finder_records_a_sensitive_topic_without_blocking() {
        let a = AiKit::new("resource_finder").await;
        a.run(&a.k.guardian, "resource_finder", input()).await.unwrap();
        assert_eq!(warnings(&a.pending("resource_finder").await[0]), Vec::<String>::new());
        let d = &a.pending("resource_finder").await[0];
        a.k.guardian("draft.discard", json!({ "id": d["id"] })).await.unwrap();

        a.run(
            &a.k.guardian,
            "resource_finder",
            json!({ "topic": "math placement, he has dyslexia", "budget": "free" }),
        )
        .await
        .unwrap();
        assert!(a.sent().contains("he has dyslexia"), "sent as typed");
        assert_eq!(warnings(&a.pending("resource_finder").await[0]), ["sensitive_d3"]);
    }
}
