//! S326 · Outing planner (`outing_plan`, D1, adult): "Plan an outing (AI)" in the week planner.
//! From a place the guardian types, the day of the outing and the students going, the model
//! proposes learning goals, prep reading, a narration prompt for afterwards, a caption for a
//! portfolio page and the subject the outing fits best.
//!
//! The answer becomes pending drafts in one group: a `documents` draft (the outing plan, rendered by
//! code; accepting it writes nothing) and one `portfolio`/`create` draft per student, a note page
//! dated the outing's day that `portfolio.star` files when the guardian accepts it (planning S326).
//! The caption is written before the outing for the guardian to complete, and a page for a future
//! outing carries `meta.afterDate`, so the inbox says it is for after the outing (planning C16).
//! Nothing changes until the guardian accepts.
//!
//! The model sees the place (as data), the day as a label ("Fri Nov 20 (in 7 days)"), the students'
//! first names (masked by the gateway), grade labels and ages, the household's reading books by
//! title and authors as `k` refs (never reading-log entries or their notes), and the family's
//! subjects as `sj` refs. Never an id. Prep reading picks a household book by ref, whose title code
//! fills in from the book record, or describes a topic: the model can never put a book title of its
//! own into a draft.

use std::sync::LazyLock;

use async_trait::async_trait;
use chrono::{Duration, NaiveDate, Utc};
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::{CoreError, CoreResult, books, courses, household, time};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::common::{cut, student_brief};
use super::plan;
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::{Proposal, required_text};
use crate::registry::parse;

pub struct OutingPlan;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("outing_plan").expect("outing_plan is in FEATURES"));

/// The input schema's `maxItems`.
const MAX_BOOKS: usize = 40;
const MAX_SUBJECTS: usize = 20;
/// How far back an outing may be (a page for a recent one) and how far ahead it may be planned.
const MAX_PAST_DAYS: i64 = 30;
const MAX_AHEAD_DAYS: i64 = 365;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    /// Where the family is going, in the guardian's words (2 to 120 characters).
    place: String,
    /// The day of the outing (`YYYY-MM-DD`), from 30 days ago to a year ahead.
    on: String,
    /// One to four students; each gets a portfolio page.
    student_ids: Vec<String>,
}

/// What the mapper needs besides the answer (never sent).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Keep {
    student_ids: Vec<String>,
    /// First names, for the locally stored document only.
    names: Vec<String>,
    place: String,
    on: NaiveDate,
    /// The outing is still ahead: its portfolio pages are for afterwards.
    ahead: bool,
}

/// One prep-reading line as code checked it.
enum Reading {
    Book { id: String, title: String, authors: Option<String>, why: String },
    Topic { topic: String, why: String },
}

