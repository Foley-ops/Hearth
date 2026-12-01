//! S324 · Project planner (`project_plan`, D1, adult): "Plan a project (AI)" in the week planner.
//! From the guardian's idea, the students it is for and a date range, the model proposes a title,
//! a summary, milestones, a materials list, how the project maps to the family's subjects, and work
//! sessions.
//!
//! The answer becomes two pending drafts in one group: a `documents` draft (the plan, rendered by
//! code; accepting it writes nothing) and, when there are sessions, one `schedule`/`batch` draft
//! that creates a block per session in every chosen student's lane (all or none, ADR-119). Nothing
//! changes until the guardian accepts.
//!
//! The model sees only what Settings → AI promises for this feature, "Project idea and calendar
//! only": the idea (as data), how many students, the school days in the range (`d` refs), the
//! school day's hours, the shared block categories (`g`) and the family's subject names (`sj`).
//! Never a student's name, grade or age, and never an id. It picks refs and writes words, local
//! `HH:MM` starts and minutes; code turns each ref into a date or record, checks every start
//! against the school day, allows at most three sessions a week, and checks each block as
//! `schedule.createBlock` will.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

use async_trait::async_trait;
use chrono::{Datelike, Duration, NaiveDate, Utc};
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::terms::{self, SchoolCalendar};
use hearth_core::{CoreError, CoreResult, categories, courses, household, time};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::common::cut;
use super::plan;
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::{self, AddBlock, Change, Proposal, at, required_text};
use crate::registry::parse;

pub struct ProjectPlan;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("project_plan").expect("project_plan is in FEATURES"));

/// The longest range a project may span, in days after its first day.
const MAX_SPAN_DAYS: i64 = 90;
/// The input schema's `maxItems`.
const MAX_DAYS: usize = 65;
const MAX_CATEGORIES: usize = 10;
const MAX_SUBJECTS: usize = 20;
/// The most sessions one (ISO) week may hold.
const MAX_PER_WEEK: usize = 3;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    /// The guardian's idea, in their words (3 to 500 characters).
    idea: String,
    /// One to four students; every session gets a lane for each.
    student_ids: Vec<String>,
    /// The range to plan in (`YYYY-MM-DD`): today or later, at most 90 days long.
    from: String,
    to: String,
}

/// What the mapper turns refs into (never sent).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Keep {
    student_ids: Vec<String>,
    /// First names, for the locally stored document only.
    names: Vec<String>,
    from: NaiveDate,
    to: NaiveDate,
    /// Subject id → name.
    subjects: BTreeMap<String, String>,
}

/// A session as code checked it.
struct Session {
    date: NaiveDate,
    hm: String,
    minutes: i64,
    title: String,
    milestone: Option<usize>,
    start_at: String,
    proposal: Proposal,
}

