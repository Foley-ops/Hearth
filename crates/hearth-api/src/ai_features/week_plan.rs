//! S322 · Week plan draft (`week_plan`, D1, adult): "Draft a plan for … (AI)" in the week
//! planner. For a coming week, the model sees the week's school days, what is already on the
//! calendar, the family's rhythms, last two weeks' unfinished blocks and the Unscheduled tray, and
//! proposes a diff: blocks to add (a tray lesson or assignment, or another block) and unfinished
//! blocks to move into the week.
//!
//! The answer becomes **one** pending `schedule`/`batch` draft. Accepting it applies every change
//! through `schedule.createBlock` and `schedule.moveOccurrence`, or none (ADR-119; moves ADR-120).
//! Nothing changes until the guardian accepts.
//!
//! The model picks refs (`d` school day, `tw` tray work, `o` unfinished block, `g` category, `s`
//! student) and writes times, minutes, titles and the summary. Code turns each ref into the record
//! or the date, checks every time against the household's school day, and checks every change as
//! the command that applies it will. Only one-off, unfinished blocks whose lesson or assignment is
//! still open get an `o` ref; what is already in the target week (and any external, program or
//! pack time) is context only, so the model can never move it. Time from other calendars, program
//! and pack dates, and blocks in an Appointment category are sent only as "Busy"; block notes are
//! never read.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

use async_trait::async_trait;
use chrono::{Duration, NaiveDate, Utc};
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::scheduler::conflicts::all_occurrences;
use hearth_core::scheduler::ops::Scope as MoveScope;
use hearth_core::scheduler::{rhythms, tray};
use hearth_core::students::Student;
use hearth_core::terms::{self, SchoolCalendar};
use hearth_core::time::{self, parse_hm};
use hearth_core::{CoreError, CoreResult, assignments, categories, household, lessons, students};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::common::{cut, short_range, student_brief};
use super::plan;
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::{self, AddBlock, Change, MoveBlock, Proposal, at, required_text};
use crate::registry::parse;

pub struct WeekPlan;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("week_plan").expect("week_plan is in FEATURES"));

/// How far ahead a week can be planned.
const WEEKS_AHEAD: i64 = 8;
/// How far back unfinished blocks are offered to move.
const CARRY_DAYS: i64 = 14;
/// The input schema's `maxItems`.
const MAX_STUDENTS: usize = 4;
const MAX_PLANNED: usize = 60;
const MAX_RHYTHMS: usize = 3;
const MAX_RHYTHM_BLOCKS: usize = 20;
const MAX_CARRY: usize = 20;
const MAX_WORK: usize = 25;
const MAX_CATEGORIES: usize = 20;
/// What a taken slot is called when its title stays home.
const BUSY: &str = "Busy";
/// A program or pack date longer than the school day (an application window): its day, no time.
const PROGRAM_DATE: &str = "Program date (no lessons blocked)";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    /// The Monday of the week to plan (a coming week, at most eight ahead).
    week_start: String,
    /// Absent: every active student (at most four).
    #[serde(default)]
    student_ids: Option<Vec<String>>,
}

/// A tray lesson or assignment the model may place (`tw` ref → `"<kind>:<id>"`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Work {
    kind: String,
    id: String,
    title: String,
    student_id: String,
    minutes: i64,
}

/// An unfinished one-off block the model may move (`o` ref → `"<blockId>|<occurrenceStart>"`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Carry {
    block_id: String,
    occurrence_start: String,
    minutes: i64,
}

/// What the mapper turns refs into (never sent).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Keep {
    week_start: NaiveDate,
    student_ids: Vec<String>,
    /// Each student's own (academic) category: the default for their tray work.
    category_by_student: BTreeMap<String, String>,
    work: BTreeMap<String, Work>,
    carry: BTreeMap<String, Carry>,
}

/// The students a plan is for: the ones asked for (this household's, active), or every active one.
async fn scope(ctx: &Ctx, ids: Option<Vec<String>>) -> CoreResult<Vec<Student>> {
    let actor = ctx.actor()?;
    match ids {
        Some(ids) => {
            if ids.is_empty() || ids.len() > MAX_STUDENTS {
                return Err(CoreError::invalid("studentIds", "Pick one to four students"));
            }
            let mut out: Vec<Student> = vec![];
            for id in &ids {
                // Household-scoped: another household's student is NotFound.
                let s = students::get_in(ctx.pool(), actor, id).await?;
                if s.archived {
                    return Err(CoreError::invalid("studentIds", "That student is archived"));
                }
                if out.iter().any(|o| o.id == s.id) {
                    return Err(CoreError::invalid("studentIds", "Each student once"));
                }
                out.push(s);
            }
            Ok(out)
        }
        None => {
            let all = students::list(ctx.pool(), &actor.household_id, false).await?;
            if all.is_empty() {
                return Err(CoreError::invalid("studentIds", "Add a student first"));
            }
            if all.len() > MAX_STUDENTS {
                return Err(CoreError::invalid("studentIds", "Pick up to four students"));
            }
            Ok(all)
        }
    }
}

