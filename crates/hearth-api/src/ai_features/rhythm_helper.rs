//! S345 (phase gate drift fix: AI_INTEGRATION §5.1) · Family rhythm helper (`rhythm_helper`, D1,
//! adult): "Suggest a day rhythm (AI)" in the week planner's Plan with AI card. For a kind of school
//! day (a weekday the guardian picks, or any school day), its hours, a co-op the family goes to and
//! a nap or quiet time, the model suggests a day rhythm for the chosen students: blocks with
//! titles, start times, minutes, lanes and categories.
//!
//! The answer becomes **one** pending `rhythms`/`create` draft. Accepting it saves a new rhythm
//! through `rhythm.create` and nothing else: nothing goes on the calendar until the guardian applies
//! the rhythm from the Day rhythms card (`rhythm.apply`), and no existing rhythm is ever changed
//! (ADR-144). Nothing changes until the guardian accepts.
//!
//! The model sees the chosen students' first names (masked by the gateway), grade labels and ages
//! in whole years, the day ("Wednesday" or "any school day") and its hours, the quiet time, the
//! co-op as a fixed block, the family's shared block categories as `g` refs (never Appointment,
//! never a student's own) and the guardian's notes as data. Never the calendar, the household's
//! other rhythms, record notes, a date or an id. The model proposes titles, starts and minutes;
//! code checks every ref, time, length and lane, gives a one-student block that student's own
//! category, writes the co-op block from the request, sets the weekday in the rhythm's name (the
//! Day rhythms card applies a rhythm on the weekday its name says) and flags overlaps.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use async_trait::async_trait;
use chrono::{Duration, NaiveTime, Timelike};
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::scheduler::rhythms::TOGETHER;
use hearth_core::time::{self, parse_hm};
use hearth_core::{CoreError, CoreResult, categories, household};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::common::{cut, student_brief};
use super::plan;
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::{self, Proposal, required_text};
use crate::registry::parse;

pub struct RhythmHelper;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("rhythm_helper").expect("rhythm_helper is in FEATURES"));

/// The input schema's `maxItems` for categories.
const MAX_CATEGORIES: usize = 20;
/// The longest notes the guardian may type.
const MAX_NOTES: usize = 500;
/// The shortest day a rhythm is for, in minutes.
const MIN_DAY: i64 = 60;
/// The longest rhythm name (`rhythm.create` has no limit; the inbox and the planner card do).
const NAME_MAX: usize = 60;
/// The co-op block as the model sees it and as code writes it.
const COOP_SEEN: &str = "Co-op (away from home)";
const COOP_TITLE: &str = "Co-op";

/// Weekday names by `Weekday::num_days_from_monday()`, as `RhythmsPanel.applyDates` matches them
/// in a rhythm's name (lower-cased). chrono's `Display` gives "Wed", which it doesn't match.
const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    /// One to four of this household's active students (`plan::chosen_students`).
    student_ids: Vec<String>,
    /// The day this rhythm is for, "MO".."SU"; absent: any school day.
    #[serde(default)]
    weekday: Option<String>,
    /// `HH:MM`; absent: the household's school day.
    #[serde(default)]
    day_start: Option<String>,
    #[serde(default)]
    day_end: Option<String>,
    /// The family is away at co-op (needs `weekday`).
    #[serde(default)]
    coop: Option<Window>,
    /// A nap or quiet time (often a little one who is not a student).
    #[serde(default)]
    nap: Option<Window>,
    /// Anything else, in the guardian's words (at most 500 characters).
    #[serde(default)]
    constraints: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Window {
    start: String,
    end: String,
}

/// What the mapper needs besides the answer (never sent).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Keep {
    student_ids: Vec<String>,
    /// First names by student id, only for the locally stored inbox lines.
    names: BTreeMap<String, String>,
    /// "Wednesday" when asked for.
    weekday: Option<String>,
    /// The requested day window, `HH:MM`.
    day_start: String,
    day_end: String,
    /// Each student's own (academic) category: the default for a one-student block.
    category_by_student: BTreeMap<String, String>,
    /// The co-op block code adds.
    coop: Option<Fixed>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fixed {
    start: String,
    minutes: i64,
    category_id: String,
}

/// One block as code checked it.
struct Block {
    title: String,
    category_id: String,
    start: NaiveTime,
    minutes: i64,
    /// Real student ids, or `["together"]`.
    lanes: Vec<String>,
    fixed: bool,
}

impl Block {
    fn end(&self) -> NaiveTime {
        self.start + Duration::minutes(self.minutes)
    }
    fn together(&self) -> bool {
        self.lanes.iter().any(|l| l == TOGETHER)
    }
}

fn hm(t: NaiveTime) -> String {
    t.format("%H:%M").to_string()
}

/// A time the guardian typed, `field` naming it when it isn't one.
fn typed_time(field: &str, s: &str) -> CoreResult<NaiveTime> {
    parse_hm(s.trim()).map_err(|_| CoreError::invalid(field, "Use a time like 08:00"))
}

/// A co-op or quiet window, inside the day and ending after it starts.
fn window(field: &str, w: &Window, from: NaiveTime, to: NaiveTime, what: &str) -> CoreResult<(NaiveTime, NaiveTime)> {
    let (s, e) = (typed_time(field, &w.start)?, typed_time(field, &w.end)?);
    if s < from || s >= e || e > to {
        return Err(CoreError::invalid(
            field,
            format!("Fit {what} inside the day ({}–{})", plan::clock(&hm(from)), plan::clock(&hm(to))),
        ));
    }
    Ok((s, e))
}