/// "Eli", "Eli and June", "Eli, June and Ada".
fn names_text(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn date_of(text: &str, field: &str) -> CoreResult<NaiveDate> {
    time::parse_date(text.trim()).map_err(|_| CoreError::invalid(field, "Use a date like 2026-11-16"))
}

impl ProjectPlan {
    async fn build(&self, ctx: &Ctx, req: Req) -> CoreResult<Context> {
        let actor = ctx.actor()?;
        let pool = ctx.pool();
        let hid = actor.household_id.as_str();
        let h = household::get(pool, hid).await?;
        let today = time::local_date(Utc::now(), h.tz());

        let idea = req.idea.trim().to_string();
        if !(3..=500).contains(&idea.chars().count()) {
            return Err(CoreError::invalid("idea", "Describe the project in 3 to 500 characters"));
        }
        let from = date_of(&req.from, "from")?;
        let to = date_of(&req.to, "to")?;
        if from < today {
            return Err(CoreError::invalid("from", "Start today or later"));
        }
        if to < from {
            return Err(CoreError::invalid("to", "End on or after the first day"));
        }
        if to > from + Duration::days(MAX_SPAN_DAYS) {
            return Err(CoreError::invalid("to", "Plan at most 90 days"));
        }
        // Household-scoped: another household's student is NotFound.
        let kids = plan::chosen_students(ctx, &req.student_ids).await?;
        let ids: Vec<String> = kids.iter().map(|s| s.id.clone()).collect();
        let names: Vec<String> =
            kids.iter().map(|s| s.display_name.split_whitespace().next().unwrap_or_default().to_string()).collect();

        let mut refs = Refs::default();
        // School days in the range, by the household's terms up to the last term's end, weekdays
        // after it (planning C10).
        let term_list = terms::list(pool, hid).await?;
        let cal = SchoolCalendar::from_terms(&term_list)?;
        let last = plan::last_term_end(&term_list);
        let days: Vec<Value> = from
            .iter_days()
            .take_while(|d| *d <= to)
            .filter(|d| plan::school_day(&cal, last, *d))
            .take(MAX_DAYS)
            .map(|d| json!({ "ref": refs.add("d", &time::format_date(d)), "label": plan::day_label(d) }))
            .collect();
        if days.is_empty() {
            return Err(CoreError::invalid("to", "No school days in that range"));
        }

        // The shared categories (a project is shared work), without Meals and Appointment.
        let cats: Vec<Value> = categories::list(pool, hid)
            .await?
            .into_iter()
            .filter(|c| c.student_id.is_none() && c.kind != "meal" && c.kind != "appointment")
            .take(MAX_CATEGORIES)
            .map(|c| json!({ "ref": refs.add("g", &c.id), "label": cut(c.label.trim(), 60), "kind": cut(&c.kind, 20) }))
            .collect();

        // The family's subjects, by name.
        let mut subject_names = BTreeMap::new();
        let mut subjects: Vec<Value> = vec![];
        for s in courses::list_subjects(pool, hid).await?.into_iter().take(MAX_SUBJECTS) {
            subjects.push(json!({ "ref": refs.add("sj", &s.id), "name": cut(s.name.trim(), 60) }));
            subject_names.insert(s.id, s.name.trim().to_string());
        }

        let prompt = json!({
            "idea": idea,
            "learners": ids.len().to_string(),
            "dayWindow": format!("{} to {}", plan::clock(&h.day_start), plan::clock(&h.day_end)),
            "days": days,
            "categories": cats,
            "subjects": subjects,
        });
        let keep = Keep { student_ids: ids.clone(), names, from, to, subjects: subject_names };
        let keep = serde_json::to_value(keep).map_err(CoreError::internal)?;
        Ok(Context::new(prompt, DataClass::D1, ids, refs).with_keep(keep))
    }
}

#[async_trait]
impl AiFeature for ProjectPlan {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        self.build(ctx, req).await
    }

    /// The plan document and, when there are sessions, the sessions as one batch. Every date comes
    /// from a day ref, every id from a ref or the request; a ref Hearth didn't give, a time outside
    /// the school day, a fourth session in a week or a milestone that doesn't exist refuses the
    /// whole answer.
    async fn drafts(&self, ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let k: Keep = serde_json::from_value(c.keep.clone()).map_err(CoreError::internal)?;
        let hid = ctx.actor()?.household_id.clone();
        let h = household::get(ctx.pool(), &hid).await?;
        let list = |name: &str| out[name].as_array().cloned().unwrap_or_default();
        let day = |r: &Value, field: &str| -> CoreResult<NaiveDate> {
            time::parse_date(c.refs.id("d", r.as_str().unwrap_or(""), field)?)
        };
        let text = |v: &Value, field: &str| required_text(field, v.as_str().unwrap_or(""));

        let title = text(&out["title"], "title")?;
        let summary = text(&out["summary"], "summary")?;

        let mut milestones: Vec<(String, NaiveDate)> = vec![];
        for (i, m) in list("milestones").iter().enumerate() {
            let t = text(&m["title"], &format!("milestones[{i}].title"))?;
            milestones.push((t, day(&m["due"], &format!("milestones[{i}].due"))?));
        }

        let mut materials: Vec<String> = vec![];
        for (i, m) in list("materials").iter().enumerate() {
            materials.push(text(m, &format!("materials[{i}]"))?);
        }

        let mut seen: HashSet<String> = HashSet::new();
        let mut subjects: Vec<(String, String, String)> = vec![];
        for (i, s) in list("subjects").iter().enumerate() {
            let field = format!("subjects[{i}].subject");
            let id = c.refs.id("sj", s["subject"].as_str().unwrap_or(""), &field)?.to_string();
            if !seen.insert(id.clone()) {
                return Err(CoreError::invalid(field, "One line per subject"));
            }
            let name = k.subjects.get(&id).cloned().ok_or_else(|| CoreError::internal("unknown subject"))?;
            subjects.push((id, name, text(&s["how"], &format!("subjects[{i}].how"))?));
        }

        let mut per_week: HashMap<(i32, u32), usize> = HashMap::new();
        let mut sessions: Vec<Session> = vec![];
        for (i, s) in list("sessions").iter().enumerate() {
            let f = |name: &str| format!("sessions[{i}].{name}");
            let date = day(&s["day"], &f("day"))?;
            let minutes =
                s["minutes"].as_i64().ok_or_else(|| CoreError::invalid(f("minutes"), "This can't be blank"))?;
            if !(15..=180).contains(&minutes) {
                return Err(CoreError::invalid(f("minutes"), "Minutes are 15 to 180"));
            }
            let category = c.refs.id("g", s["category"].as_str().unwrap_or(""), &f("category"))?.to_string();
            let milestone = match &s["milestone"] {
                Value::Null => None,
                v => match v.as_u64() {
                    Some(n) if n >= 1 && n as usize <= milestones.len() => Some(n as usize),
                    _ => return Err(CoreError::invalid(f("milestone"), "There is no such milestone")),
                },
            };
            let week = date.iso_week();
            let n = per_week.entry((week.year(), week.week())).or_insert(0);
            *n += 1;
            if *n > MAX_PER_WEEK {
                return Err(CoreError::invalid(f("day"), "More than three sessions that week"));
            }
            let title = text(&s["title"], &f("title"))?;
            let hm = plan::school_time(&h, &f("start"), s["start"].as_str().unwrap_or(""), minutes)?;
            let start_at = plan::utc_start(date, &hm, &h)?;
            let add = AddBlock {
                title: title.clone(),
                category_id: category,
                start_at: start_at.clone(),
                duration_min: minutes,
                student_ids: k.student_ids.clone(),
                together: false,
                lesson_id: None,
                assignment_id: None,
                pinned: false,
                notes: None,
            };
            let proposal =
                proposals::schedule_change(ctx, &hid, Change::Add(add)).await.map_err(|e| at("sessions", i, e))?;
            sessions.push(Session { date, hm, minutes, title, milestone, start_at, proposal });
        }
        sessions.sort_by(|a, b| a.start_at.cmp(&b.start_at));

        // The document: code's dates and times around the model's words.
        let mut lines = vec![
            summary,
            String::new(),
            format!("For {} · {} to {}", names_text(&k.names), plan::day_label(k.from), plan::day_label(k.to)),
        ];
        if !milestones.is_empty() {
            lines.extend([String::new(), "Milestones".to_string()]);
            lines.extend(milestones.iter().map(|(t, d)| format!("- {} · {t}", plan::day_label(*d))));
        }
        if !materials.is_empty() {
            lines.extend([String::new(), "Materials".to_string()]);
            lines.extend(materials.iter().map(|m| format!("- {m}")));
        }
        if !subjects.is_empty() {
            lines.extend([String::new(), "Subjects".to_string()]);
            lines.extend(subjects.iter().map(|(_, name, how)| format!("- {name}: {how}")));
        }
        if !sessions.is_empty() {
            lines.extend([String::new(), "Sessions".to_string()]);
            for s in &sessions {
                let mut l =
                    format!("- {} · {} · {} min · {}", plan::day_label(s.date), plan::clock(&s.hm), s.minutes, s.title);
                if let Some(m) = s.milestone {
                    l.push_str(&format!(" (milestone {m}: {})", milestones[m - 1].0));
                }
                lines.push(l);
            }
        }
        let extra = json!({
            "studentIds": k.student_ids,
            "milestones": milestones.iter().map(|(t, d)| json!({ "title": t, "due": time::format_date(*d) })).collect::<Vec<_>>(),
            "materials": materials,
            "subjects": subjects.iter().map(|(id, name, how)| json!({ "subjectId": id, "name": name, "how": how })).collect::<Vec<_>>(),
            "from": time::format_date(k.from),
            "to": time::format_date(k.to),
        });
        let mut all = vec![Proposal::document("project_plan", &title, &lines.join("\n"), extra)];

        if let (Some(first), Some(last)) = (sessions.first(), sessions.last()) {
            let n = sessions.len();
            let when = if n == 1 {
                plan::day_label(first.date)
            } else {
                format!("{} to {}", plan::day_label(first.date), plan::day_label(last.date))
            };
            let summary = format!("{title}: {n} {}, {when}", if n == 1 { "session" } else { "sessions" });
            let parts = sessions.into_iter().map(|s| s.proposal).collect();
            all.push(plan::batch(&summary, parts, json!({ "studentIds": k.student_ids })));
        }
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;

    use super::*;
    use crate::ai_features::testing::{AiKit, local_today};

    /// The guardian's idea names both children: the gateway masks them like any other name.
    const IDEA: &str = "Build a birdhouse with Eli and June and measure every piece";
    const TITLE: &str = "Build a birdhouse and measure it";

    struct Setup {
        /// Next week's Monday: the range's first day.
        monday: NaiveDate,
        /// The subject "Math" (`sj1`).
        math: String,
        /// "Life skills & outdoor" (`g2`).
        life: String,
    }

    async fn setup(a: &AiKit) -> Setup {
        let k = &a.k;
        let monday = time::week_start(local_today(k).await) + Duration::days(7);
        let math = courses::create_subject(
            &k.app.pool,
            &k.guardian,
            courses::SubjectInput { name: "Math".into(), compliance_subjects: vec![], area: None },
        )
        .await
        .unwrap()
        .id;
        let life = categories::by_key(&k.app.pool, &k.guardian.household_id, "life").await.unwrap().id;
        Setup { monday, math, life }
    }

    fn input(s: &Setup, ids: &[&str]) -> Value {
        json!({ "idea": IDEA, "studentIds": ids, "from": time::format_date(s.monday),
                "to": time::format_date(s.monday + Duration::days(11)) })
    }

    async fn hh(a: &AiKit) -> hearth_core::household::Household {
        household::get(&a.k.app.pool, &a.k.guardian.household_id).await.unwrap()
    }

    /// The S324 Check: the plan lands in the drafts inbox as a document and one batch of sessions,
    /// with dates, lanes and UTC starts from code; nothing changes before accept, and the model saw
    /// only the idea and the calendar.
    #[tokio::test]
    async fn project_plan_lands_in_the_drafts_inbox() {
        let a = AiKit::new("project_plan").await;
        let s = setup(&a).await;
        let h = hh(&a).await;
        let (k, eli, june) = (&a.k, a.k.eli.as_str(), a.k.june.as_str());
        let before = (a.live_counts().await, a.count("block_lane").await);

        let out = a.run(&k.guardian, "project_plan", input(&s, &[eli, june])).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"]);
        let drafts = a.pending("project_plan").await;
        assert_eq!(drafts.len(), 2, "{drafts:#?}");
        assert_eq!(out["draftIds"].as_array().unwrap().len(), 2);
        assert!(drafts.iter().all(|d| d["source"] == "ai" && d["promptVersion"] == "project_plan@1"));
        let group = &drafts[0]["payload"]["meta"]["groupId"];
        assert!(group.is_string() && drafts[1]["payload"]["meta"]["groupId"] == *group, "one group");

        // The plan document: dates from the day refs, the subject from its ref, words from the model.
        let doc = &drafts[0];
        assert_eq!(doc["targetType"], "documents");
        let data = &doc["payload"]["data"];
        assert_eq!(data["kind"], "project_plan");
        assert_eq!(data["title"], TITLE);
        assert_eq!(data["studentIds"], json!([eli, june]));
        let tue = s.monday + Duration::days(1);
        let fri = s.monday + Duration::days(4);
        let last = s.monday + Duration::days(11);
        assert_eq!(
            data["milestones"],
            json!([{ "title": "Design and measurements done", "due": time::format_date(tue) },
                   { "title": "Birdhouse assembled", "due": time::format_date(fri) }])
        );
        assert_eq!(data["materials"].as_array().unwrap().len(), 4);
        assert_eq!(
            data["subjects"],
            json!([{ "subjectId": s.math, "name": "Math",
                     "how": "Measuring lengths and angles and recording them in a table." }])
        );
        assert_eq!(data["from"], json!(time::format_date(s.monday)));
        assert_eq!(data["to"], json!(time::format_date(last)));
        let body = data["body"].as_str().unwrap();
        for want in [
            "The students design, cut and assemble a birdhouse".to_string(),
            format!("For Eli and June · {} to {}", plan::day_label(s.monday), plan::day_label(last)),
            format!("- {} · Design and measurements done", plan::day_label(tue)),
            "- Pine board".to_string(),
            "- Math: Measuring lengths".to_string(),
            format!(
                "- {} · 10:00 · 60 min · Birdhouse: assemble (milestone 2: Birdhouse assembled)",
                plan::day_label(fri)
            ),
        ] {
            assert!(body.contains(&want), "{want} not in {body}");
        }

        // The sessions: one batch, a block per session in both children's lanes.
        let batch = &drafts[1];
        assert_eq!((batch["targetType"].as_str(), batch["payload"]["op"].as_str()), (Some("schedule"), Some("batch")));
        let changes = batch["payload"]["data"]["changes"].as_array().unwrap();
        assert_eq!(changes.len(), 3);
        for (c, offset) in changes.iter().zip([0, 2, 4]) {
            assert_eq!(c["op"], "create");
            assert_eq!(c["data"]["studentIds"], json!([eli, june]));
            assert_eq!(c["data"]["categoryId"], json!(s.life));
            assert_eq!(c["data"]["durationMin"], 60);
            let start = plan::utc_start(s.monday + Duration::days(offset), "10:00", &h).unwrap();
            assert_eq!(c["data"]["startAt"], json!(start));
            assert!(c["data"].get("lessonId").is_none() && c["data"].get("assignmentId").is_none());
        }
        assert_eq!(
            batch["payload"]["meta"]["summary"],
            json!(format!("{TITLE}: 3 sessions, {} to {}", plan::day_label(s.monday), plan::day_label(fri)))
        );
        assert_eq!(batch["payload"]["meta"]["changes"][0]["after"]["title"], "Birdhouse: design and measure");

        assert_eq!((a.live_counts().await, a.count("block_lane").await), before, "a pending draft changes nothing");

        // The model saw the idea (as data, names masked) and the calendar: no names, ids or dates.
        let sent = a.sent();
        for never in [
            "Eli",
            "June",
            eli,
            june,
            s.math.as_str(),
            s.life.as_str(),
            k.guardian.household_id.as_str(),
            "Meals",
            "Appointment",
        ] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        assert!(!sent.contains(&time::format_date(s.monday)), "no dates");
        for want in [
            // `sent()` is the request as JSON, so a newline reads `\n`.
            r"<data>\nBuild a birdhouse with Student ",
            r"measure every piece\n</data>",
            "Number of students: 2",
            "d1",
            "g2",
            "sj1",
            "Life skills",
            "8:00 to 15:00",
        ] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }
        let fixture =
            std::fs::read_to_string(crate::ai_features::testing::fixtures("project_plan").join("project_plan_1.json"))
                .unwrap();
        assert!(!regex::Regex::new(r"\d{4}-\d{2}-\d{2}").unwrap().is_match(&fixture), "no dates");
    }

    /// Accepting the sessions creates the three blocks through `schedule.createBlock`, each in both
    /// children's lanes; accepting the document writes nothing.
    #[tokio::test]
    async fn accepting_project_sessions_creates_the_blocks() {
        let a = AiKit::new("project_plan").await;
        let s = setup(&a).await;
        a.run(&a.k.guardian, "project_plan", input(&s, &[&a.k.eli, &a.k.june])).await.unwrap();
        let drafts = a.pending("project_plan").await;
        let (blocks, lanes) = (a.count("schedule_block").await, a.count("block_lane").await);

        let r = a.k.guardian("draft.accept", json!({ "id": drafts[1]["id"] })).await.unwrap();
        assert_eq!(r["draft"]["status"], "accepted");
        assert_eq!(r["result"]["results"].as_array().unwrap().len(), 3);
        assert_eq!(a.count("schedule_block").await, blocks + 3);
        assert_eq!(a.count("block_lane").await, lanes + 6, "two lanes per block");

        let before = a.live_counts().await;
        let r = a.k.guardian("draft.accept", json!({ "id": drafts[0]["id"] })).await.unwrap();
        assert_eq!(r["draft"]["status"], "accepted");
        assert_eq!(a.live_counts().await, before, "a plan document writes no record");
        assert!(a.pending("project_plan").await.is_empty());
    }

    /// A ref Hearth didn't give, a fourth session in one week, a milestone that doesn't exist and a
    /// time outside the school day each refuse the whole answer; nothing is stored.
    #[tokio::test]
    async fn project_plan_refuses_bad_answers() {
        let mut a = AiKit::new("project_plan").await;
        let s = setup(&a).await;
        let session = |day: &str, start: &str, milestone: u64| {
            json!({ "day": day, "start": start, "minutes": 60, "title": "Work on it", "category": "g2",
                    "milestone": milestone })
        };
        let answer = |milestones: Value, subjects: Value, sessions: Value| {
            json!({ "title": "A project", "summary": "The plan.", "milestones": milestones, "materials": [],
                    "subjects": subjects, "sessions": sessions })
        };
        let one = json!([{ "title": "Done", "due": "d5" }]);
        let four = json!([
            session("d1", "10:00", 1),
            session("d2", "10:00", 1),
            session("d3", "10:00", 1),
            session("d4", "10:00", 1)
        ]);
        let cook = json!([{ "day": "d1", "start": "10:00", "minutes": 60, "title": "Cook", "category": "g4" }]);
        for (reply, want) in [
            (answer(one.clone(), json!([]), json!([session("d99", "10:00", 1)])), "output.sessions[0].day"),
            (answer(one.clone(), json!([]), four), "output.sessions[3].day: More than three sessions that week"),
            (answer(one.clone(), json!([]), json!([session("d1", "10:00", 2)])), "output.sessions[0].milestone"),
            (
                answer(one.clone(), json!([]), json!([session("d1", "14:30", 1)])),
                "output.sessions[0].start: Outside the school day (8:00–15:00)",
            ),
            (answer(json!([{ "title": "Done", "due": "d99" }]), json!([]), json!([])), "output.milestones[0].due"),
            (
                answer(one.clone(), json!([{ "subject": "sj2", "how": "Somehow." }]), json!([])),
                "output.subjects[0].subject",
            ),
            (answer(one.clone(), json!([]), cook), "output.sessions[0].category"),
        ] {
            a.mock_with(|m| m.on("project_plan@1", [MockReply::Json(reply)]));
            let e = a.run(&a.k.guardian, "project_plan", input(&s, &[&a.k.eli])).await.unwrap_err();
            assert!(e.to_string().contains(want), "{want}: {e:?}");
        }
        assert_eq!(a.count("ai_draft").await, 0, "all or nothing");
    }

    /// A plan with no sessions is the document alone.
    #[tokio::test]
    async fn a_project_without_sessions_is_one_document() {
        let mut a = AiKit::new("project_plan").await;
        let s = setup(&a).await;
        let reply = json!({ "title": "Nature journal", "summary": "Keep a nature journal.",
                            "milestones": [{ "title": "Ten pages", "due": "d10" }], "materials": ["Notebook"],
                            "subjects": [], "sessions": [] });
        a.mock_with(|m| m.on("project_plan@1", [MockReply::Json(reply)]));
        a.run(&a.k.guardian, "project_plan", input(&s, &[&a.k.june])).await.unwrap();
        let drafts = a.pending("project_plan").await;
        assert_eq!(drafts.len(), 1);
        assert_eq!(drafts[0]["targetType"], "documents");
        let body = drafts[0]["payload"]["data"]["body"].as_str().unwrap();
        let due = plan::day_label(s.monday + Duration::days(11));
        assert!(body.contains(&format!("- {due} · Ten pages")), "{body}");
        assert!(!body.contains("Sessions") && !body.contains("Subjects"), "{body}");
    }

    /// Bad ranges, ideas and student lists are refused before the model is called.
    #[tokio::test]
    async fn project_plan_checks_the_request() {
        let a = AiKit::new("project_plan").await;
        let s = setup(&a).await;
        let (eli, june) = (a.k.eli.as_str(), a.k.june.as_str());
        let d = |n: i64| time::format_date(s.monday + Duration::days(n));
        let today = local_today(&a.k).await;
        let req = |idea: &str, ids: Value, from: String, to: String| json!({ "idea": idea, "studentIds": ids, "from": from, "to": to });
        let long = "x".repeat(501);
        let cases = [
            (req(IDEA, json!([eli]), d(5), d(4)), "to", "End on or after the first day"),
            (req(IDEA, json!([eli]), d(0), d(91)), "to", "Plan at most 90 days"),
            (
                req(IDEA, json!([eli]), time::format_date(today - Duration::days(1)), d(4)),
                "from",
                "Start today or later",
            ),
            (req(IDEA, json!([eli]), "soon".into(), d(4)), "from", "Use a date like 2026-11-16"),
            (req("  ab ", json!([eli]), d(0), d(4)), "idea", "Describe the project in 3 to 500 characters"),
            (req(&long, json!([eli]), d(0), d(4)), "idea", "Describe the project in 3 to 500 characters"),
            (req(IDEA, json!([]), d(0), d(4)), "studentIds", "Pick one to four students"),
            (req(IDEA, json!([eli, eli]), d(0), d(4)), "studentIds", "Each student once"),
            (req(IDEA, json!([eli, june]), d(5), d(6)), "to", "No school days in that range"),
        ];
        for (input, f, m) in cases {
            let e = a.run(&a.k.guardian, "project_plan", input).await.unwrap_err();
            assert!(matches!(&e, CoreError::Invalid { field, message } if field == f && message == m), "{m}: {e:?}");
        }
        // Ninety days is the longest range.
        let ctx = Ctx::new(a.k.app.clone(), Some(a.k.guardian.clone()), None);
        let c = ProjectPlan.context(&ctx, req(IDEA, json!([eli]), d(0), d(90))).await.unwrap();
        assert_eq!(c.prompt["days"].as_array().unwrap().len(), 65, "13 weeks of weekdays");
        assert_eq!(c.prompt["learners"], "1");
        assert!(a.requests().is_empty(), "the model is never called");
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// Another household's students are NotFound before anything is sent (framework FC4).
    #[tokio::test]
    async fn project_plan_refuses_another_households_ids() {
        let mut a = AiKit::new("project_plan").await;
        let s = setup(&a).await;
        let b = a.other_household("project_plan").await;
        let e = a.run(&b, "project_plan", input(&s, &[&a.k.june])).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// A co-teacher (adult feature) can ask; the plan goes to the guardian's inbox and the
    /// co-teacher learns only that it is waiting. Students never reach it.
    #[tokio::test]
    async fn a_coteacher_project_plan_goes_to_the_guardian() {
        let a = AiKit::new("project_plan").await;
        let s = setup(&a).await;
        let out = a.run(&a.k.coteacher, "project_plan", input(&s, &[&a.k.eli])).await.unwrap();
        assert_eq!((out["status"].as_str(), out["count"].as_i64()), (Some("pending"), Some(2)));
        assert!(out.get("summary").is_none() && out.get("draftIds").is_none(), "{out}");
        assert_eq!(a.pending("project_plan").await.len(), 2);
        let e =
            a.k.as_student(&a.k.eli, "ai.run", json!({ "feature": "project_plan", "input": {} })).await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    }
}
