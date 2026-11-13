//! S325 · Unit study builder (`unit_study`, D1, adult): "Build a unit study (AI)" in the week
//! planner. From a theme the guardian types, or a book the household has, the students it is for
//! and a length in weeks, the model proposes a cross-subject unit: a title, an overview and
//! activities across subjects, each in a week of the unit, with minutes and, where it fits one of
//! the students' course units, that unit.
//!
//! The answer becomes pending drafts in one group: a `documents` draft (the unit, rendered by code;
//! accepting it writes nothing) and one `lessons`/`create` draft per unit-linked activity for each
//! chosen student enrolled in that unit's course (checked by `proposals::plan_lesson` exactly as
//! `lesson.create` will check it). Accepted lessons wait in the week planner's Unscheduled tray,
//! where the guardian places them; the model never schedules. Nothing changes until the guardian
//! accepts.
//!
//! The model sees the theme (as data) or the book's title and authors only (no book text is
//! stored, and reading notes are never read), the students' first names (masked by the gateway),
//! grade labels and ages, and their courses with each course's latest units as refs (`c`, `u`,
//! `s`). Never an id. Code checks every unit ref and week number, and builds every lesson.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use async_trait::async_trait;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::{CoreError, CoreResult, books, courses, household, lessons};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::common::{cut, student_brief};
use super::plan;
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::{self, PlanLessonIn, Proposal, at, required_text};
use crate::registry::parse;

pub struct UnitStudy;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("unit_study").expect("unit_study is in FEATURES"));

/// The input schema's `maxItems` for courses and units per course.
const MAX_COURSES: usize = 8;
const MAX_UNITS: usize = 12;
/// The most lesson drafts one unit study may hold.
const MAX_LESSONS: usize = 40;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    /// The theme, in the guardian's words (3 to 200 characters); or
    theme: Option<String>,
    /// one of the household's books (its title and authors are sent, nothing else).
    book_id: Option<String>,
    /// One to four students.
    student_ids: Vec<String>,
    /// How long the unit runs, 1 to 6 weeks.
    weeks: i64,
}

/// A unit the model may link an activity to (never sent).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UnitKeep {
    course_id: String,
    course_title: String,
    unit_title: String,
    /// The chosen students enrolled in the unit's course, in the request's order.
    students: Vec<String>,
}

/// What the mapper needs besides the answer (never sent).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Keep {
    student_ids: Vec<String>,
    /// First names, for the locally stored document only.
    names: Vec<String>,
    weeks: i64,
    theme: Option<String>,
    book_id: Option<String>,
    book_title: Option<String>,
    /// Unit id → its course and the chosen students enrolled in it.
    units: BTreeMap<String, UnitKeep>,
}

/// An activity as code checked it.
struct Activity {
    title: String,
    subject: String,
    week: i64,
    minutes: i64,
    what: String,
    unit: Option<String>,
}