/// The rhythm's name: the model's words without any weekday, then the requested weekday, so the
/// Day rhythms card (which applies a rhythm on every weekday its name contains) applies it on that
/// day only, or, with none, on every school day. Never longer than 60 characters, and the weekday
/// is never cut.
fn rhythm_name(model: &str, weekday: Option<&str>) -> String {
    let words: Vec<&str> = model
        .split_whitespace()
        .filter(|w| {
            let l = w.to_lowercase();
            !WEEKDAYS.iter().any(|d| l.contains(&d.to_lowercase()))
        })
        .collect();
    let joined = words.join(" ");
    let trimmed = joined.trim_matches(|c: char| " -·,:/&()".contains(c));
    let mut base: String = match trimmed.chars().next() {
        Some(first) => first.to_uppercase().chain(trimmed.chars().skip(1)).collect(),
        None => "Day rhythm".to_string(),
    };
    let room = NAME_MAX - weekday.map_or(0, |d| d.chars().count() + 1);
    if base.chars().count() > room {
        base = cut(&base, room).trim_end().to_string();
    }
    let name = match weekday {
        Some(d) => format!("{base} {d}"),
        None => base,
    };
    debug_assert!({
        let l = name.to_lowercase();
        let found: Vec<&str> = WEEKDAYS.iter().copied().filter(|d| l.contains(&d.to_lowercase())).collect();
        found.is_empty() || found == [weekday.unwrap_or_default()]
    });
    name
}

/// "Together", or the students' first names.
fn who(b: &Block, names: &BTreeMap<String, String>) -> String {
    if b.together() {
        return "Together".to_string();
    }
    b.lanes.iter().map(|l| names.get(l).cloned().unwrap_or_default()).collect::<Vec<_>>().join(", ")
}

/// Whether any two blocks overlap in a lane (the same student, or either for the whole family).
fn overlaps(blocks: &[Block]) -> bool {
    blocks.iter().enumerate().any(|(i, a)| {
        blocks[i + 1..].iter().any(|b| {
            let meet = a.start < b.end() && b.start < a.end();
            meet && (a.together() || b.together() || a.lanes.iter().any(|l| b.lanes.contains(l)))
        })
    })
}

impl RhythmHelper {
    async fn build(&self, ctx: &Ctx, req: Req) -> CoreResult<Context> {
        let actor = ctx.actor()?;
        let pool = ctx.pool();
        let hid = actor.household_id.as_str();
        let h = household::get(pool, hid).await?;
        let tz = h.tz();

        // Household-scoped: another household's student is NotFound.
        let kids = plan::chosen_students(ctx, &req.student_ids).await?;
        let ids: Vec<String> = kids.iter().map(|s| s.id.clone()).collect();

        let weekday = match req.weekday.as_deref() {
            Some(code) => {
                let d = time::parse_weekday_code(code)
                    .map_err(|_| CoreError::invalid("weekday", "Pick a day of the week"))?;
                Some(WEEKDAYS[d.num_days_from_monday() as usize].to_string())
            }
            None => None,
        };

        // The day: inside the household's school day, at least an hour long.
        let (school_from, school_to) = (parse_hm(&h.day_start)?, parse_hm(&h.day_end)?);
        let day_error = |field: &str| {
            CoreError::invalid(
                field,
                format!(
                    "Keep the day inside the school day ({}–{}), at least an hour long",
                    plan::clock(&h.day_start),
                    plan::clock(&h.day_end)
                ),
            )
        };
        let from = match req.day_start.as_deref() {
            Some(s) => typed_time("dayStart", s)?,
            None => school_from,
        };
        let to = match req.day_end.as_deref() {
            Some(s) => typed_time("dayEnd", s)?,
            None => school_to,
        };
        if from < school_from || from > school_to {
            return Err(day_error("dayStart"));
        }
        if to > school_to || (to - from).num_minutes() < MIN_DAY {
            return Err(day_error("dayEnd"));
        }

        // A co-op is on a weekday (a rhythm without one is applied to every school day).
        let coop = match &req.coop {
            Some(w) => {
                if weekday.is_none() {
                    return Err(CoreError::invalid("weekday", "Pick the co-op day"));
                }
                let (s, e) = window("coop", w, from, to, "the co-op")?;
                // Every household has the default Co-op category (`categories::seed_defaults`).
                let cat = categories::by_key(pool, hid, "coop").await?;
                Some(Fixed { start: hm(s), minutes: (e - s).num_minutes(), category_id: cat.id })
            }
            None => None,
        };
        let quiet = match &req.nap {
            Some(w) => {
                let (s, e) = window("nap", w, from, to, "the quiet time")?;
                format!("{} to {}", hm(s), hm(e))
            }
            None => "none".to_string(),
        };
        let notes = req.constraints.as_deref().unwrap_or_default().trim().to_string();
        if notes.chars().count() > MAX_NOTES {
            return Err(CoreError::invalid("constraints", "Keep your notes under 500 characters"));
        }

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
        let names: BTreeMap<String, String> = kids
            .iter()
            .map(|s| (s.id.clone(), s.display_name.split_whitespace().next().unwrap_or_default().to_string()))
            .collect();

        // The shared categories: never a student's own (one-student blocks get theirs from code)
        // and never Appointment (its label can say what the appointment is).
        let cats: Vec<Value> = categories::list(pool, hid)
            .await?
            .into_iter()
            .filter(|c| c.student_id.is_none() && c.kind != "appointment" && !c.label.trim().is_empty())
            .take(MAX_CATEGORIES)
            .map(|c| json!({ "ref": refs.add("g", &c.id), "label": cut(c.label.trim(), 60), "kind": cut(&c.kind, 20) }))
            .collect();
        let mut category_by_student = BTreeMap::new();
        for s in &ids {
            let c = categories::by_key(pool, hid, &categories::student_key(s)).await?;
            category_by_student.insert(s.clone(), c.id);
        }

        let fixed: Vec<Value> = coop
            .iter()
            .map(|c| {
                let s = parse_hm(&c.start).expect("checked above");
                json!({ "title": COOP_SEEN, "start": c.start, "end": hm(s + Duration::minutes(c.minutes)),
                        "lanes": [TOGETHER] })
            })
            .collect();

        let prompt = json!({
            "day": weekday.as_deref().unwrap_or("any school day"),
            "dayStart": hm(from),
            "dayEnd": hm(to),
            "quiet": quiet,
            "students": students,
            "fixed": fixed,
            "categories": cats,
            "constraints": notes,
        });
        let keep = Keep {
            student_ids: ids.clone(),
            names,
            weekday,
            day_start: hm(from),
            day_end: hm(to),
            category_by_student,
            coop,
        };
        let keep = serde_json::to_value(keep).map_err(CoreError::internal)?;
        Ok(Context::new(prompt, DataClass::D1, ids, refs).with_keep(keep))
    }
}