/// "Eli", "Eli and June", "Eli, June and Ada".
fn names_text(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The outing's day as the prompt reads it: "Fri Nov 20 (in 7 days)", "Tue Nov 3 (10 days ago)".
fn when_text(on: NaiveDate, today: NaiveDate) -> String {
    let rel = match (on - today).num_days() {
        0 => "today".to_string(),
        1 => "tomorrow".to_string(),
        -1 => "yesterday".to_string(),
        n if n > 0 => format!("in {n} days"),
        n => format!("{} days ago", -n),
    };
    format!("{} ({rel})", plan::day_label(on))
}

impl OutingPlan {
    async fn build(&self, ctx: &Ctx, req: Req) -> CoreResult<Context> {
        let actor = ctx.actor()?;
        let pool = ctx.pool();
        let hid = actor.household_id.as_str();
        let tz = household::get(pool, hid).await?.tz();
        let today = time::local_date(Utc::now(), tz);

        let place = req.place.trim().to_string();
        if !(2..=120).contains(&place.chars().count()) {
            return Err(CoreError::invalid("place", "Name the place in 2 to 120 characters"));
        }
        let on = time::parse_date(req.on.trim()).map_err(|_| CoreError::invalid("on", "Use a date like 2026-11-20"))?;
        if on < today - Duration::days(MAX_PAST_DAYS) || on > today + Duration::days(MAX_AHEAD_DAYS) {
            return Err(CoreError::invalid("on", "Pick a day from 30 days ago to a year ahead"));
        }
        // Household-scoped: another household's student is NotFound.
        let kids = plan::chosen_students(ctx, &req.student_ids).await?;
        let ids: Vec<String> = kids.iter().map(|s| s.id.clone()).collect();
        let names: Vec<String> =
            kids.iter().map(|s| s.display_name.split_whitespace().next().unwrap_or_default().to_string()).collect();

        let mut refs = Refs::default();
        let students: Vec<Value> = kids
            .iter()
            .map(|s| {
                let mut b = student_brief(s);
                b["ref"] = json!(refs.add("s", &s.id));
                b["age"] = json!(s.age_today(tz).max(0));
                b
            })
            .collect();

        // The household's reading books, by title: title and authors only, nothing from the log.
        let book_list: Vec<Value> = books::list(pool, hid, Some("reading"))
            .await?
            .into_iter()
            .filter(|b| !b.title.trim().is_empty())
            .take(MAX_BOOKS)
            .map(|b| {
                let mut v = json!({ "ref": refs.add("k", &b.id), "title": cut(b.title.trim(), 200) });
                if let Some(a) = b.authors.as_deref().map(str::trim).filter(|a| !a.is_empty()) {
                    v["authors"] = json!(cut(a, 200));
                }
                v
            })
            .collect();

        // The family's subjects, by name.
        let subjects: Vec<Value> = courses::list_subjects(pool, hid)
            .await?
            .into_iter()
            .take(MAX_SUBJECTS)
            .map(|s| json!({ "ref": refs.add("sj", &s.id), "name": cut(s.name.trim(), 60) }))
            .collect();

        let prompt = json!({
            "place": place,
            "when": when_text(on, today),
            "students": students,
            "books": book_list,
            "subjects": subjects,
        });
        let keep = Keep { student_ids: ids.clone(), names, place, on, ahead: on > today };
        let keep = serde_json::to_value(keep).map_err(CoreError::internal)?;
        Ok(Context::new(prompt, DataClass::D1, ids, refs).with_keep(keep))
    }
}

#[async_trait]
impl AiFeature for OutingPlan {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        self.build(ctx, req).await
    }

    /// The outing document and a note portfolio page per student. Every id comes from a ref or the
    /// request and every date from the request; a book or subject ref Hearth didn't give, or a
    /// prep-reading line with both (or neither) a book and a topic, refuses the whole answer.
    async fn drafts(&self, ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let k: Keep = serde_json::from_value(c.keep.clone()).map_err(CoreError::internal)?;
        let hid = ctx.actor()?.household_id.clone();
        let list = |name: &str| out[name].as_array().cloned().unwrap_or_default();
        let text = |v: &Value, field: &str| required_text(field, v.as_str().unwrap_or(""));

        let title = text(&out["title"], "title")?;
        let mut goals: Vec<String> = vec![];
        for (i, g) in list("goals").iter().enumerate() {
            goals.push(text(g, &format!("goals[{i}]"))?);
        }
        if goals.is_empty() {
            return Err(CoreError::invalid("goals", "The plan has no goals"));
        }

        let mut reading: Vec<Reading> = vec![];
        for (i, r) in list("prepReading").iter().enumerate() {
            let field = format!("prepReading[{i}]");
            let why = text(&r["why"], &format!("{field}.why"))?;
            match (r["book"].as_str(), r["topic"].as_str()) {
                (Some(b), None) => {
                    let id = c.refs.id("k", b, &format!("{field}.book"))?;
                    // The title comes from the book record, never from the answer.
                    let book = books::get(ctx.pool(), &hid, id).await?;
                    let authors = book.authors.as_deref().map(str::trim).filter(|a| !a.is_empty()).map(str::to_string);
                    reading.push(Reading::Book {
                        id: book.id.clone(),
                        title: book.title.trim().to_string(),
                        authors,
                        why,
                    });
                }
                (None, Some(t)) => {
                    reading.push(Reading::Topic { topic: required_text(&format!("{field}.topic"), t)?, why })
                }
                _ => return Err(CoreError::invalid(field, "Pick one of the family's books or describe a topic")),
            }
        }

        let narration = text(&out["narrationPrompt"], "narrationPrompt")?;
        let caption = text(&out["portfolioCaption"], "portfolioCaption")?;
        let subject = match out["subject"].as_str() {
            None => None,
            Some(r) => Some(c.refs.id("sj", r, "subject")?.to_string()),
        };
        let subject_name = match &subject {
            Some(id) => courses::list_subjects(ctx.pool(), &hid)
                .await?
                .into_iter()
                .find(|s| &s.id == id)
                .map(|s| s.name.trim().to_string()),
            None => None,
        };

        // The document: code's date, names and book titles around the model's words.
        let day = plan::day_label(k.on);
        let on = time::format_date(k.on);
        let mut lines = vec![format!("{} · {day} · For {}", k.place, names_text(&k.names))];
        if let Some(name) = &subject_name {
            lines.push(format!("Subject: {name}"));
        }
        lines.extend([String::new(), "Goals".to_string()]);
        lines.extend(goals.iter().map(|g| format!("- {g}")));
        if !reading.is_empty() {
            lines.extend([String::new(), "Prep reading".to_string()]);
            for r in &reading {
                lines.push(match r {
                    Reading::Book { title, authors: Some(a), why, .. } => format!("- {title} ({a}): {why}"),
                    Reading::Book { title, authors: None, why, .. } => format!("- {title}: {why}"),
                    Reading::Topic { topic, why } => format!("- Look for: {topic}: {why}"),
                });
            }
        }
        lines.extend([String::new(), format!("Afterwards: {narration}")]);

        let mut extra = json!({
            "studentIds": k.student_ids,
            "place": k.place,
            "onDate": on,
            "goals": goals,
            "prepReading": reading.iter().map(|r| match r {
                Reading::Book { id, title, authors, why } => {
                    let mut v = json!({ "bookId": id, "title": title, "why": why });
                    if let Some(a) = authors {
                        v["authors"] = json!(a);
                    }
                    v
                }
                Reading::Topic { topic, why } => json!({ "topic": topic, "why": why }),
            }).collect::<Vec<_>>(),
            "narrationPrompt": narration,
        });
        if let Some(s) = &subject {
            extra["subjectId"] = json!(s);
        }
        let mut all = vec![Proposal::document("outing_plan", &title, &lines.join("\n"), extra)];

        // A note page per student, dated the outing's day; `portfolio.star` files it on accept.
        for sid in &k.student_ids {
            let mut data = json!({ "studentId": sid, "sourceType": "note", "onDate": on, "caption": caption });
            if let Some(s) = &subject {
                data["subjectId"] = json!(s);
            }
            let mut meta = json!({ "summary": format!("Portfolio page: {}, {day}", k.place) });
            if k.ahead {
                meta["afterDate"] = json!(on);
            }
            all.push(Proposal { target_type: "portfolio", target_id: None, op: "create", data, meta });
        }
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;

    use super::*;
    use crate::ai_features::testing::{AiKit, local_today};

    const PLACE: &str = "Natural history museum";
    const TITLE: &str = "Natural history museum visit";
    const CAPTION: &str =
        "Our visit to the natural history museum: what we saw in the fossils hall, and a skeleton sketch to add.";

    /// The subject "Science" (`sj1`).
    async fn science(a: &AiKit) -> String {
        courses::create_subject(
            &a.k.app.pool,
            &a.k.guardian,
            courses::SubjectInput { name: "Science".into(), compliance_subjects: vec![], area: None },
        )
        .await
        .unwrap()
        .id
    }

    fn input(on: NaiveDate, ids: &[&str]) -> Value {
        json!({ "place": PLACE, "on": time::format_date(on), "studentIds": ids })
    }

    /// The S326 Check: the outing lands in the drafts inbox as a document and a portfolio page per
    /// student, with the book's title, the dates and the subject from code; nothing changes before
    /// accept, and the model saw the place as data, refs and titles, never an id or a name.
    #[tokio::test]
    async fn outing_plan_lands_in_the_drafts_inbox() {
        let a = AiKit::new("outing_plan").await;
        let sci = science(&a).await;
        let (k, eli, june) = (&a.k, a.k.eli.as_str(), a.k.june.as_str());
        sqlx::query("UPDATE reading_entry SET notes='private reading note' WHERE id=?")
            .bind(&k.eli_reading)
            .execute(&k.app.pool)
            .await
            .unwrap();
        let on = local_today(k).await + Duration::days(7);
        let day = plan::day_label(on);
        let before = a.live_counts().await;

        let out = a.run(&k.guardian, "outing_plan", input(on, &[eli, june])).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"]);
        let drafts = a.pending("outing_plan").await;
        assert_eq!(drafts.len(), 3, "{drafts:#?}");
        assert_eq!(out["draftIds"].as_array().unwrap().len(), 3);
        assert_eq!(out["summary"], TITLE);
        assert!(drafts.iter().all(|d| d["source"] == "ai" && d["promptVersion"] == "outing_plan@1"));
        let group = &drafts[0]["payload"]["meta"]["groupId"];
        assert!(group.is_string() && drafts.iter().all(|d| d["payload"]["meta"]["groupId"] == *group), "one group");

        // The outing document: the book's title from the book record, the date from the request.
        let doc = &drafts[0];
        assert_eq!((doc["targetType"].as_str(), doc["payload"]["op"].as_str()), (Some("documents"), Some("create")));
        let data = &doc["payload"]["data"];
        assert_eq!(data["kind"], "outing_plan");
        assert_eq!(data["title"], TITLE);
        assert_eq!(data["studentIds"], json!([eli, june]));
        assert_eq!(data["place"], PLACE);
        assert_eq!(data["onDate"], json!(time::format_date(on)));
        assert_eq!(data["subjectId"], json!(sci));
        assert_eq!(data["goals"].as_array().unwrap().len(), 2);
        assert_eq!(
            data["prepReading"],
            json!([
                { "bookId": k.book, "title": "Treasure Island",
                  "why": "A sea story to compare with the ocean fossils hall." },
                { "topic": "A picture book about fossils", "why": "Background before the visit." }
            ])
        );
        assert_eq!(
            data["narrationPrompt"],
            "Tell what you saw first, what surprised you, and one question you still have."
        );
        let body = data["body"].as_str().unwrap();
        for want in [
            format!("{PLACE} · {day} · For Eli and June"),
            "Subject: Science".to_string(),
            "Goals\n- Name three kinds of fossils and where they were found".to_string(),
            "Prep reading\n- Treasure Island: A sea story to compare".to_string(),
            "- Look for: A picture book about fossils: Background before the visit.".to_string(),
            "Afterwards: Tell what you saw first".to_string(),
        ] {
            assert!(body.contains(&want), "{want} not in {body}");
        }

        // A note page per student, dated the outing, for after it.
        let pages: Vec<&Value> = drafts[1..].iter().collect();
        for (page, sid) in pages.iter().zip([eli, june]) {
            assert_eq!(
                (page["targetType"].as_str(), page["payload"]["op"].as_str()),
                (Some("portfolio"), Some("create"))
            );
            assert_eq!(
                page["payload"]["data"],
                json!({ "studentId": sid, "sourceType": "note", "onDate": time::format_date(on),
                        "subjectId": sci, "caption": CAPTION })
            );
            assert_eq!(page["payload"]["meta"]["afterDate"], json!(time::format_date(on)));
            assert_eq!(page["payload"]["meta"]["summary"], json!(format!("Portfolio page: {PLACE}, {day}")));
        }
        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");

        // The model saw the place as data, masked students, refs and titles: no ids, names or notes.
        let sent = a.sent();
        for never in [
            "Eli",
            "June",
            eli,
            june,
            k.book.as_str(),
            sci.as_str(),
            k.guardian.household_id.as_str(),
            "private reading note",
        ] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        let place_fence = r#"<data>\nNatural history museum\n</data>"#;
        let when = format!("When: {day} (in 7 days)");
        for want in [place_fence, &when, "Treasure Island", "Science", "k1", "sj1", "s1", "s2"] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }

        // Accepting the document writes nothing.
        let r = k.guardian("draft.accept", json!({ "id": doc["id"] })).await.unwrap();
        assert_eq!(r["draft"]["status"], "accepted");
        assert_eq!(a.live_counts().await, before);
    }

    /// Accepting a student's page stars a note in their portfolio through `portfolio.star`, on the
    /// outing's day; the other student's page still waits. A past outing's pages aren't marked
    /// "for after".
    #[tokio::test]
    async fn accepting_the_outing_page_stars_a_note() {
        let a = AiKit::new("outing_plan").await;
        let sci = science(&a).await;
        let (k, eli, june) = (&a.k, a.k.eli.as_str(), a.k.june.as_str());
        let on = local_today(k).await - Duration::days(3);
        a.run(&k.guardian, "outing_plan", input(on, &[eli, june])).await.unwrap();
        let drafts = a.pending("outing_plan").await;
        assert_eq!(drafts.len(), 3);
        assert!(drafts.iter().all(|d| d["payload"]["meta"].get("afterDate").is_none()), "the outing has happened");
        let page = drafts.iter().find(|d| d["payload"]["data"]["studentId"] == json!(eli)).unwrap();

        let items = a.count("portfolio_item").await;
        let r = k.guardian("draft.accept", json!({ "id": page["id"] })).await.unwrap();
        assert_eq!(r["draft"]["status"], "accepted");
        assert_eq!(a.count("portfolio_item").await, items + 1);
        let list = k.guardian("portfolio.list", json!({ "studentId": eli })).await.unwrap();
        let item = list.as_array().unwrap().iter().find(|i| i["caption"] == CAPTION).expect("the page is starred");
        assert_eq!(item["onDate"], json!(time::format_date(on)));
        assert_eq!(item["sourceType"], "note");
        assert_eq!(item["subjectId"], json!(sci));
        assert_eq!(item["subjectName"], "Science");
        let june_list = k.guardian("portfolio.list", json!({ "studentId": june })).await.unwrap();
        assert!(june_list.as_array().unwrap().iter().all(|i| i["caption"] != CAPTION), "June's page still waits");
        assert_eq!(a.pending("outing_plan").await.len(), 2);
    }

    /// Prep reading can only pick a book Hearth gave (its title from code) or describe a topic, and
    /// the subject must be one Hearth gave: anything else refuses the whole answer.
    #[tokio::test]
    async fn outing_reading_never_invents_books() {
        let mut a = AiKit::new("outing_plan").await;
        science(&a).await;
        let on = local_today(&a.k).await + Duration::days(7);
        let reply = |reading: Value, subject: Option<&str>| {
            let mut v = json!({ "title": "Museum", "goals": ["See fossils"], "prepReading": [reading],
                                "narrationPrompt": "Tell it back.", "portfolioCaption": "Our visit: what we saw." });
            if let Some(s) = subject {
                v["subject"] = json!(s);
            }
            v
        };
        for (answer, want) in [
            (reply(json!({ "book": "k9", "why": "x" }), None), "output.prepReading[0].book"),
            (reply(json!({ "book": "k1", "topic": "x", "why": "x" }), None), "output.prepReading[0]:"),
            (reply(json!({ "why": "x" }), None), "output.prepReading[0]:"),
            (reply(json!({ "topic": "Fossils", "why": "x" }), Some("sj9")), "output.subject"),
            // Not a book ref at all: the output schema refuses it.
            (reply(json!({ "book": "s1", "why": "x" }), None), "couldn't be used"),
        ] {
            a.mock_with(|m| m.on("outing_plan@1", [MockReply::Json(answer)]));
            let e = a.run(&a.k.guardian, "outing_plan", input(on, &[&a.k.eli])).await.unwrap_err();
            assert!(e.to_string().contains(want), "{want}: {e:?}");
        }
        assert_eq!(a.count("ai_draft").await, 0, "all or nothing");

        // A topic only and no subject: the pages carry no subject.
        a.mock_with(|m| {
            m.on("outing_plan@1", [MockReply::Json(reply(json!({ "topic": "Fossils", "why": "x" }), None))])
        });
        a.run(&a.k.guardian, "outing_plan", input(on, &[&a.k.eli])).await.unwrap();
        let drafts = a.pending("outing_plan").await;
        assert_eq!(drafts.len(), 2);
        assert!(drafts.iter().all(|d| d["payload"]["data"].get("subjectId").is_none()), "{drafts:#?}");
    }

    /// A blank or one-letter place, a bad day, a day more than a year ahead or a month back, or no
    /// student: refused before the model is called.
    #[tokio::test]
    async fn outing_plan_checks_the_request() {
        let a = AiKit::new("outing_plan").await;
        science(&a).await;
        let eli = a.k.eli.as_str();
        let today = local_today(&a.k).await;
        let day = |n: i64| time::format_date(today + Duration::days(n));
        let cases = [
            (json!({ "place": "  ", "on": day(7), "studentIds": [eli] }), "place"),
            (json!({ "place": "Z", "on": day(7), "studentIds": [eli] }), "place"),
            (json!({ "place": PLACE, "on": "next friday", "studentIds": [eli] }), "on"),
            (json!({ "place": PLACE, "on": day(366), "studentIds": [eli] }), "on"),
            (json!({ "place": PLACE, "on": day(-31), "studentIds": [eli] }), "on"),
            (json!({ "place": PLACE, "on": day(7), "studentIds": [] }), "studentIds"),
            (json!({ "place": PLACE, "on": day(7), "studentIds": [eli, eli] }), "studentIds"),
        ];
        for (input, f) in cases {
            let e = a.run(&a.k.guardian, "outing_plan", input.clone()).await.unwrap_err();
            assert!(matches!(&e, CoreError::Invalid { field, .. } if field == f), "{input}: {e:?}");
        }
        // The edges are allowed.
        for n in [-30, 365] {
            a.run(&a.k.guardian, "outing_plan", json!({ "place": PLACE, "on": day(n), "studentIds": [eli] }))
                .await
                .unwrap();
        }
        assert_eq!(a.requests().len(), 2, "only the two good requests reached the model");
    }

    /// Household B's guardian naming A's students is NotFound, and nothing is sent (framework FC4).
    #[tokio::test]
    async fn outing_plan_refuses_another_households_ids() {
        let mut a = AiKit::new("outing_plan").await;
        let b = a.other_household("outing_plan").await;
        let on = local_today(&a.k).await + Duration::days(7);
        let e = a.run(&b, "outing_plan", input(on, &[&a.k.eli])).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// A co-teacher (adult feature) can ask; the plan goes to the guardian's inbox. Students never
    /// reach it.
    #[tokio::test]
    async fn a_coteacher_outing_plan_goes_to_the_guardian() {
        let a = AiKit::new("outing_plan").await;
        science(&a).await;
        let on = local_today(&a.k).await + Duration::days(7);
        let out = a.run(&a.k.coteacher, "outing_plan", input(on, &[&a.k.eli])).await.unwrap();
        assert_eq!((out["status"].as_str(), out["count"].as_i64()), (Some("pending"), Some(2)));
        assert!(out.get("summary").is_none() && out.get("draftIds").is_none(), "{out}");
        let e = a.k.as_student(&a.k.eli, "ai.run", json!({ "feature": "outing_plan", "input": {} })).await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    }
}