/// "Eli", "Eli and June", "Eli, June and Ada".
fn names_text(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn weeks_text(n: i64) -> String {
    if n == 1 { "1 week".into() } else { format!("{n} weeks") }
}

impl UnitStudy {
    async fn build(&self, ctx: &Ctx, req: Req) -> CoreResult<Context> {
        let actor = ctx.actor()?;
        let pool = ctx.pool();
        let hid = actor.household_id.as_str();

        let theme = req.theme.as_deref().map(str::trim).filter(|t| !t.is_empty());
        let book_id = req.book_id.as_deref().map(str::trim).filter(|b| !b.is_empty());
        if theme.is_some() == book_id.is_some() {
            return Err(CoreError::invalid("theme", "Give a theme or pick a book"));
        }
        if let Some(t) = theme
            && !(3..=200).contains(&t.chars().count())
        {
            return Err(CoreError::invalid("theme", "Describe the theme in 3 to 200 characters"));
        }
        if !(1..=6).contains(&req.weeks) {
            return Err(CoreError::invalid("weeks", "A unit study runs 1 to 6 weeks"));
        }
        // Household-scoped: another household's book is NotFound. Title and authors only.
        let book = match book_id {
            Some(id) => Some(books::get(pool, hid, id).await?),
            None => None,
        };
        // Household-scoped too: another household's student is NotFound.
        let kids = plan::chosen_students(ctx, &req.student_ids).await?;
        let ids: Vec<String> = kids.iter().map(|s| s.id.clone()).collect();
        let names: Vec<String> =
            kids.iter().map(|s| s.display_name.split_whitespace().next().unwrap_or_default().to_string()).collect();
        let tz = household::get(pool, hid).await?.tz();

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

        // The chosen students' courses (each once, in the first student's order), with the chosen
        // students enrolled in each and the course's latest units.
        let subjects: BTreeMap<String, String> =
            courses::list_subjects(pool, hid).await?.into_iter().map(|s| (s.id, s.name)).collect();
        let mut seen: Vec<String> = vec![];
        let mut course_list = vec![];
        for sid in &ids {
            for c in courses::list(pool, hid, Some(sid)).await? {
                if seen.len() < MAX_COURSES && !seen.contains(&c.row.id) {
                    seen.push(c.row.id.clone());
                    course_list.push(c);
                }
            }
        }
        let mut units_keep = BTreeMap::new();
        let mut course_refs = vec![];
        for c in course_list {
            let enrolled: Vec<String> = ids.iter().filter(|s| c.student_ids.contains(s)).cloned().collect();
            let all = lessons::list_units(pool, hid, &c.row.id).await?;
            let latest = &all[all.len().saturating_sub(MAX_UNITS)..];
            let course_ref = refs.add("c", &c.row.id);
            let units: Vec<Value> = latest
                .iter()
                .map(|u| {
                    units_keep.insert(
                        u.id.clone(),
                        UnitKeep {
                            course_id: c.row.id.clone(),
                            course_title: c.row.title.trim().to_string(),
                            unit_title: u.title.trim().to_string(),
                            students: enrolled.clone(),
                        },
                    );
                    json!({ "ref": refs.add("u", &u.id), "title": cut(u.title.trim(), 120) })
                })
                .collect();
            let mut course = json!({
                "ref": course_ref,
                "title": cut(c.row.title.trim(), 120),
                "students": enrolled.iter().map(|s| refs.add("s", s)).collect::<Vec<_>>(),
                "units": units,
            });
            if let Some(name) = c.row.subject_id.as_ref().and_then(|s| subjects.get(s)) {
                course["subject"] = json!(cut(name.trim(), 60));
            }
            course_refs.push(course);
        }

        let topic = match (&book, theme) {
            (Some(b), _) => {
                let mut book = json!({ "title": cut(b.title.trim(), 200) });
                if let Some(a) = b.authors.as_deref().map(str::trim).filter(|a| !a.is_empty()) {
                    book["authors"] = json!(cut(a, 200));
                }
                json!({ "book": book })
            }
            (None, Some(t)) => json!({ "theme": t }),
            (None, None) => unreachable!("checked above"),
        };
        let prompt = json!({
            "weeks": req.weeks.to_string(),
            "topic": topic,
            "students": students,
            "courses": course_refs,
        });
        let keep = Keep {
            student_ids: ids.clone(),
            names,
            weeks: req.weeks,
            theme: theme.map(str::to_string),
            book_id: book.as_ref().map(|b| b.id.clone()),
            book_title: book.as_ref().map(|b| b.title.trim().to_string()),
            units: units_keep,
        };
        let keep = serde_json::to_value(keep).map_err(CoreError::internal)?;
        Ok(Context::new(prompt, DataClass::D1, ids, refs).with_keep(keep))
    }
}

#[async_trait]
impl AiFeature for UnitStudy {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        self.build(ctx, req).await
    }

    /// The unit document and a lesson draft per unit-linked activity for each chosen student in
    /// that unit's course. A unit ref Hearth didn't give or a week past the unit's end refuses the
    /// whole answer.
    async fn drafts(&self, ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let k: Keep = serde_json::from_value(c.keep.clone()).map_err(CoreError::internal)?;
        let text = |v: &Value, field: &str| required_text(field, v.as_str().unwrap_or(""));
        let title = text(&out["title"], "title")?;
        let overview = text(&out["overview"], "overview")?;

        let mut activities: Vec<Activity> = vec![];
        for (i, a) in out["activities"].as_array().into_iter().flatten().enumerate() {
            let f = |name: &str| format!("activities[{i}].{name}");
            let week = a["week"].as_i64().ok_or_else(|| CoreError::invalid(f("week"), "This can't be blank"))?;
            if week < 1 || week > k.weeks {
                return Err(CoreError::invalid(f("week"), format!("This unit runs {}", weeks_text(k.weeks))));
            }
            let minutes =
                a["minutes"].as_i64().ok_or_else(|| CoreError::invalid(f("minutes"), "This can't be blank"))?;
            if !(10..=240).contains(&minutes) {
                return Err(CoreError::invalid(f("minutes"), "Minutes are 10 to 240"));
            }
            let unit = match a["unit"].as_str() {
                None => None,
                Some(r) => Some(c.refs.id("u", r, &f("unit"))?.to_string()),
            };
            activities.push(Activity {
                title: text(&a["title"], &f("title"))?,
                subject: text(&a["subject"], &f("subject"))?,
                week,
                minutes,
                what: text(&a["what"], &f("what"))?,
                unit,
            });
        }
        if activities.is_empty() {
            return Err(CoreError::invalid("activities", "The unit has no activities"));
        }

        // A lesson per unit-linked activity, for each chosen student in that unit's course.
        let mut lessons = vec![];
        for (i, a) in activities.iter().enumerate() {
            let Some(unit) = &a.unit else { continue };
            let u = k.units.get(unit).ok_or_else(|| CoreError::internal("a unit ref without a unit"))?;
            for sid in &u.students {
                if lessons.len() == MAX_LESSONS {
                    return Err(CoreError::invalid("activities", "Too many lessons for one unit study"));
                }
                let l = PlanLessonIn {
                    unit_id: unit.clone(),
                    title: a.title.clone(),
                    student_id: Some(sid.clone()),
                    objectives: Some(a.what.clone()),
                    est_minutes: Some(a.minutes),
                };
                let p = proposals::plan_lesson(ctx, Some(&u.course_id), l, json!({}))
                    .await
                    .map_err(|e| at("activities", i, e))?;
                lessons.push(p);
            }
        }

        // The document: the model's words, arranged by week by code.
        activities.sort_by_key(|a| a.week);
        let about = match (&k.theme, &k.book_title) {
            (_, Some(b)) => format!("Built around the book {b}"),
            (Some(t), None) => format!("Built around {t}"),
            (None, None) => String::new(),
        };
        let mut lines =
            vec![overview, String::new(), format!("For {} · {}", names_text(&k.names), weeks_text(k.weeks)), about];
        for week in 1..=k.weeks {
            let in_week: Vec<&Activity> = activities.iter().filter(|a| a.week == week).collect();
            if in_week.is_empty() {
                continue;
            }
            lines.extend([String::new(), format!("Week {week}")]);
            for a in in_week {
                let mut l = format!("- {} ({}, {} min): {}", a.title, a.subject, a.minutes, a.what);
                if let Some(u) = a.unit.as_ref().and_then(|u| k.units.get(u)) {
                    l.push_str(&format!(" Lesson in {}: {}.", u.course_title, u.unit_title));
                }
                lines.push(l);
            }
        }
        let mut extra = json!({
            "studentIds": k.student_ids,
            "weeks": k.weeks,
            "activities": activities.iter().map(|a| {
                let mut v = json!({ "title": a.title, "subject": a.subject, "week": a.week,
                                    "minutes": a.minutes, "what": a.what });
                if let Some(u) = &a.unit {
                    v["unitId"] = json!(u);
                }
                v
            }).collect::<Vec<_>>(),
        });
        if let Some(b) = &k.book_id {
            extra["bookId"] = json!(b);
        }
        if let Some(t) = &k.theme {
            extra["theme"] = json!(t);
        }
        let mut all = vec![Proposal::document("unit_study", &title, &lines.join("\n"), extra)];
        all.extend(lessons);
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;

    use super::*;
    use crate::ai_features::testing::AiKit;

    const TITLE: &str = "The sea: a two-week unit";

    fn theme(ids: &[&str]) -> Value {
        json!({ "theme": "The sea", "studentIds": ids, "weeks": 2 })
    }

    /// The S325 Check: the unit lands in the drafts inbox as a document and a lesson draft for the
    /// unit-linked activity; nothing changes before accept, and accepting the lesson creates it
    /// through `lesson.create`, ready in the Unscheduled tray.
    #[tokio::test]
    async fn unit_study_lands_in_the_drafts_inbox() {
        let a = AiKit::new("unit_study").await;
        let (k, eli) = (&a.k, a.k.eli.as_str());
        let before = a.live_counts().await;

        let out = a.run(&k.guardian, "unit_study", theme(&[eli])).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"]);
        let drafts = a.pending("unit_study").await;
        assert_eq!(drafts.len(), 2, "{drafts:#?}");
        assert_eq!(out["draftIds"].as_array().unwrap().len(), 2);
        assert!(drafts.iter().all(|d| d["source"] == "ai" && d["promptVersion"] == "unit_study@1"));
        let group = &drafts[0]["payload"]["meta"]["groupId"];
        assert!(group.is_string() && drafts[1]["payload"]["meta"]["groupId"] == *group, "one group");

        // The unit document: the model's words, arranged by week by code.
        let doc = &drafts[0];
        assert_eq!((doc["targetType"].as_str(), doc["payload"]["op"].as_str()), (Some("documents"), Some("create")));
        let data = &doc["payload"]["data"];
        assert_eq!(data["kind"], "unit_study");
        assert_eq!(data["title"], TITLE);
        assert_eq!(data["studentIds"], json!([eli]));
        assert_eq!(data["theme"], "The sea");
        assert_eq!(data["weeks"], 2);
        assert!(data.get("bookId").is_none());
        let acts = data["activities"].as_array().unwrap();
        assert_eq!(acts.len(), 3);
        assert_eq!(acts[2]["unitId"], json!(k.unit));
        assert!(acts[0].get("unitId").is_none());
        let body = data["body"].as_str().unwrap();
        for want in [
            "A two-week unit for Eli built around the sea",
            "For Eli · 2 weeks",
            "Built around The sea",
            "Week 1\n- Map the voyage (Geography, 40 min): Trace a voyage route",
            "Week 2\n- Scale a ship (Math, 45 min): Use a ratio to scale a ship's length down to a drawing. Lesson in Math 5: Ratios.",
        ] {
            assert!(body.contains(want), "{want} not in {body}");
        }

        // The lesson, for Eli in Ratios: the activity's title, what and minutes.
        let lesson = &drafts[1];
        assert_eq!(
            (lesson["targetType"].as_str(), lesson["payload"]["op"].as_str()),
            (Some("lessons"), Some("create"))
        );
        assert_eq!(
            lesson["payload"]["data"],
            json!({ "unitId": k.unit, "title": "Scale a ship", "studentId": eli,
                    "objectives": "Use a ratio to scale a ship's length down to a drawing.", "estMinutes": 45 })
        );
        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");

        // The model saw the theme as data, the student masked, refs and titles: no ids or names.
        let sent = a.sent();
        for never in
            ["Eli", "June", eli, k.june.as_str(), k.course.as_str(), k.unit.as_str(), k.guardian.household_id.as_str()]
        {
            assert!(!sent.contains(never), "{never} was sent");
        }
        // `sent()` is the request as JSON (a newline reads `\n`); the data fence turns ``` into '''.
        let theme_fence = r#"<data>\n'''json\n{\n  \"theme\": \"The sea\"\n}\n'''\n</data>"#;
        for want in [theme_fence, "Student A", "Math 5", "Ratios", "u1", "c1", "s1"] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }

        // Accepting the lesson creates it through `lesson.create`; it waits in the tray.
        let lessons_before = a.count("lesson").await;
        let r = k.guardian("draft.accept", json!({ "id": lesson["id"] })).await.unwrap();
        assert_eq!(r["draft"]["status"], "accepted");
        assert_eq!(a.count("lesson").await, lessons_before + 1);
        let made =
            hearth_core::lessons::get(&k.app.pool, &k.guardian.household_id, r["result"]["id"].as_str().unwrap())
                .await
                .unwrap();
        assert_eq!(
            (made.unit_id.as_str(), made.student_id.as_deref(), made.est_minutes),
            (k.unit.as_str(), Some(eli), Some(45))
        );
        let tray = k.guardian("schedule.unscheduled", json!({})).await.unwrap();
        assert!(tray.to_string().contains(&made.id), "the lesson waits in the Unscheduled tray: {tray}");

        // Accepting the document writes nothing.
        let before = a.live_counts().await;
        let r = k.guardian("draft.accept", json!({ "id": doc["id"] })).await.unwrap();
        assert_eq!(r["draft"]["status"], "accepted");
        assert_eq!(a.live_counts().await, before);
        assert!(a.pending("unit_study").await.is_empty());
    }

    /// From a book: only its title (and authors) reach the model, never a reading note.
    #[tokio::test]
    async fn unit_study_from_a_book_sends_title_only() {
        let a = AiKit::new("unit_study").await;
        let k = &a.k;
        sqlx::query("UPDATE reading_entry SET notes='private reading note' WHERE id=?")
            .bind(&k.eli_reading)
            .execute(&k.app.pool)
            .await
            .unwrap();
        sqlx::query("UPDATE book SET authors='Robert Louis Stevenson' WHERE id=?")
            .bind(&k.book)
            .execute(&k.app.pool)
            .await
            .unwrap();
        a.run(&k.guardian, "unit_study", json!({ "bookId": k.book, "studentIds": [k.eli], "weeks": 2 })).await.unwrap();
        let sent = a.sent();
        // The topic's own data fence holds the book's title and authors.
        let book = sent.find(r#"\"book\""#).expect("the book is sent");
        let open = sent[..book].rfind("<data>").expect("inside a data fence");
        let close = book + sent[book..].find("</data>").unwrap();
        assert!(!sent[open..book].contains("</data>"), "the book is inside the fence: {sent}");
        let fence = &sent[open..close];
        assert!(fence.contains("Treasure Island") && fence.contains("Robert Louis Stevenson"), "{fence}");
        assert!(!sent.contains(r#"\"theme\""#), "{sent}");
        assert!(!sent.contains("private reading note") && !sent.contains(&k.book), "{sent}");
        let drafts = a.pending("unit_study").await;
        let data = &drafts[0]["payload"]["data"];
        assert_eq!(data["bookId"], json!(k.book));
        assert!(data.get("theme").is_none());
        assert!(data["body"].as_str().unwrap().contains("Built around the book Treasure Island"));
    }

    /// Exactly one of a theme or a book, a sensible theme and 1 to 6 weeks; all refused before the
    /// model is called.
    #[tokio::test]
    async fn unit_study_needs_a_theme_or_a_book() {
        let a = AiKit::new("unit_study").await;
        let (eli, book) = (a.k.eli.as_str(), a.k.book.as_str());
        let cases = [
            (
                json!({ "theme": "The sea", "bookId": book, "studentIds": [eli], "weeks": 2 }),
                "theme",
                "Give a theme or pick a book",
            ),
            (json!({ "studentIds": [eli], "weeks": 2 }), "theme", "Give a theme or pick a book"),
            (json!({ "theme": "  ", "studentIds": [eli], "weeks": 2 }), "theme", "Give a theme or pick a book"),
            (
                json!({ "theme": "ab", "studentIds": [eli], "weeks": 2 }),
                "theme",
                "Describe the theme in 3 to 200 characters",
            ),
            (json!({ "theme": "The sea", "studentIds": [eli], "weeks": 0 }), "weeks", "A unit study runs 1 to 6 weeks"),
            (json!({ "theme": "The sea", "studentIds": [eli], "weeks": 7 }), "weeks", "A unit study runs 1 to 6 weeks"),
            (json!({ "theme": "The sea", "studentIds": [], "weeks": 2 }), "studentIds", "Pick one to four students"),
        ];
        for (input, f, m) in cases {
            let e = a.run(&a.k.guardian, "unit_study", input).await.unwrap_err();
            assert!(matches!(&e, CoreError::Invalid { field, message } if field == f && message == m), "{m}: {e:?}");
        }
        assert!(a.sent().is_empty() && a.requests().is_empty(), "the model is never called");
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// Both children are in Math 5, so the unit-linked activity becomes a lesson draft for each.
    #[tokio::test]
    async fn unit_study_lessons_go_to_each_enrolled_student() {
        let a = AiKit::new("unit_study").await;
        let (eli, june) = (a.k.eli.as_str(), a.k.june.as_str());
        a.run(&a.k.guardian, "unit_study", theme(&[eli, june])).await.unwrap();
        let drafts = a.pending("unit_study").await;
        assert_eq!(drafts.len(), 3, "{drafts:#?}");
        let lessons: Vec<&Value> = drafts.iter().filter(|d| d["targetType"] == "lessons").collect();
        let who: Vec<&Value> = lessons.iter().map(|d| &d["payload"]["data"]["studentId"]).collect();
        assert_eq!(who, [&json!(eli), &json!(june)]);
        assert!(lessons.iter().all(|d| d["payload"]["data"]["unitId"] == json!(a.k.unit)));
        assert_eq!(drafts[0]["payload"]["data"]["studentIds"], json!([eli, june]));
        // One course, listed once, with both students in it.
        let sent = a.sent();
        assert_eq!(sent.matches("Math 5").count(), 1, "{sent}");
    }

    /// A week past the unit's end, or a unit ref Hearth didn't give, refuses the whole answer.
    #[tokio::test]
    async fn unit_study_refuses_a_week_outside_the_unit() {
        let mut a = AiKit::new("unit_study").await;
        let act = |week: i64, unit: Option<&str>| {
            let mut v = json!({ "title": "Scale a ship", "subject": "Math", "week": week, "minutes": 45,
                                "what": "Use a ratio." });
            if let Some(u) = unit {
                v["unit"] = json!(u);
            }
            v
        };
        for (activity, want) in [
            (act(5, None), "output.activities[1].week: This unit runs 2 weeks"),
            (act(1, Some("u9")), "output.activities[1].unit"),
        ] {
            let reply =
                json!({ "title": "The sea", "overview": "A unit.", "activities": [act(1, Some("u1")), activity] });
            a.mock_with(|m| m.on("unit_study@1", [MockReply::Json(reply)]));
            let e = a.run(&a.k.guardian, "unit_study", theme(&[&a.k.eli])).await.unwrap_err();
            assert!(e.to_string().contains(want), "{want}: {e:?}");
        }
        assert_eq!(a.count("ai_draft").await, 0, "all or nothing");
    }

    /// Household B's guardian naming A's book (with B's own student) is NotFound, and nothing is
    /// sent (framework FC4).
    #[tokio::test]
    async fn unit_study_refuses_another_households_ids() {
        let mut a = AiKit::new("unit_study").await;
        let b = a.other_household("unit_study").await;
        let zed = hearth_core::students::list(&a.k.app.pool, &b.household_id, false).await.unwrap()[0].id.clone();
        for input in [
            json!({ "bookId": a.k.book, "studentIds": [zed], "weeks": 2 }),
            json!({ "theme": "The sea", "studentIds": [a.k.eli], "weeks": 2 }),
        ] {
            let e = a.run(&b, "unit_study", input).await.unwrap_err();
            assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        }
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// A co-teacher (adult feature) can ask; the unit goes to the guardian's inbox. Students never
    /// reach it.
    #[tokio::test]
    async fn a_coteacher_unit_study_goes_to_the_guardian() {
        let a = AiKit::new("unit_study").await;
        let out = a.run(&a.k.coteacher, "unit_study", theme(&[&a.k.eli])).await.unwrap();
        assert_eq!((out["status"].as_str(), out["count"].as_i64()), (Some("pending"), Some(2)));
        assert!(out.get("summary").is_none() && out.get("draftIds").is_none(), "{out}");
        let e = a.k.as_student(&a.k.eli, "ai.run", json!({ "feature": "unit_study", "input": {} })).await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    }
}