/// Student lanes as refs (students in scope only) plus "together".
fn lanes(refs: &mut Refs, scope: &[String], student_ids: &[String], together: bool) -> Vec<String> {
    let mut out = vec![];
    if together {
        out.push(rhythms::TOGETHER.to_string());
    }
    for s in student_ids {
        if scope.contains(s) {
            out.push(refs.add("s", s));
        }
    }
    out
}

/// A rhythm or block start as `HH:MM` (the schema's pattern), if it is a time.
fn hm(s: &str) -> Option<String> {
    parse_hm(s.trim()).ok().map(|t| t.format("%H:%M").to_string())
}

impl WeekPlan {
    async fn build(&self, ctx: &Ctx, req: Req) -> CoreResult<Context> {
        let actor = ctx.actor()?;
        let pool = ctx.pool();
        let hid = actor.household_id.as_str();
        let h = household::get(pool, hid).await?;
        let tz = h.tz();
        let now = Utc::now();
        let today = time::local_date(now, tz);

        // The week: a coming Monday, at most eight weeks ahead.
        let week = time::parse_date(req.week_start.trim())
            .map_err(|_| CoreError::invalid("weekStart", "Use a date like 2026-11-16"))?;
        if time::week_start(week) != week {
            return Err(CoreError::invalid("weekStart", "Pick the Monday a week starts on"));
        }
        let this_week = time::week_start(today);
        if week <= this_week {
            return Err(CoreError::invalid("weekStart", "Pick a week after this one"));
        }
        if week > this_week + Duration::weeks(WEEKS_AHEAD) {
            return Err(CoreError::invalid("weekStart", "Pick a week no more than 8 weeks ahead"));
        }

        let kids = scope(ctx, req.student_ids).await?;
        let ids: Vec<String> = kids.iter().map(|s| s.id.clone()).collect();
        let mut refs = Refs::default();
        let student_refs: Vec<Value> = kids
            .iter()
            .map(|s| {
                let mut b = student_brief(s);
                b["ref"] = json!(refs.add("s", &s.id));
                b["age"] = json!(s.age_today(tz).max(0));
                b
            })
            .collect();

        // School days: Monday to Friday of the week (what the planner shows), by the household's
        // terms; outside every term after the last one, weekdays.
        let term_list = terms::list(pool, hid).await?;
        let cal = SchoolCalendar::from_terms(&term_list)?;
        let last = plan::last_term_end(&term_list);
        let day_refs: Vec<Value> = (0..5)
            .map(|i| week + Duration::days(i))
            .filter(|d| plan::school_day(&cal, last, *d))
            .map(|d| json!({ "ref": refs.add("d", &time::format_date(d)), "label": plan::day_label(d) }))
            .collect();
        if day_refs.is_empty() {
            return Err(CoreError::invalid("weekStart", "That week has no school days"));
        }

        // Categories: the shared ones and the students' own (academic first), never Appointment.
        let cats = categories::list(pool, hid).await?;
        let kind_of: HashMap<String, String> = cats.iter().map(|c| (c.id.clone(), c.kind.clone())).collect();
        let appointment = |cat: Option<&str>| cat.and_then(|c| kind_of.get(c)).is_some_and(|k| k == "appointment");
        let mut cat_ref: HashMap<String, String> = HashMap::new();
        let mut cat_refs: Vec<Value> = vec![];
        for c in &cats {
            if cat_refs.len() >= MAX_CATEGORIES {
                break;
            }
            // Another student's own category, or an Appointment one (its label can say what the
            // appointment is; appointment time is only ever "Busy"): not offered.
            if c.student_id.as_ref().is_some_and(|s| !ids.contains(s)) || c.kind == "appointment" {
                continue;
            }
            let r = refs.add("g", &c.id);
            let mut o = json!({ "ref": r, "label": cut(c.label.trim(), 60), "kind": cut(&c.kind, 20) });
            if let Some(s) = &c.student_id {
                o["student"] = json!(refs.add("s", s));
            }
            cat_ref.insert(c.id.clone(), r);
            cat_refs.push(o);
        }
        let mut category_by_student = BTreeMap::new();
        for s in &ids {
            let c = categories::by_key(pool, hid, &categories::student_key(s)).await?;
            category_by_student.insert(s.clone(), c.id);
        }

        // Rhythms: lanes in scope only; appointment blocks as "Busy".
        let mut rhythm_refs: Vec<Value> = vec![];
        for r in rhythms::list(pool, hid).await? {
            if rhythm_refs.len() >= MAX_RHYTHMS {
                break;
            }
            let mut blocks = vec![];
            for b in &r.blocks {
                if blocks.len() >= MAX_RHYTHM_BLOCKS {
                    break;
                }
                let Some(start) = hm(&b.start_time) else { continue };
                let raw: Vec<String> = serde_json::from_str(&b.lanes_json).unwrap_or_default();
                let together = raw.iter().any(|l| l == rhythms::TOGETHER);
                let l = lanes(&mut refs, &ids, &raw, together);
                if l.is_empty() {
                    continue;
                }
                let busy = appointment(Some(&b.category_id));
                let title = if busy { BUSY.to_string() } else { cut(b.title.trim(), 120) };
                let mut o = json!({ "title": title, "start": start, "minutes": b.duration_min.clamp(0, 1440),
                                    "lanes": l });
                if let Some(g) = cat_ref.get(&b.category_id).filter(|_| !busy) {
                    o["category"] = json!(g);
                }
                blocks.push(o);
            }
            if !blocks.is_empty() {
                rhythm_refs.push(json!({ "name": cut(r.name.trim(), 60), "blocks": blocks }));
            }
        }

        // Already in the week (household-local days): context only, no refs.
        let from = time::local_to_utc(week.and_hms_opt(0, 0, 0).expect("midnight"), tz);
        let to = time::local_to_utc((week + Duration::days(7)).and_hms_opt(0, 0, 0).expect("midnight"), tz);
        let window = (parse_hm(&h.day_end)? - parse_hm(&h.day_start)?).num_minutes();
        let mut planned: Vec<Value> = vec![];
        for o in all_occurrences(pool, hid, from, to).await? {
            if planned.len() >= MAX_PLANNED {
                break;
            }
            if o.status == "skipped" {
                continue;
            }
            let l = lanes(&mut refs, &ids, &o.student_ids, o.together);
            if l.is_empty() {
                continue;
            }
            let local = time::to_local(o.start_utc(), tz);
            let day = plan::day_label(local.date());
            let dated = o.source == "program" || o.source == "overlay";
            if dated && o.duration_min > window {
                planned.push(json!({ "day": day, "note": PROGRAM_DATE, "lanes": l }));
                continue;
            }
            let title = if o.source != "local" || appointment(o.category_id.as_deref()) {
                BUSY.to_string()
            } else {
                cut(o.title.trim(), 120)
            };
            planned.push(json!({ "day": day, "start": local.format("%H:%M").to_string(),
                                 "minutes": o.duration_min.clamp(0, 10080), "title": title, "lanes": l }));
        }

        // Unfinished one-off blocks of the last two weeks whose lesson or assignment is still open.
        let mut carry = BTreeMap::new();
        let mut carry_refs: Vec<Value> = vec![];
        for o in all_occurrences(pool, hid, now - Duration::days(CARRY_DAYS), now).await? {
            if carry_refs.len() >= MAX_CARRY {
                break;
            }
            let unfinished = o.status == "planned" || o.status == "now";
            if o.source != "local" || o.pinned || o.recurring || !unfinished || o.end_utc() >= now {
                continue;
            }
            if appointment(o.category_id.as_deref()) {
                continue;
            }
            let Some(student) = o.student_ids.iter().find(|s| ids.contains(s)) else { continue };
            let open = match (&o.lesson_id, &o.assignment_id) {
                (Some(l), _) => {
                    lessons::get(pool, hid, l).await.is_ok_and(|x| x.status == "planned" || x.status == "in_progress")
                }
                (None, Some(a)) => assignments::get(pool, hid, a)
                    .await
                    .is_ok_and(|x| x.row.status == "todo" || x.row.status == "in_progress"),
                (None, None) => false,
            };
            if !open {
                continue;
            }
            let key = format!("{}|{}", o.block_id, o.occurrence_start);
            carry_refs.push(json!({
                "ref": refs.add("o", &key),
                "title": cut(o.title.trim(), 120),
                "student": refs.add("s", student),
                "minutes": o.duration_min.clamp(0, 1440),
                "was": plan::day_label(time::local_date(o.start_utc(), tz)),
            }));
            carry.insert(
                key,
                Carry {
                    block_id: o.block_id.clone(),
                    occurrence_start: o.occurrence_start.clone(),
                    minutes: o.duration_min,
                },
            );
        }

        // The Unscheduled tray, overdue first.
        let mut items: Vec<tray::TrayItem> =
            tray::unscheduled(pool, hid, today).await?.into_iter().filter(|t| ids.contains(&t.student_id)).collect();
        items.sort_by_key(|t| t.carried_from.is_none());
        let mut work = BTreeMap::new();
        let mut work_refs: Vec<Value> = vec![];
        for t in items.into_iter().take(MAX_WORK) {
            let key = format!("{}:{}", t.kind, t.id);
            work_refs.push(json!({
                "ref": refs.add("tw", &key),
                "kind": t.kind,
                "title": cut(t.title.trim(), 120),
                "course": cut(t.course_title.trim(), 120),
                "student": refs.add("s", &t.student_id),
                "minutes": t.minutes.clamp(0, 1440),
                "overdue": t.carried_from.is_some(),
            }));
            work.insert(
                key,
                Work { kind: t.kind, id: t.id, title: t.title, student_id: t.student_id, minutes: t.minutes },
            );
        }

        let prompt = json!({
            "week": short_range(week, week + Duration::days(4)),
            "students": student_refs,
            "dayWindow": format!("{} to {}", plan::clock(&h.day_start), plan::clock(&h.day_end)),
            "days": day_refs,
            "planned": planned,
            "rhythms": rhythm_refs,
            "carryOvers": carry_refs,
            "dueWork": work_refs,
            "categories": cat_refs,
        });
        let keep = Keep { week_start: week, student_ids: ids.clone(), category_by_student, work, carry };
        let keep = serde_json::to_value(keep).map_err(CoreError::internal)?;
        Ok(Context::new(prompt, DataClass::D1, ids, refs).with_keep(keep))
    }
}