#[async_trait]
impl AiFeature for RhythmHelper {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    /// What the asker typed (or said), checked against the sensitive-terms list (ADR-179).
    fn typed_fields(&self) -> &'static [&'static str] {
        &["constraints"]
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        self.build(ctx, req).await
    }

    /// One `rhythms`/`create` draft. Every lane and category comes from a ref or code, every time
    /// and length is checked against the requested day, and the co-op block and the weekday in the
    /// name come from the request; a bad block refuses the whole answer. Overlaps are flagged
    /// (`rhythm_overlap`), not refused (PROJECT §8.2).
    async fn drafts(&self, ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let k: Keep = serde_json::from_value(c.keep.clone()).map_err(CoreError::internal)?;
        let (from, to) = (parse_hm(&k.day_start)?, parse_hm(&k.day_end)?);
        let outside = format!("Outside the day ({}–{})", plan::clock(&k.day_start), plan::clock(&k.day_end));

        let name = rhythm_name(&required_text("name", out["name"].as_str().unwrap_or(""))?, k.weekday.as_deref());
        let summary = required_text("summary", out["summary"].as_str().unwrap_or(""))?;

        let mut blocks: Vec<Block> = vec![];
        for (i, b) in out["blocks"].as_array().cloned().unwrap_or_default().iter().enumerate() {
            let f = |n: &str| format!("blocks[{i}].{n}");
            let title = cut(&required_text(&f("title"), b["title"].as_str().unwrap_or(""))?, 60).trim().to_string();
            let minutes = b["minutes"].as_i64().unwrap_or(0);
            if !(5..=240).contains(&minutes) || minutes % 5 != 0 {
                return Err(CoreError::invalid(f("minutes"), "Minutes are 5 to 240, in steps of 5"));
            }
            let start = parse_hm(b["start"].as_str().unwrap_or("").trim())
                .map_err(|_| CoreError::invalid(f("start"), "Use a time like 09:00"))?;
            if start.minute() % 5 != 0 {
                return Err(CoreError::invalid(f("start"), "Times are in steps of 5 minutes"));
            }
            let (end, wrapped) = start.overflowing_add_signed(Duration::minutes(minutes));
            if start < from || wrapped != 0 || end > to {
                return Err(CoreError::invalid(f("start"), outside.clone()));
            }
            let mut lanes: Vec<String> = vec![];
            for (j, l) in b["lanes"].as_array().cloned().unwrap_or_default().iter().enumerate() {
                let l = l.as_str().unwrap_or("").trim();
                let lane = if l == TOGETHER {
                    TOGETHER.to_string()
                } else {
                    c.refs.id("s", l, &format!("blocks[{i}].lanes[{j}]"))?.to_string()
                };
                if lanes.contains(&lane) {
                    return Err(CoreError::invalid(f("lanes"), "Each student once"));
                }
                lanes.push(lane);
            }
            let together = lanes.iter().any(|l| l == TOGETHER);
            if lanes.is_empty() || (together && lanes.len() > 1) {
                return Err(CoreError::invalid(f("lanes"), "Use the together lane or students, not both"));
            }
            let category_id = match b["category"].as_str() {
                Some(r) => c.refs.id("g", r, &f("category"))?.to_string(),
                None => match lanes.as_slice() {
                    [one] if one != TOGETHER => k
                        .category_by_student
                        .get(one)
                        .cloned()
                        .ok_or_else(|| CoreError::Internal("a student without a category".into()))?,
                    _ => {
                        return Err(CoreError::invalid(
                            f("category"),
                            "Pick a category for a block shared by several students or the family",
                        ));
                    }
                },
            };
            blocks.push(Block { title, category_id, start, minutes, lanes, fixed: false });
        }
        if blocks.is_empty() {
            return Err(CoreError::invalid("blocks", "The rhythm has no blocks"));
        }

        // The co-op block comes from the request, never from the answer.
        if let Some(coop) = &k.coop {
            blocks.push(Block {
                title: COOP_TITLE.to_string(),
                category_id: coop.category_id.clone(),
                start: parse_hm(&coop.start)?,
                minutes: coop.minutes,
                lanes: vec![TOGETHER.to_string()],
                fixed: true,
            });
        }
        // Earliest first (stable for equal starts), as `rhythms::get` lists them.
        blocks.sort_by_key(|b| b.start);

        let data = json!({
            "name": name,
            "blocks": blocks.iter().map(|b| json!({
                "title": b.title,
                "categoryId": b.category_id,
                "startTime": hm(b.start),
                "durationMin": b.minutes,
                "lanes": b.lanes,
            })).collect::<Vec<_>>(),
        });
        let lines: Vec<Value> = blocks
            .iter()
            .map(|b| {
                let mut v =
                    json!({ "start": hm(b.start), "end": hm(b.end()), "title": b.title, "who": who(b, &k.names) });
                if b.fixed {
                    v["fixed"] = json!(true);
                }
                v
            })
            .collect();
        let mut meta = json!({ "summary": summary, "studentIds": k.student_ids, "blocks": lines });
        if let Some(d) = &k.weekday {
            meta["weekday"] = json!(d);
        }
        if overlaps(&blocks) {
            meta["warnings"] = json!(["rhythm_overlap"]);
        }
        Ok(vec![proposals::rhythm_create(ctx, data, meta).await?])
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;
    use hearth_core::scheduler::rhythms::{self, RhythmBlockInput, RhythmInput};
    use hearth_core::students;

    use super::*;
    use crate::ai_features::testing::{AiKit, MODEL, fixtures, local_today, turn_on, warnings};

    /// The fixture's summary as the model wrote it ("Student A") and as stored (names restored).
    const SUMMARY: &str = "Read-aloud together before co-op, lunch at home, then short independent work while the house stays quiet (Eli starts with math), and outside time to finish.";
    const NOTES: &str = "June naps after lunch; Eli likes to start with math.";

    /// The Kit's co-teacher is named and logs in as "Co", which the gateway would mask inside
    /// "co-op" (as in coop_agenda.rs); here she is Robin.
    async fn renamed(a: AiKit) -> AiKit {
        sqlx::query("UPDATE app_user SET display_name='Robin', login='robin' WHERE id='coteacher'")
            .execute(&a.k.app.pool)
            .await
            .unwrap();
        a
    }

    async fn kit() -> AiKit {
        renamed(AiKit::new("rhythm_helper").await).await
    }

    /// A co-op Wednesday for Eli and June with a quiet time, inside the household's 8:00–15:00.
    fn input(a: &AiKit) -> Value {
        json!({
            "studentIds": [a.k.eli, a.k.june],
            "weekday": "WE",
            "dayStart": "08:00",
            "dayEnd": "15:00",
            "coop": { "start": "09:00", "end": "12:00" },
            "nap": { "start": "13:00", "end": "14:30" },
            "constraints": NOTES,
        })
    }

    /// An answer with these blocks (and the fixture's name and summary).
    fn answer(blocks: Value) -> Value {
        json!({ "name": "Co-op day", "summary": "A day.", "blocks": blocks })
    }

    async fn cat(a: &AiKit, key: &str) -> String {
        categories::by_key(&a.k.app.pool, &a.k.guardian.household_id, key).await.unwrap().id
    }

    async fn rhythm_rows(a: &AiKit) -> i64 {
        a.count("rhythm").await
    }

    /// The template item 9 check: one `rhythms`/`create` draft with the co-op block, the weekday
    /// and every category from code; nothing changes before accept; the model saw refs, masked
    /// names, the day and the notes as data, never an id, a date, a name or another rhythm.
    #[tokio::test]
    async fn rhythm_helper_lands_in_the_drafts_inbox() {
        let a = kit().await;
        let (k, eli, june) = (&a.k, a.k.eli.as_str(), a.k.june.as_str());
        // A rhythm the guardian made: never sent.
        rhythms::create(
            &k.app.pool,
            &k.guardian,
            RhythmInput {
                name: "Standard weekday".into(),
                blocks: vec![RhythmBlockInput {
                    title: "Secret title".into(),
                    category_id: cat(&a, "together").await,
                    start_time: "08:00".into(),
                    duration_min: 30,
                    lanes: vec![TOGETHER.into()],
                }],
            },
        )
        .await
        .unwrap();
        let before = a.live_counts().await;

        let out = a.run(&k.guardian, "rhythm_helper", input(&a)).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"]);
        let log: Vec<(String, String, String)> =
            sqlx::query_as("SELECT feature_key, data_class, model FROM ai_call_log")
                .fetch_all(&k.app.pool)
                .await
                .unwrap();
        assert_eq!(log, [("rhythm_helper".to_string(), "D1".to_string(), MODEL.to_string())]);

        let drafts = a.pending("rhythm_helper").await;
        assert_eq!(drafts.len(), 1, "{drafts:#?}");
        let d = &drafts[0];
        assert_eq!(out["draftIds"], json!([d["id"]]));
        assert_eq!(out["summary"], SUMMARY);
        assert_eq!((d["source"].as_str(), d["promptVersion"].as_str()), (Some("ai"), Some("rhythm_helper@1")));
        assert_eq!((d["targetType"].as_str(), d["payload"]["op"].as_str()), (Some("rhythms"), Some("create")));

        let data = &d["payload"]["data"];
        assert_eq!(data["name"], "Co-op day Wednesday");
        let blocks = data["blocks"].as_array().unwrap();
        let starts: Vec<&str> = blocks.iter().map(|b| b["startTime"].as_str().unwrap()).collect();
        assert_eq!(starts, ["08:00", "09:00", "12:15", "13:00", "13:00", "14:30"]);
        assert_eq!(
            blocks[1],
            json!({ "title": "Co-op", "categoryId": cat(&a, "coop").await, "startTime": "09:00", "durationMin": 180,
                    "lanes": ["together"] }),
            "the co-op block comes from the request"
        );
        let eli_cat = cat(&a, &categories::student_key(eli)).await;
        let june_cat = cat(&a, &categories::student_key(june)).await;
        assert_eq!(
            blocks[3],
            json!({ "title": "Math practice", "categoryId": eli_cat, "startTime": "13:00", "durationMin": 30,
                    "lanes": [eli] })
        );
        assert_eq!(blocks[4]["categoryId"], json!(june_cat));
        assert_eq!(blocks[4]["lanes"], json!([june]));
        assert_eq!(blocks[0]["categoryId"], json!(cat(&a, "together").await));
        assert_eq!(blocks[2]["categoryId"], json!(cat(&a, "meal").await));
        assert_eq!(blocks[5]["categoryId"], json!(cat(&a, "life").await));

        let meta = &d["payload"]["meta"];
        assert_eq!(meta["summary"], SUMMARY);
        assert_eq!(meta["weekday"], "Wednesday");
        assert_eq!(meta["studentIds"], json!([eli, june]));
        assert_eq!(
            meta["blocks"][1],
            json!({ "start": "09:00", "end": "12:00", "title": "Co-op", "who": "Together", "fixed": true })
        );
        assert_eq!(
            meta["blocks"][3],
            json!({ "start": "13:00", "end": "13:30", "title": "Math practice", "who": "Eli" })
        );
        assert!(meta.get("warnings").is_none(), "nothing overlaps: {meta}");
        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");
        assert_eq!(rhythm_rows(&a).await, 1, "only the guardian's own rhythm");

        // What the model saw.
        let sent = a.sent();
        let date = regex::Regex::new(r"\d{4}-\d{2}-\d{2}").unwrap();
        assert!(!date.is_match(&sent), "a date was sent");
        for never in [
            "Eli",
            "June",
            eli,
            june,
            eli_cat.as_str(),
            &cat(&a, "together").await,
            &cat(&a, "coop").await,
            "Secret title",
            "Standard weekday",
            "Appointment",
            k.guardian.household_id.as_str(),
        ] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        for want in [
            "s1",
            "s2",
            "g1",
            "Co-op (away from home)",
            "Nap or quiet time: 13:00 to 14:30",
            "The day: Wednesday, from 08:00 to 15:00.",
            "naps after lunch",
            "Student A",
            "Student B",
        ] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }
        let fixture = std::fs::read_to_string(fixtures("rhythm_helper").join("rhythm_helper_1.json")).unwrap();
        assert!(!date.is_match(&fixture) && !fixture.contains("Eli") && !fixture.contains("June"));
    }

    /// Accepting saves the rhythm through `rhythm.create` (audited) and puts nothing on the
    /// calendar; it is never saved twice; applying it to a Wednesday stamps its six blocks.
    #[tokio::test]
    async fn accepting_the_rhythm_saves_it_through_rhythm_create() {
        let a = kit().await;
        let k = &a.k;
        a.run(&k.guardian, "rhythm_helper", input(&a)).await.unwrap();
        let d = a.pending("rhythm_helper").await.remove(0);
        let blocks_before = a.count("schedule_block").await;

        let r = k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap();
        assert_eq!(r["draft"]["status"], "accepted");
        let list = k.guardian("rhythm.list", json!({})).await.unwrap();
        let list = list.as_array().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["name"], "Co-op day Wednesday");
        assert_eq!(list[0]["blocks"].as_array().unwrap().len(), 6);
        assert_eq!(list[0]["span"], json!(["08:00", "15:00"]));
        let audited: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM audit_log WHERE action='rhythm.create'")
            .fetch_one(&k.app.pool)
            .await
            .unwrap();
        assert_eq!(audited, 1);
        assert_eq!(a.count("schedule_block").await, blocks_before, "accepting puts nothing on the calendar");

        let again = k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap_err();
        assert!(matches!(again, CoreError::Conflict(_)), "{again:?}");
        assert_eq!(rhythm_rows(&a).await, 1);

        // The guardian applies it to a Wednesday: the lanes and categories are applyable.
        let today = local_today(k).await;
        let wednesday = (0..7)
            .map(|n| today + Duration::days(n))
            .find(|d| chrono::Datelike::weekday(d) == chrono::Weekday::Wed)
            .unwrap();
        let applied = k
            .guardian("rhythm.apply", json!({ "rhythmId": list[0]["id"], "dates": [time::format_date(wednesday)] }))
            .await
            .unwrap();
        assert_eq!(applied["created"], 6);
        assert_eq!(a.count("schedule_block").await, blocks_before + 6);
    }

    /// C3: the name never carries a weekday the guardian didn't pick, in any form `applyDates`
    /// would match.
    #[test]
    fn the_rhythm_name_carries_the_weekday_only_when_asked() {
        for (model, day, want) in [
            ("Co-op day", Some("Wednesday"), "Co-op day Wednesday"),
            ("Wednesday co-op day", None, "Co-op day"),
            ("Mondays: standard day", Some("Monday"), "Standard day Monday"),
            ("Friday", None, "Day rhythm"),
            ("(Wednesday) co-op", Some("Friday"), "Co-op Friday"),
            ("Co-op/Wednesday", None, "Day rhythm"),
            ("Wednesday-style day", Some("Monday"), "Day Monday"),
            ("quiet morning, busy afternoon", None, "Quiet morning, busy afternoon"),
        ] {
            assert_eq!(rhythm_name(model, day), want, "{model}");
        }
        let long = "A very long name for a day that keeps going on and on and on";
        let named = rhythm_name(long, Some("Wednesday"));
        assert!(named.ends_with(" Wednesday") && named.chars().count() <= 60, "{named}");
        for (model, day) in [("Tuesday Thursday", Some("Friday")), ("Sundays", None), ("Monday", Some("Monday"))] {
            let l = rhythm_name(model, day).to_lowercase();
            let found: Vec<&str> = WEEKDAYS.iter().copied().filter(|d| l.contains(&d.to_lowercase())).collect();
            assert_eq!(found, day.into_iter().collect::<Vec<_>>(), "{model}");
        }
    }

    /// A time outside the day or off the grid, a bad length, an unknown or repeated lane, mixed
    /// lanes, an unknown category ref (Appointment is never given one), a shared block with no
    /// category, or a blank name refuses the whole answer.
    #[tokio::test]
    async fn rhythm_helper_refuses_bad_answers() {
        let mut a = kit().await;
        let one = |start: &str, minutes: i64, lanes: Value, category: Option<&str>| {
            let mut b = json!({ "title": "Math", "start": start, "minutes": minutes, "lanes": lanes });
            if let Some(g) = category {
                b["category"] = json!(g);
            }
            answer(json!([b]))
        };
        let mut blank = one("13:00", 30, json!(["s1"]), None);
        blank["name"] = json!("  ");
        for (reply, want) in [
            (one("14:45", 30, json!(["s1"]), None), "output.blocks[0].start: Outside the day (8:00–15:00)"),
            (one("07:30", 30, json!(["s1"]), None), "output.blocks[0].start: Outside the day (8:00–15:00)"),
            (one("13:00", 7, json!(["s1"]), None), "output.blocks[0].minutes"),
            (one("08:03", 30, json!(["s1"]), None), "output.blocks[0].start: Times are in steps of 5 minutes"),
            (one("13:00", 30, json!(["s9"]), None), "output.blocks[0].lanes[0]"),
            (one("13:00", 30, json!(["together", "s1"]), Some("g1")), "output.blocks[0].lanes"),
            (one("13:00", 30, json!(["s1", "s1"]), None), "output.blocks[0].lanes"),
            (one("13:00", 30, json!(["together"]), Some("g9")), "output.blocks[0].category"),
            (one("13:00", 30, json!(["s1", "s2"]), None), "output.blocks[0].category"),
            (blank, "output.name"),
        ] {
            a.mock_with(|m| m.on("rhythm_helper@1", [MockReply::Json(reply)]));
            let e = a.run(&a.k.guardian, "rhythm_helper", input(&a)).await.unwrap_err();
            assert!(e.to_string().contains(want), "{want}: {e:?}");
        }
        assert_eq!(a.count("ai_draft").await, 0, "all or nothing");
    }

    /// Overlaps (a family block during co-op, or one student's two blocks at once) are flagged
    /// "Check overlaps", never refused; two students working side by side are not an overlap.
    #[tokio::test]
    async fn rhythm_overlaps_are_flagged_not_blocked() {
        let mut a = kit().await;
        a.mock_with(|m| {
            m.on(
                "rhythm_helper@1",
                [MockReply::Json(answer(json!([
                    { "title": "Snack", "start": "10:00", "minutes": 15, "lanes": ["together"], "category": "g3" },
                    { "title": "Math", "start": "13:00", "minutes": 30, "lanes": ["s1"] },
                    { "title": "Copywork", "start": "13:15", "minutes": 15, "lanes": ["s1"] },
                ])))],
            )
        });
        a.run(&a.k.guardian, "rhythm_helper", input(&a)).await.unwrap();
        assert_eq!(a.outcomes().await.last().map(String::as_str), Some("ok"));
        let d = a.pending("rhythm_helper").await;
        assert_eq!(d.len(), 1);
        assert_eq!(d[0]["payload"]["meta"]["warnings"], json!(["rhythm_overlap"]));

        // Side by side (the fixture): no warning. A fresh kit, so the answer isn't a cache hit.
        let b = kit().await;
        b.run(&b.k.guardian, "rhythm_helper", input(&b)).await.unwrap();
        assert_eq!(b.outcomes().await, ["ok"]);
        assert!(b.pending("rhythm_helper").await[0]["payload"]["meta"].get("warnings").is_none());
    }

    /// Every bad request is refused before the model is called.
    #[tokio::test]
    async fn rhythm_helper_checks_the_request() {
        let a = kit().await;
        let (eli, june) = (a.k.eli.as_str(), a.k.june.as_str());
        let with = |patch: Value| {
            let mut v = input(&a);
            for (key, val) in patch.as_object().unwrap() {
                if val.is_null() {
                    v.as_object_mut().unwrap().remove(key);
                } else {
                    v[key] = val.clone();
                }
            }
            v
        };
        let day = "Keep the day inside the school day (8:00–15:00), at least an hour long";
        let cases = [
            (with(json!({ "studentIds": [] })), "studentIds", "Pick one to four students"),
            (with(json!({ "studentIds": [eli, eli] })), "studentIds", "Each student once"),
            (with(json!({ "weekday": "XX" })), "weekday", "Pick a day of the week"),
            (with(json!({ "dayStart": "07:00" })), "dayStart", day),
            (with(json!({ "dayStart": "nine" })), "dayStart", "Use a time like 08:00"),
            (with(json!({ "dayStart": "09:00", "dayEnd": "09:30" })), "dayEnd", day),
            (with(json!({ "dayEnd": "16:00" })), "dayEnd", day),
            (with(json!({ "weekday": null })), "weekday", "Pick the co-op day"),
            (
                with(json!({ "coop": { "start": "14:00", "end": "16:00" } })),
                "coop",
                "Fit the co-op inside the day (8:00–15:00)",
            ),
            (
                with(json!({ "nap": { "start": "14:30", "end": "13:00" } })),
                "nap",
                "Fit the quiet time inside the day (8:00–15:00)",
            ),
            (with(json!({ "constraints": "x".repeat(501) })), "constraints", "Keep your notes under 500 characters"),
        ];
        for (input, f, m) in cases {
            let e = a.run(&a.k.guardian, "rhythm_helper", input.clone()).await.unwrap_err();
            assert!(
                matches!(&e, CoreError::Invalid { field, message } if field == f && message == m),
                "{input}: {e:?}"
            );
        }
        // An unknown field is refused by the request type.
        let e = a.run(&a.k.guardian, "rhythm_helper", with(json!({ "birthdate": "2015-09-01" }))).await.unwrap_err();
        assert!(matches!(e, CoreError::Invalid { .. }), "{e:?}");
        // An archived student.
        students::archive(&a.k.app.pool, &a.k.guardian, june, true).await.unwrap();
        let e = a.run(&a.k.guardian, "rhythm_helper", input(&a)).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { message, .. } if message == "That student is archived"), "{e:?}");
        assert!(a.requests().is_empty(), "the model is never called");
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// Household B's guardian naming A's students is NotFound, and nothing is sent (FC4).
    #[tokio::test]
    async fn rhythm_helper_refuses_another_households_ids() {
        let mut a = kit().await;
        let b = a.other_household("rhythm_helper").await;
        let e = a.run(&b, "rhythm_helper", input(&a)).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// A co-teacher (adult feature) can ask; the rhythm goes to the guardian's inbox and only the
    /// guardian accepts it. Students never reach it.
    #[tokio::test]
    async fn a_coteacher_rhythm_goes_to_the_guardian() {
        let a = kit().await;
        let k = &a.k;
        let listed = k.as_actor(&k.coteacher, "ai.features", json!({})).await.unwrap();
        assert!(listed["features"].as_array().unwrap().iter().any(|f| f["key"] == "rhythm_helper"));
        let out = a.run(&k.coteacher, "rhythm_helper", input(&a)).await.unwrap();
        assert_eq!((out["status"].as_str(), out["count"].as_i64()), (Some("pending"), Some(1)));
        assert!(out.get("summary").is_none() && out.get("draftIds").is_none(), "{out}");
        let d = a.pending("rhythm_helper").await;
        assert_eq!(d.len(), 1);
        let e = k.as_actor(&k.coteacher, "draft.accept", json!({ "id": d[0]["id"] })).await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
        for s in [&k.eli, &k.june] {
            let e = k.as_student(s, "ai.run", json!({ "feature": "rhythm_helper", "input": {} })).await.unwrap_err();
            assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
            let e = k.as_student(s, "ai.features", json!({})).await.unwrap_err();
            assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
        }
    }

    /// Off unless the guardian turns it on: hidden, and refused before anything is sent.
    #[tokio::test]
    async fn rhythm_helper_is_off_by_default() {
        let a = AiKit::new("week_plan").await;
        let listed = |v: &Value| v["features"].as_array().unwrap().iter().any(|f| f["key"] == "rhythm_helper");
        assert!(!listed(&a.k.guardian("ai.features", json!({})).await.unwrap()));
        let e = a.k.guardian("ai.run", json!({ "feature": "rhythm_helper", "input": input(&a) })).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(ref m) if m.contains("turned off")), "{e:?}");
        assert_eq!(a.outcomes().await, ["denied_feature_off"]);
        assert!(a.requests().is_empty());
        turn_on(&a.k.app, &a.k.guardian, "rhythm_helper", None).await;
        assert!(listed(&a.k.guardian("ai.features", json!({})).await.unwrap()));
    }

    /// A cloud model is used only when the guardian allowed D1 for this feature.
    #[tokio::test]
    async fn rhythm_helper_goes_to_a_cloud_model_only_when_allowed() {
        for allow in [None, Some(DataClass::D0)] {
            let a = renamed(AiKit::at("rhythm_helper", "https://api.example.com/v1", allow).await).await;
            let e = a.run(&a.k.guardian, "rhythm_helper", input(&a)).await.unwrap_err();
            assert!(matches!(e, CoreError::Unavailable(ref m) if m.contains("cloud model")), "{allow:?}: {e:?}");
            assert_eq!(a.outcomes().await, ["denied_cloud_not_allowed"]);
            assert!(a.requests().is_empty());
            assert_eq!(a.count("ai_draft").await, 0);
        }
        let a = renamed(AiKit::at("rhythm_helper", "https://api.example.com/v1", Some(DataClass::D1)).await).await;
        a.run(&a.k.guardian, "rhythm_helper", input(&a)).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"]);
        assert_eq!(a.pending("rhythm_helper").await.len(), 1);
        let classes: Vec<String> =
            sqlx::query_scalar("SELECT data_class FROM ai_call_log").fetch_all(&a.k.app.pool).await.unwrap();
        assert_eq!(classes, ["D1"]);
    }

    /// The same request again is a cache hit that returns the draft already waiting.
    #[tokio::test]
    async fn a_repeat_is_a_cache_hit_with_the_same_draft() {
        let a = kit().await;
        let first = a.run(&a.k.guardian, "rhythm_helper", input(&a)).await.unwrap();
        let again = a.run(&a.k.guardian, "rhythm_helper", input(&a)).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok", "cache_hit"]);
        assert_eq!(first["draftIds"], again["draftIds"]);
        assert_eq!(a.requests().len(), 1);
        assert_eq!(a.pending("rhythm_helper").await.len(), 1);
    }

    /// C1: an email typed into the notes is masked by the gateway before anything is sent.
    #[tokio::test]
    async fn an_email_in_the_notes_is_masked() {
        let a = kit().await;
        let mut req = input(&a);
        req["constraints"] = json!("Email me at mom@example.com");
        a.run(&a.k.guardian, "rhythm_helper", req).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"]);
        let sent = a.sent();
        assert!(sent.contains("[email]") && !sent.contains("mom@example.com"), "{sent}");
    }

    /// Ages are whole years from the student record, the co-op's length is code's, and an answer's
    /// own co-op block never replaces the one code writes (it only overlaps it).
    #[tokio::test]
    async fn ages_and_the_coop_block_come_from_code() {
        let mut a = kit().await;
        let ctx = Ctx::new(a.k.app.clone(), Some(a.k.guardian.clone()), None);
        let c = RhythmHelper.context(&ctx, input(&a)).await.unwrap();
        let tz = household::get(&a.k.app.pool, &a.k.guardian.household_id).await.unwrap().tz();
        for (i, id) in [&a.k.eli, &a.k.june].into_iter().enumerate() {
            let s = students::get_in(&a.k.app.pool, &a.k.guardian, id).await.unwrap();
            assert_eq!(c.prompt["students"][i]["age"], json!(s.age_today(tz).max(0)));
        }
        assert!(!c.prompt.to_string().contains("birthdate"));
        assert_eq!(c.keep["coop"]["minutes"], 180);
        assert_eq!(
            c.prompt["fixed"],
            json!([{ "title": "Co-op (away from home)", "start": "09:00", "end": "12:00",
                                               "lanes": ["together"] }])
        );

        a.mock_with(|m| {
            m.on(
                "rhythm_helper@1",
                [MockReply::Json(answer(json!([
                    { "title": "Co-op", "start": "10:00", "minutes": 60, "lanes": ["together"], "category": "g4" },
                ])))],
            )
        });
        a.run(&a.k.guardian, "rhythm_helper", input(&a)).await.unwrap();
        let d = a.pending("rhythm_helper").await.remove(0);
        let blocks = d["payload"]["data"]["blocks"].as_array().unwrap().clone();
        assert_eq!(blocks.len(), 2);
        assert_eq!((blocks[0]["startTime"].as_str(), blocks[0]["durationMin"].as_i64()), (Some("09:00"), Some(180)));
        assert_eq!(d["payload"]["meta"]["warnings"], json!(["rhythm_overlap"]));
    }

    /// ADR-179: rhythm notes that mention therapy still make the rhythm; the draft records D3.
    #[tokio::test]
    async fn rhythm_helper_records_sensitive_notes_without_blocking() {
        let a = AiKit::new("rhythm_helper").await;
        let mut req = input(&a);
        req["constraints"] = json!("June naps after lunch; Eli has speech therapy on Wednesdays.");
        a.run(&a.k.guardian, "rhythm_helper", req).await.unwrap();
        assert!(a.sent().contains("speech therapy on Wednesdays"), "sent as typed");
        let d = &a.pending("rhythm_helper").await[0];
        let w = warnings(d);
        assert!(w.contains(&"sensitive_d3".into()) && !w.contains(&"sensitive_d2".into()), "{w:?}");
    }
}