#[async_trait]
impl AiFeature for WeekPlan {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        self.build(ctx, req).await
    }

    /// The plan as one batch draft: every change checked now as its command will check it on
    /// accept. Ids, dates and UTC starts come from refs and code; a time outside the school day, a
    /// ref Hearth didn't give, or one piece of work used twice refuses the whole answer.
    async fn drafts(&self, ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let k: Keep = serde_json::from_value(c.keep.clone()).map_err(CoreError::internal)?;
        let hid = ctx.actor()?.household_id.clone();
        let h = household::get(ctx.pool(), &hid).await?;
        let summary = required_text("summary", out["summary"].as_str().unwrap_or(""))?;
        let mut used: HashSet<String> = HashSet::new();
        let mut parts = vec![];
        for (i, ch) in out["changes"].as_array().into_iter().flatten().enumerate() {
            let f = |name: &str| format!("changes[{i}].{name}");
            let text = |name: &str| ch[name].as_str().map(str::trim).filter(|s| !s.is_empty());
            let blank = |name: &str| CoreError::invalid(f(name), "This can't be blank");
            let day = time::parse_date(c.refs.id("d", text("day").unwrap_or(""), &f("day"))?)?;
            let start = text("start").ok_or_else(|| blank("start"))?;
            match ch["op"].as_str() {
                Some("add") => {
                    let given: Option<Vec<String>> = ch["students"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .enumerate()
                                .map(|(j, r)| {
                                    c.refs
                                        .id("s", r.as_str().unwrap_or(""), &format!("changes[{i}].students[{j}]"))
                                        .map(String::from)
                                })
                                .collect::<CoreResult<Vec<_>>>()
                        })
                        .transpose()?;
                    let category =
                        text("category").map(|r| c.refs.id("g", r, &f("category")).map(String::from)).transpose()?;
                    let together = ch["together"].as_bool().unwrap_or(false);
                    let mut add = AddBlock {
                        title: String::new(),
                        category_id: String::new(),
                        start_at: String::new(),
                        duration_min: 0,
                        student_ids: vec![],
                        together: false,
                        lesson_id: None,
                        assignment_id: None,
                        pinned: false,
                        notes: None,
                    };
                    if let Some(w) = text("work") {
                        let key = c.refs.id("tw", w, &f("work"))?;
                        if !used.insert(format!("tw:{key}")) {
                            return Err(CoreError::invalid(f("work"), "Each lesson or assignment can be placed once"));
                        }
                        let work = k.work.get(key).ok_or_else(|| CoreError::internal("unknown tray work"))?;
                        if together {
                            return Err(CoreError::invalid(f("together"), "This work is for one student"));
                        }
                        if given.as_ref().is_some_and(|g| *g != [work.student_id.clone()]) {
                            return Err(CoreError::invalid(f("students"), "This work is for another student"));
                        }
                        add.title = text("title").map(String::from).unwrap_or_else(|| work.title.clone());
                        // A lesson's own estimate may be longer than a plan's block: the default fits.
                        add.duration_min = ch["minutes"].as_i64().unwrap_or(work.minutes.clamp(5, 240));
                        add.category_id = match category {
                            Some(g) => g,
                            None => k
                                .category_by_student
                                .get(&work.student_id)
                                .cloned()
                                .ok_or_else(|| CoreError::internal("no category for the student"))?,
                        };
                        add.student_ids = vec![work.student_id.clone()];
                        if work.kind == "lesson" {
                            add.lesson_id = Some(work.id.clone());
                        } else {
                            add.assignment_id = Some(work.id.clone());
                        }
                    } else {
                        add.title = text("title").ok_or_else(|| blank("title"))?.to_string();
                        add.duration_min = ch["minutes"].as_i64().ok_or_else(|| blank("minutes"))?;
                        add.category_id = category.ok_or_else(|| blank("category"))?;
                        add.together = together;
                        if !together {
                            add.student_ids = given.filter(|g| !g.is_empty()).ok_or_else(|| blank("students"))?;
                        }
                    }
                    if !(5..=240).contains(&add.duration_min) {
                        return Err(CoreError::invalid(f("minutes"), "Minutes are 5 to 240"));
                    }
                    let at_hm = plan::school_time(&h, &f("start"), start, add.duration_min)?;
                    add.start_at = plan::utc_start(day, &at_hm, &h)?;
                    parts.push(
                        proposals::schedule_change(ctx, &hid, Change::Add(add))
                            .await
                            .map_err(|e| at("changes", i, e))?,
                    );
                }
                Some("move") => {
                    let key =
                        c.refs.id("o", text("occurrence").ok_or_else(|| blank("occurrence"))?, &f("occurrence"))?;
                    if !used.insert(format!("o:{key}")) {
                        return Err(CoreError::invalid(f("occurrence"), "Each block can be moved once"));
                    }
                    let cv = k.carry.get(key).ok_or_else(|| CoreError::internal("unknown carry-over"))?;
                    let at_hm = plan::school_time(&h, &f("start"), start, cv.minutes)?;
                    let mv = MoveBlock {
                        block_id: cv.block_id.clone(),
                        occurrence_start: cv.occurrence_start.clone(),
                        new_start: plan::utc_start(day, &at_hm, &h)?,
                        new_duration_min: Some(cv.minutes),
                        scope: Some(MoveScope::This),
                    };
                    parts.push(
                        proposals::schedule_change(ctx, &hid, Change::Move(mv))
                            .await
                            .map_err(|e| at("changes", i, e))?,
                    );
                }
                _ => return Err(CoreError::invalid(f("op"), "Use add or move")),
            }
        }
        if parts.is_empty() {
            return Err(CoreError::invalid("changes", "The plan has no changes"));
        }
        let meta = json!({ "weekStart": time::format_date(k.week_start), "studentIds": k.student_ids });
        Ok(vec![plan::batch(&summary, parts, meta)])
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;
    use hearth_core::scheduler::blocks::{self, NewBlock};

    use super::*;
    use crate::ai_features::testing::{AiKit, local_today};

    const SUMMARY: &str =
        "Gives Section 4.3 a Monday morning slot and moves last week's unfinished 4.1 lesson to Tuesday.";
    const NOTE: &str = "Eli got upset over fractions";

    struct Setup {
        /// Next week's Monday.
        target: NaiveDate,
        /// Last week's unfinished "Math 4.1" block (Eli, linked to `k.eli_lesson`).
        carry: String,
        carry_start: String,
        eli_cat: String,
    }

    /// Last week's Tuesday at 15:00Z, Eli's one-off "Math 4.1" (45 minutes, linked to the lesson
    /// "4.1", with a note that must never be sent) is still planned: the carry-over.
    async fn setup(a: &AiKit) -> Setup {
        let k = &a.k;
        let this_week = time::week_start(local_today(k).await);
        let eli_cat = categories::by_key(&k.app.pool, &k.guardian.household_id, &categories::student_key(&k.eli))
            .await
            .unwrap()
            .id;
        let tue = this_week - Duration::days(6);
        let b = k
            .guardian(
                "schedule.createBlock",
                json!({ "title": "Math 4.1", "categoryId": eli_cat,
                        "startAt": format!("{}T15:00:00Z", time::format_date(tue)),
                        "durationMin": 45, "studentIds": [k.eli], "lessonId": k.eli_lesson, "notes": NOTE }),
            )
            .await
            .unwrap();
        Setup {
            target: this_week + Duration::days(7),
            carry: b["id"].as_str().unwrap().to_string(),
            carry_start: b["startAt"].as_str().unwrap().to_string(),
            eli_cat,
        }
    }

    fn input(s: &Setup, eli: &str) -> Value {
        json!({ "weekStart": time::format_date(s.target), "studentIds": [eli] })
    }

    async fn hh(a: &AiKit) -> hearth_core::household::Household {
        household::get(&a.k.app.pool, &a.k.guardian.household_id).await.unwrap()
    }

    /// The S322 Check, part one: the plan lands in the drafts inbox as one batch (the diff), with
    /// ids, dates and UTC starts from code; nothing changes before accept.
    #[tokio::test]
    async fn week_plan_lands_in_the_drafts_inbox() {
        let a = AiKit::new("week_plan").await;
        let s = setup(&a).await;
        let h = hh(&a).await;
        let before = a.live_counts().await;

        let out = a.run(&a.k.guardian, "week_plan", input(&s, &a.k.eli)).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"]);
        let drafts = a.pending("week_plan").await;
        assert_eq!(drafts.len(), 1, "{drafts:#?}");
        assert_eq!(out["draftIds"], json!([drafts[0]["id"]]));
        assert_eq!(out["summary"], SUMMARY);
        let d = &drafts[0];
        assert_eq!((d["source"].as_str(), d["promptVersion"].as_str()), (Some("ai"), Some("week_plan@1")));
        assert_eq!((d["targetType"].as_str(), d["payload"]["op"].as_str()), (Some("schedule"), Some("batch")));
        let changes = d["payload"]["data"]["changes"].as_array().unwrap();
        assert_eq!(changes.len(), 2);

        let add = &changes[0];
        assert_eq!(add["op"], "create");
        assert_eq!(add["data"]["assignmentId"], json!(a.k.eli_assignment));
        assert_eq!(add["data"]["title"], "Section 4.3", "the tray title");
        assert_eq!(add["data"]["categoryId"], json!(s.eli_cat), "Eli's own category");
        assert_eq!(add["data"]["studentIds"], json!([a.k.eli]));
        assert_eq!(add["data"]["durationMin"], 45);
        assert_eq!(add["data"]["startAt"], json!(plan::utc_start(s.target, "09:00", &h).unwrap()));

        let mv = &changes[1];
        assert_eq!(mv["op"], "move");
        assert_eq!(mv["data"]["blockId"], json!(s.carry));
        assert_eq!(mv["data"]["occurrenceStart"], json!(s.carry_start));
        assert_eq!(mv["data"]["scope"], "this");
        assert_eq!(mv["data"]["newDuration"], 45);
        assert_eq!(mv["data"]["newStart"], json!(plan::utc_start(s.target + Duration::days(1), "10:00", &h).unwrap()));

        let meta = &d["payload"]["meta"];
        assert_eq!(meta["summary"], SUMMARY);
        assert_eq!(meta["weekStart"], json!(time::format_date(s.target)));
        assert_eq!(meta["changes"][1]["before"]["start"], json!(s.carry_start));
        assert_eq!(meta["changes"][1]["before"]["title"], "Math 4.1");
        assert_eq!(meta["changes"][0]["after"]["title"], "Section 4.3");

        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");

        // The model saw refs, titles and times: no names, ids or notes.
        let sent = a.sent();
        let target = time::format_date(s.target);
        for never in [
            "Eli",
            NOTE,
            "fractions",
            a.k.eli.as_str(),
            s.carry.as_str(),
            s.eli_cat.as_str(),
            a.k.eli_lesson.as_str(),
            a.k.eli_assignment.as_str(),
            a.k.course.as_str(),
            target.as_str(),
        ] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        for want in ["tw1", "o1", "d1", "Section 4.3", "Math 4.1", "Math 5", "8:00 to 15:00"] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }
        // The fixture has no dates or ids.
        let fixture =
            std::fs::read_to_string(crate::ai_features::testing::fixtures("week_plan").join("week_plan_1.json"))
                .unwrap();
        assert!(!regex::Regex::new(r"\d{4}-\d{2}-\d{2}").unwrap().is_match(&fixture), "no dates");
    }

    /// The S322 Check, part two: accepting applies the diff through the normal commands: the new
    /// block on Monday 9:00, the carry-over on Tuesday 10:00; never applied twice.
    #[tokio::test]
    async fn accepting_the_week_plan_applies_the_diff() {
        let a = AiKit::new("week_plan").await;
        let s = setup(&a).await;
        let h = hh(&a).await;
        a.run(&a.k.guardian, "week_plan", input(&s, &a.k.eli)).await.unwrap();
        let id = a.pending("week_plan").await[0]["id"].clone();
        let blocks_before = a.count("schedule_block").await;

        let r = a.k.guardian("draft.accept", json!({ "id": id })).await.unwrap();
        assert_eq!(r["draft"]["status"], "accepted");
        assert_eq!(r["result"]["results"].as_array().unwrap().len(), 2);
        assert_eq!(a.count("schedule_block").await, blocks_before + 1, "one block added, one moved");

        let from = plan::utc_start(s.target, "00:00", &h).unwrap();
        let to = plan::utc_start(s.target + Duration::days(7), "00:00", &h).unwrap();
        let week = a.k.guardian("schedule.listRange", json!({ "from": from, "to": to })).await.unwrap();
        let week = week.as_array().unwrap();
        let monday = plan::utc_start(s.target, "09:00", &h).unwrap();
        assert!(
            week.iter().any(|o| o["assignmentId"] == json!(a.k.eli_assignment) && o["start"] == json!(monday)),
            "{week:#?}"
        );
        let tuesday = plan::utc_start(s.target + Duration::days(1), "10:00", &h).unwrap();
        let moved = week.iter().find(|o| o["blockId"] == json!(s.carry)).expect("the carry-over is in the week");
        assert_eq!(moved["start"], json!(tuesday));
        assert_eq!(moved["durationMin"], 45);

        assert!(a.pending("week_plan").await.is_empty());
        assert!(matches!(a.k.guardian("draft.accept", json!({ "id": id })).await, Err(CoreError::Conflict(_))));
        assert_eq!(a.count("schedule_block").await, blocks_before + 1, "never applied twice");
    }

    /// When the carry-over is gone by accept time, the Monday block already created is deleted
    /// again: the guardian gets the whole plan or none of it, and the draft stays pending.
    #[tokio::test]
    async fn week_plan_is_all_or_nothing() {
        let a = AiKit::new("week_plan").await;
        let s = setup(&a).await;
        a.run(&a.k.guardian, "week_plan", input(&s, &a.k.eli)).await.unwrap();
        let id = a.pending("week_plan").await[0]["id"].clone();
        a.k.guardian("schedule.deleteBlock", json!({ "id": s.carry })).await.unwrap();
        let before = a.live_counts().await;
        let e = a.k.guardian("draft.accept", json!({ "id": id })).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        assert_eq!(a.live_counts().await, before, "the Monday block was undone");
        assert_eq!(a.k.guardian("draft.get", json!({ "id": id })).await.unwrap()["status"], "pending");
    }

    /// A time outside the school day, a ref Hearth didn't give and one piece of work placed twice
    /// each refuse the whole answer; nothing is stored.
    #[tokio::test]
    async fn week_plan_refuses_bad_answers() {
        let mut a = AiKit::new("week_plan").await;
        let s = setup(&a).await;
        let add =
            |day: &str, start: &str| json!({ "op": "add", "day": day, "start": start, "minutes": 45, "work": "tw1" });
        for (changes, want) in [
            (json!([add("d1", "14:30")]), "output.changes[0].start: Outside the school day (8:00–15:00)"),
            (
                json!([{ "op": "move", "occurrence": "o9", "day": "d2", "start": "10:00" }]),
                "output.changes[0].occurrence",
            ),
            (json!([add("d1", "09:00"), add("d2", "09:00")]), "output.changes[1].work"),
            (json!([add("d9", "09:00")]), "output.changes[0].day"),
            (
                json!([{ "op": "add", "day": "d1", "start": "09:00", "minutes": 30, "title": "Nature walk" }]),
                "output.changes[0].category",
            ),
            (
                json!([{ "op": "add", "day": "d1", "start": "09:00", "work": "tw1", "students": ["s9"] }]),
                "output.changes[0].students[0]",
            ),
        ] {
            let answer = json!({ "summary": "A plan.", "changes": changes });
            a.mock_with(|m| m.on("week_plan@1", [MockReply::Json(answer)]));
            let e = a.run(&a.k.guardian, "week_plan", input(&s, &a.k.eli)).await.unwrap_err();
            assert!(e.to_string().contains(want), "{want}: {e:?}");
        }
        assert_eq!(a.count("ai_draft").await, 0, "all or nothing");
    }

    /// Other calendars' events, program dates and appointment blocks reach the model only as
    /// "Busy" (a long program window as a dated note), never with their titles, and get no ref, so
    /// an answer can never move them (planning C6, C13, C24).
    #[tokio::test]
    async fn week_plan_never_moves_busy_or_program_time() {
        let mut a = AiKit::new("week_plan").await;
        let s = setup(&a).await;
        let h = hh(&a).await;
        let pool = a.k.app.pool.clone();
        let hid = a.k.guardian.household_id.clone();
        let tue = s.target + Duration::days(1);
        sqlx::query("INSERT INTO calendar_link (id,household_id,provider,config_json) VALUES ('cl1',?,'google','{}')")
            .bind(&hid)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO external_event (id,calendar_link_id,external_id,title,start_at,end_at,student_id)
             VALUES ('ev1','cl1','x1',?,?,?,?)",
        )
        .bind("Dr. Patel – OT eval")
        .bind(plan::utc_start(tue, "13:00", &h).unwrap())
        .bind(plan::utc_start(tue, "14:00", &h).unwrap())
        .bind(&a.k.eli)
        .execute(&pool)
        .await
        .unwrap();
        let together = categories::by_key(&pool, &hid, "together").await.unwrap().id;
        let appt = categories::by_key(&pool, &hid, "appointment").await.unwrap().id;
        let program = |title: &str, start: String, minutes: i64| NewBlock {
            title: title.into(),
            category_id: together.clone(),
            start_at: start,
            duration_min: minutes,
            together: true,
            source: Some("program".into()),
            ..Default::default()
        };
        let window = program(
            "TEFA application window",
            plan::utc_start(s.target + Duration::days(2), "08:00", &h).unwrap(),
            4320,
        );
        let info = program("TEFA info session", plan::utc_start(s.target, "13:00", &h).unwrap(), 60);
        let follow_up = NewBlock {
            title: "Dentist follow-up".into(),
            category_id: appt,
            start_at: plan::utc_start(s.target + Duration::days(3), "10:00", &h).unwrap(),
            duration_min: 60,
            student_ids: vec![a.k.eli.clone()],
            ..Default::default()
        };
        let mut ids = vec![];
        for b in [window, info, follow_up] {
            ids.push(blocks::insert(&pool, &hid, &b).await.unwrap().row.id);
        }

        a.run(&a.k.guardian, "week_plan", input(&s, &a.k.eli)).await.unwrap();
        let sent = a.sent();
        for never in ["Dr. Patel", "OT eval", "TEFA", "application window", "Dentist"] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        assert!(!sent.to_lowercase().contains("appointment"), "no Appointment category is offered: {sent}");
        assert_eq!(sent.matches("Busy").count() - 1, 3, "three taken slots (the template says Busy once): {sent}");
        assert!(sent.contains(PROGRAM_DATE), "{sent}");
        assert!(!sent.contains("o2"), "only the carry-over gets an o ref");
        for id in &ids {
            assert!(!sent.contains(id.as_str()));
        }
        // An answer that names a block with no ref is refused.
        let answer = json!({ "summary": "Move it.",
                             "changes": [{ "op": "move", "occurrence": "o2", "day": "d1", "start": "09:00" }] });
        a.mock_with(|m| m.on("week_plan@1", [MockReply::Json(answer)]));
        let e =
            a.run(&a.k.guardian, "week_plan", json!({ "weekStart": time::format_date(s.target) })).await.unwrap_err();
        assert!(e.to_string().contains("output.changes[0].occurrence"), "{e:?}");
    }

    /// Only unfinished one-off blocks whose lesson or assignment is still open are offered to move
    /// (planning C4, C5); without terms the week's five weekdays are its school days.
    #[tokio::test]
    async fn carry_overs_are_open_one_off_work_only() {
        let a = AiKit::new("week_plan").await;
        let s = setup(&a).await;
        let ctx = Ctx::new(a.k.app.clone(), Some(a.k.guardian.clone()), None);
        let c = WeekPlan.context(&ctx, input(&s, &a.k.eli)).await.unwrap();
        assert_eq!(c.prompt["carryOvers"].as_array().unwrap().len(), 1);
        assert_eq!(c.prompt["carryOvers"][0]["ref"], "o1");
        assert_eq!(c.prompt["days"].as_array().unwrap().len(), 5);
        assert_eq!(c.prompt["days"][0]["label"], json!(plan::day_label(s.target)));
        assert_eq!(c.prompt["dueWork"][0]["ref"], "tw1");
        assert_eq!(c.prompt["dueWork"][0]["title"], "Section 4.3");
        // A repeating block linked to the assignment, in the last two weeks: never a carry-over.
        let monday = s.target - Duration::days(7);
        a.k.guardian(
            "schedule.createBlock",
            json!({ "title": "Section 4.3", "categoryId": s.eli_cat,
                    "startAt": format!("{}T16:00:00Z", time::format_date(monday - Duration::days(7))),
                    "durationMin": 30, "rrule": "FREQ=DAILY;COUNT=3", "studentIds": [a.k.eli],
                    "assignmentId": a.k.eli_assignment }),
        )
        .await
        .unwrap();
        // The lesson is done: its block isn't offered either.
        lessons::set_status(&a.k.app.pool, &a.k.guardian, &a.k.eli_lesson, "done").await.unwrap();
        let c = WeekPlan.context(&ctx, input(&s, &a.k.eli)).await.unwrap();
        assert!(c.prompt["carryOvers"].as_array().unwrap().is_empty(), "{}", c.prompt["carryOvers"]);
        assert!(c.prompt["dueWork"].as_array().unwrap().is_empty(), "both are scheduled or done");
    }

    /// Past, current, too-far and non-Monday weeks, and bad student lists, are refused before the
    /// model is called.
    #[tokio::test]
    async fn week_plan_rejects_past_or_non_monday_weeks() {
        let a = AiKit::new("week_plan").await;
        let s = setup(&a).await;
        let this_week = s.target - Duration::days(7);
        let week = time::format_date;
        let cases = [
            (json!({ "weekStart": week(this_week) }), "weekStart", "Pick a week after this one"),
            (json!({ "weekStart": week(this_week - Duration::days(7)) }), "weekStart", "Pick a week after this one"),
            (
                json!({ "weekStart": week(s.target + Duration::days(1)) }),
                "weekStart",
                "Pick the Monday a week starts on",
            ),
            (
                json!({ "weekStart": week(this_week + Duration::weeks(9)) }),
                "weekStart",
                "Pick a week no more than 8 weeks ahead",
            ),
            (json!({ "weekStart": "next week" }), "weekStart", "Use a date like 2026-11-16"),
            (json!({ "weekStart": week(s.target), "studentIds": [] }), "studentIds", "Pick one to four students"),
            (
                json!({ "weekStart": week(s.target), "studentIds": [a.k.eli, a.k.eli] }),
                "studentIds",
                "Each student once",
            ),
        ];
        for (input, f, m) in cases {
            let e = a.run(&a.k.guardian, "week_plan", input).await.unwrap_err();
            assert!(matches!(&e, CoreError::Invalid { field, message } if field == f && message == m), "{e:?}");
        }
        // Eight weeks ahead is the furthest.
        let ctx = Ctx::new(a.k.app.clone(), Some(a.k.guardian.clone()), None);
        let far = json!({ "weekStart": week(this_week + Duration::weeks(8)) });
        assert!(WeekPlan.context(&ctx, far).await.is_ok());
        // An archived student.
        students::archive(&a.k.app.pool, &a.k.guardian, &a.k.june, true).await.unwrap();
        let e = a
            .run(&a.k.guardian, "week_plan", json!({ "weekStart": week(s.target), "studentIds": [a.k.june] }))
            .await
            .unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { message, .. } if message == "That student is archived"), "{e:?}");
        assert!(a.requests().is_empty(), "the model is never called");
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// A co-teacher (adult feature) can ask for every student; the plan goes to the guardian's
    /// inbox and the co-teacher learns only that it is waiting (planning C17). Students never
    /// reach it.
    #[tokio::test]
    async fn a_coteacher_week_plan_goes_to_the_guardian() {
        let a = AiKit::new("week_plan").await;
        let s = setup(&a).await;
        let out =
            a.run(&a.k.coteacher, "week_plan", json!({ "weekStart": time::format_date(s.target) })).await.unwrap();
        assert_eq!((out["status"].as_str(), out["count"].as_i64()), (Some("pending"), Some(1)));
        assert!(out.get("summary").is_none() && out.get("draftIds").is_none(), "{out}");
        let drafts = a.pending("week_plan").await;
        assert_eq!(drafts.len(), 1);
        assert_eq!(drafts[0]["payload"]["meta"]["studentIds"], json!([a.k.eli, a.k.june]));
        let e = a.k.as_student(&a.k.eli, "ai.run", json!({ "feature": "week_plan", "input": {} })).await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    }

    /// Another household's students are NotFound before anything is sent (planning C18).
    #[tokio::test]
    async fn week_plan_refuses_another_households_ids() {
        let mut a = AiKit::new("week_plan").await;
        let s = setup(&a).await;
        let b = a.other_household("week_plan").await;
        let e = a.run(&b, "week_plan", input(&s, &a.k.eli)).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);
    }
}
