//! S348 · Voice activity logging (`voice_logging`, D1, small tier, adult, never cached):
//! "Log by voice (AI)" on Today. A guardian says (or types) what the family did ("thirty minutes
//! of fractions and an hour nature walk"); the recording is turned into text on this Hearth
//! (ADR-146) and forgotten, and only the words go to the model, through the gateway (masked, and
//! to the cloud only if the guardian allowed it for this feature).
//!
//! The model only splits the words into activities and points at refs: that day's planned
//! occurrences not yet done (`o`), the block categories (`g`) and the students (`s`). It copies the
//! words said about time; code turns them into minutes ([`spoken`]) and checks they were said, so
//! no number the model writes is ever logged. Code also sets the start times (ending now, today;
//! from 09:00 on a past day) and whether each counts toward attendance
//! (`attendance::counts_toward`, the summary's own rule).
//!
//! A planned occurrence becomes a `schedule`/`status` draft (`schedule.setStatus`, done), and, when
//! the length said differs from the plan by 10 minutes or more, a `schedule`/`move` draft that
//! changes only that occurrence's length. Something done that wasn't planned becomes a
//! `schedule`/`log` draft (`schedule.logDone`: a one-off block already done). Nothing is written
//! until a guardian accepts a draft; attendance follows from the done blocks.

use std::sync::LazyLock;

use async_trait::async_trait;
use chrono::{Duration, NaiveDate, NaiveTime, Timelike, Utc};
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::ai::speech::{Heard, SttOptions};
use hearth_core::scheduler::conflicts::all_occurrences;
use hearth_core::scheduler::ops::Scope;
use hearth_core::time::{self, UtcTime, format_iso, parse_date};
use hearth_core::{CoreError, CoreResult, attendance, categories, courses, household, students};
use serde::Deserialize;
use serde_json::{Value, json};

use super::audio::{self, VOICE_LOG_MAX_MS};
use super::common::cut;
use super::spoken::{minutes, said_in};
use super::{AiFeature, Context, Refs, SpeechAudio};
use crate::Ctx;
use crate::commands::proposals::{self, AddBlock, Change, MoveBlock, Proposal};
use crate::registry::parse;

pub struct VoiceLogging;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("voice_logging").expect("voice_logging is in FEATURES"));

/// How far back a voice log may go.
pub const MAX_DAYS_BACK: i64 = 14;
/// The longest typed voice log.
pub const MAX_TEXT: usize = 2000;
/// A said length this far from the plan (or more) is shown, and offered as its own draft.
pub const LENGTH_DIFFERS_MIN: i64 = 10;
/// The most planned occurrences and categories the prompt lists.
const MAX_LISTED: usize = 40;
/// What the inbox shows of the words heard.
const HEARD_MAX: usize = 500;
/// The words the prompt carries (the input schema's `maxLength`).
const SAID_MAX: usize = 4000;
/// On a past day, unplanned activities are stacked from this local time.
const PAST_DAY_START: (u32, u32) = (9, 0);

const NOTHING_HEARD: &str = "Hearth couldn't make out any words in this recording";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    /// The household-local day it happened (`YYYY-MM-DD`); default today. Today or up to 14 days
    /// back.
    date: Option<String>,
    /// Exactly one of these: a recording (16 kHz WAV, base64; ADR-146) or typed words.
    audio: Option<String>,
    text: Option<String>,
}

/// An activity as the model wrote it (the output schema checked its shape).
#[derive(Deserialize)]
struct Activity {
    title: String,
    block: Option<String>,
    category: Option<String>,
    #[serde(default)]
    students: Vec<String>,
    #[serde(default)]
    together: bool,
    said: Option<String>,
}

/// "Thursday, November 12".
fn day_label(d: NaiveDate) -> String {
    d.format("%A, %B %-d").to_string()
}

/// Start times for unplanned activities of these lengths, in order (code, never the model).
/// `now` is set for today: they are stacked back from now, rounded down to 5 minutes, so the last
/// one ends now, and none starts before `day_start` (a log at 00:20 for an hour starts at 00:00).
/// On a past day they are stacked forward from `past_from` (09:00 household time).
pub fn stack_starts(lengths: &[i64], day_start: UtcTime, now: Option<UtcTime>, past_from: UtcTime) -> Vec<UtcTime> {
    match now {
        Some(now) => {
            let mut end = now.with_second(0).and_then(|t| t.with_nanosecond(0)).unwrap_or(now);
            end -= Duration::minutes(i64::from(end.minute() % 5));
            let mut out: Vec<UtcTime> = lengths
                .iter()
                .rev()
                .map(|m| {
                    let start = (end - Duration::minutes(*m)).max(day_start);
                    end = start;
                    start
                })
                .collect();
            out.reverse();
            out
        }
        None => {
            let mut start = past_from;
            lengths
                .iter()
                .map(|m| {
                    let s = start;
                    start += Duration::minutes(*m);
                    s
                })
                .collect()
        }
    }
}

fn first_name(display_name: &str) -> String {
    display_name.split_whitespace().next().unwrap_or_default().to_string()
}

#[async_trait]
impl AiFeature for VoiceLogging {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    /// What the asker typed (or said), checked against the sensitive-terms list (ADR-179).
    fn typed_fields(&self) -> &'static [&'static str] {
        &["said"]
    }

    fn listens(&self) -> bool {
        true
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        let actor = ctx.actor()?;
        let pool = ctx.pool();
        let hid = &actor.household_id;
        let tz = household::get(pool, hid).await?.tz();
        let today = time::local_date(Utc::now(), tz);
        let day = match req.date.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
            Some(d) => parse_date(d).map_err(|_| CoreError::invalid("date", "Use a date like 2026-11-12"))?,
            None => today,
        };
        if day > today || day < today - Duration::days(MAX_DAYS_BACK) {
            return Err(CoreError::invalid("date", "Pick today or one of the 14 days before it"));
        }
        let typed = match (req.audio.as_deref(), req.text.as_deref()) {
            (Some(_), Some(_)) => return Err(CoreError::invalid("text", "Record or type what you did, not both")),
            (None, None) => return Err(CoreError::invalid("text", "Say or type what you did")),
            (None, Some(t)) => {
                let t = t.trim();
                if t.is_empty() {
                    return Err(CoreError::invalid("text", "Say or type what you did"));
                }
                if t.chars().count() > MAX_TEXT {
                    return Err(CoreError::invalid("text", "Keep it to 2,000 characters"));
                }
                Some(t.to_string())
            }
            (Some(_), None) => None,
        };
        // A recording is checked in code before anything else is read.
        let pcm = match req.audio.as_deref() {
            Some(a) if typed.is_none() => Some(audio::from_base64(a, "audio", VOICE_LOG_MAX_MS)?),
            _ => None,
        };

        let mut refs = Refs::default();
        // Students first, then categories, then occurrences: refs follow this order.
        let kids = students::list(pool, hid, false).await?;
        let mut student_list = vec![];
        for s in &kids {
            let r = refs.add("s", &s.id);
            student_list.push(json!({ "ref": r, "name": cut(&first_name(&s.display_name), 60) }));
        }
        let mut category_list = vec![];
        let mut cats = serde_json::Map::new();
        for c in categories::list(pool, hid).await?.into_iter().take(MAX_LISTED) {
            let r = refs.add("g", &c.id);
            category_list.push(json!({ "ref": r, "label": cut(c.label.trim(), 60), "kind": cut(&c.kind, 20) }));
            cats.insert(c.id.clone(), json!({ "kind": c.kind, "mapped": c.compliance_subjects() }));
        }
        let start = time::local_to_utc(day.and_time(NaiveTime::MIN), tz);
        let end = time::local_to_utc((day + Duration::days(1)).and_time(NaiveTime::MIN), tz);
        let mut planned = vec![];
        let mut occ = serde_json::Map::new();
        for o in all_occurrences(pool, hid, start, end).await? {
            if planned.len() >= MAX_LISTED {
                break;
            }
            // Only the household's own blocks not marked done or skipped (never an imported event or
            // a program date).
            if o.source != "local" || matches!(o.status.as_str(), "done" | "skipped") {
                continue;
            }
            let r = refs.add("o", &format!("{}@{}", o.block_id, o.occurrence_start));
            let lanes: Vec<String> = o
                .student_ids
                .iter()
                .filter_map(|s| refs.ref_of(s).map(String::from))
                .filter(|r| r.starts_with('s'))
                .collect();
            planned.push(json!({
                "ref": r,
                "title": cut(o.title.trim(), 120),
                "students": lanes,
                "together": o.together,
                "minutes": o.duration_min.clamp(1, 600),
                "category": o.category_id.as_deref().and_then(|c| refs.ref_of(c)).filter(|r| r.starts_with('g')),
            }));
            occ.insert(
                r,
                json!({
                    "blockId": o.block_id,
                    "occurrenceStart": o.occurrence_start,
                    // Where it is now (an occurrence moved earlier keeps its original start as its id).
                    "start": o.start,
                    "durationMin": o.duration_min,
                    "title": o.title.trim(),
                    "categoryId": o.category_id,
                }),
            );
        }
        let said = typed.clone().unwrap_or_default();
        let prompt = json!({
            "date": day_label(day),
            "students": student_list,
            "planned": planned,
            "categories": category_list,
            "said": cut(&said, SAID_MAX),
        });
        let keep = json!({
            "date": day.format("%Y-%m-%d").to_string(),
            "dateLabel": day_label(day),
            "said": said,
            "occ": occ,
            "cats": cats,
            "students": kids.iter().map(|s| s.id.clone()).collect::<Vec<_>>(),
        });
        let subjects = kids.iter().map(|s| s.id.clone()).collect();
        let c = Context::new(prompt, DataClass::D1, subjects, refs).with_keep(keep);
        let Some(pcm) = pcm else { return Ok(c) };
        // Words to spell right, on this machine only: first names, category labels, course titles.
        let mut vocabulary: Vec<String> = kids.iter().map(|s| first_name(&s.display_name)).collect();
        vocabulary.extend(category_list.iter().filter_map(|g| g["label"].as_str().map(String::from)));
        vocabulary.extend(courses::list(pool, hid, None).await?.into_iter().map(|c| c.row.title.trim().to_string()));
        vocabulary.retain(|w| !w.is_empty());
        vocabulary.dedup();
        Ok(c.with_audio(SpeechAudio { pcm, options: SttOptions { language: None, vocabulary } }))
    }

    /// The words heard become what the prompt and the minutes check read.
    fn heard(&self, c: &mut Context, h: &Heard) -> CoreResult<()> {
        let text = h.transcript.text.trim();
        if text.is_empty() {
            return Err(CoreError::invalid("audio", NOTHING_HEARD));
        }
        c.prompt["said"] = json!(cut(text, SAID_MAX));
        c.keep["said"] = json!(text);
        Ok(())
    }

    async fn drafts(&self, ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let list: Vec<Activity> = serde_json::from_value(out["activities"].clone())
            .map_err(|_| CoreError::invalid("activities", "The answer has no activities"))?;
        let hid = ctx.actor()?.household_id.clone();
        let said_words = c.keep["said"].as_str().unwrap_or_default();
        let counts = |category_id: Option<&str>| {
            category_id.and_then(|id| c.keep["cats"].get(id)).is_some_and(|g| {
                let mapped: Vec<String> = serde_json::from_value(g["mapped"].clone()).unwrap_or_default();
                attendance::counts_toward(g["kind"].as_str().unwrap_or_default(), &mapped)
            })
        };
        let one_student: Option<String> = match c.keep["students"].as_array() {
            Some(a) if a.len() == 1 => a[0].as_str().map(String::from),
            _ => None,
        };

        let mut drafts: Vec<Proposal> = vec![];
        let mut unclear: Vec<String> = vec![];
        let mut seen_blocks: Vec<String> = vec![];
        // Unplanned activities, in order, waiting for their start times.
        let mut unplanned: Vec<(usize, String, String, i64, Vec<String>, bool)> = vec![];
        for (i, a) in list.iter().enumerate() {
            let title = a.title.trim().to_string();
            // 1. Minutes, only from words that were said.
            let said = a.said.as_deref().map(str::trim).filter(|p| !p.is_empty());
            let heard = said.filter(|p| said_in(p, said_words));
            let mins = heard.and_then(minutes);
            let not_heard = said.is_some() && heard.is_none();
            // Every student ref must be one Hearth gave, whatever the activity. A planned block keeps
            // its own lanes, so there the refs are only checked, never used.
            let mut ids = vec![];
            for (j, s) in a.students.iter().enumerate() {
                ids.push(c.refs.id("s", s, &format!("activities[{i}].students[{j}]"))?.to_string());
            }
            match (a.block.as_deref(), a.category.as_deref()) {
                // 2. A planned occurrence: mark it done.
                (Some(o), _) => {
                    c.refs.id("o", o, &format!("activities[{i}].block"))?;
                    let occ = &c.keep["occ"][o.trim()];
                    let key = o.trim().to_string();
                    if seen_blocks.contains(&key) {
                        continue;
                    }
                    seen_blocks.push(key);
                    let block_id = occ["blockId"].as_str().unwrap_or_default().to_string();
                    let start = occ["occurrenceStart"].as_str().unwrap_or_default().to_string();
                    let now_at = occ["start"].as_str().unwrap_or(&start).to_string();
                    let planned = occ["durationMin"].as_i64().unwrap_or_default();
                    let differs = mins.is_some_and(|m| (m - planned).abs() >= LENGTH_DIFFERS_MIN);
                    let mut meta = json!({
                        "title": occ["title"],
                        "planned": planned,
                        "said": mins,
                        "counts": counts(occ["categoryId"].as_str()),
                    });
                    if differs {
                        meta["note"] = json!("lengthDiffers");
                    }
                    if not_heard {
                        meta["warnings"] = json!(["minutes_not_heard"]);
                    }
                    drafts.push(Proposal {
                        target_type: "schedule",
                        target_id: Some(block_id.clone()),
                        op: "status",
                        data: json!({ "blockId": block_id, "occurrenceStart": start, "status": "done" }),
                        meta,
                    });
                    // The length said, as its own draft: accepting "done" alone keeps the plan's.
                    if let (true, Some(m)) = (differs, mins) {
                        let mv = MoveBlock {
                            block_id: block_id.clone(),
                            occurrence_start: start.clone(),
                            // Only the length changes: it stays where it is now.
                            new_start: now_at,
                            new_duration_min: Some(m),
                            scope: Some(Scope::This),
                        };
                        let mut p = proposals::schedule_change(ctx, &hid, Change::Move(mv)).await?;
                        if let Some(meta) = p.meta.as_object_mut() {
                            meta.insert("title".into(), occ["title"].clone());
                            meta.insert("said".into(), json!(m));
                            meta.insert("planned".into(), json!(planned));
                            meta.insert("lengthOnly".into(), json!(true));
                        }
                        drafts.push(p);
                    }
                }
                // 3. Something done that wasn't planned: log it, if code knows how long it took.
                (None, Some(g)) => {
                    let category_id = c.refs.id("g", g, &format!("activities[{i}].category"))?.to_string();
                    let Some(m) = mins else {
                        unclear.push(title);
                        continue;
                    };
                    let together = a.together;
                    if !together && ids.is_empty() {
                        match &one_student {
                            Some(s) => ids.push(s.clone()),
                            None => {
                                unclear.push(title);
                                continue;
                            }
                        }
                    }
                    if together {
                        ids.clear();
                    }
                    unplanned.push((drafts.len(), title, category_id, m, ids, together));
                    // Its place among the drafts is kept; the draft is made once times are set.
                    drafts.push(Proposal {
                        target_type: "schedule",
                        target_id: None,
                        op: "log",
                        data: Value::Null,
                        meta: Value::Null,
                    });
                }
                (None, None) => {
                    return Err(CoreError::invalid(
                        format!("activities[{i}]"),
                        "Name a planned block or a category for each activity",
                    ));
                }
            }
        }

        // 4. Start times, by code. Today: stacked back from now (rounded down to 5 minutes), so the
        // last one ends now, never before the day starts. A past day: stacked from 09:00.
        let tz = household::get(ctx.pool(), &hid).await?.tz();
        let day = parse_date(c.keep["date"].as_str().unwrap_or_default())?;
        let day_start = time::local_to_utc(day.and_time(NaiveTime::MIN), tz);
        let now = Utc::now();
        let (h, mi) = PAST_DAY_START;
        let past_from = time::local_to_utc(day.and_hms_opt(h, mi, 0).unwrap_or_default(), tz);
        let today = (day == time::local_date(now, tz)).then_some(now);
        let lengths: Vec<i64> = unplanned.iter().map(|u| u.3).collect();
        let starts = stack_starts(&lengths, day_start, today, past_from);
        for ((at, title, category_id, m, ids, together), start) in unplanned.into_iter().zip(starts) {
            let add = AddBlock {
                title: title.clone(),
                category_id: category_id.clone(),
                start_at: format_iso(start),
                duration_min: m,
                student_ids: ids,
                together,
                lesson_id: None,
                assignment_id: None,
                pinned: false,
                notes: None,
            };
            // Checked as the command will check it (category, lanes), never stored here.
            let mut p = proposals::schedule_change(ctx, &hid, Change::Add(add)).await?;
            p.op = "log";
            p.meta = json!({
                "title": title,
                "minutes": m,
                "counts": counts(Some(&category_id)),
                "startIsPlaceholder": true,
            });
            drafts[at] = p;
        }

        // 6. Nothing usable: say which ones, and store nothing.
        if drafts.is_empty() && !unclear.is_empty() {
            return Err(CoreError::invalid(
                "activities",
                format!(
                    "Hearth couldn't tell how long {} took. Say it again with the time, or add it by hand.",
                    unclear.join(", ")
                ),
            ));
        }
        // 5. Every draft names the voice log; the group's head says what was heard and what
        // couldn't be logged.
        let summary = format!("Voice log · {}", c.keep["dateLabel"].as_str().unwrap_or(""));
        for p in drafts.iter_mut() {
            if let Some(meta) = p.meta.as_object_mut() {
                meta.insert("summary".into(), json!(summary));
            }
        }
        if let Some(first) = drafts.first_mut() {
            let meta = first.meta.as_object_mut().expect("object");
            meta.insert("heard".into(), json!(cut(said_words, HEARD_MAX)));
            if !unclear.is_empty() {
                meta.insert("unclear".into(), json!(unclear));
            }
        }
        Ok(drafts)
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;
    use hearth_core::ai::types::Part;
    use hearth_core::scheduler::blocks::{self, NewBlock};
    use hearth_core::scheduler::ops;

    use super::*;
    use crate::ai_features::testing::{AiKit, local_today, speech_b64, warnings};

    const SAID: &str = "We did thirty minutes of fractions and an hour nature walk with June.";
    const WAV: &str = "we-did-fractions.wav";

    struct Day {
        today: NaiveDate,
        /// The household (its `tz()`).
        home: hearth_core::household::Household,
        /// Eli's 45-minute Math block today (one-off, planned).
        math: String,
        math_start: String,
        /// The Together category and its ref in the prompt.
        together: String,
        g_together: String,
    }

    /// Today in the household, with Eli's Math block at 08:00 local (the only planned occurrence
    /// that day that isn't done: the Kit's own blocks are on a fixed date) and a note on it that
    /// must never be sent.
    async fn day(a: &AiKit) -> Day {
        let pool = &a.k.app.pool;
        let hid = &a.k.guardian.household_id;
        let home = household::get(pool, hid).await.unwrap();
        let tz = home.tz();
        let today = local_today(&a.k).await;
        let eli_cat = categories::by_key(pool, hid, &categories::student_key(&a.k.eli)).await.unwrap().id;
        let math_start = format_iso(time::local_to_utc(today.and_hms_opt(8, 0, 0).unwrap(), tz));
        let math = blocks::insert(
            pool,
            hid,
            &NewBlock {
                title: "Math".into(),
                category_id: eli_cat,
                start_at: math_start.clone(),
                duration_min: 45,
                student_ids: vec![a.k.eli.clone()],
                notes: Some("PRIVATE-NOTE Eli cried over long division".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .row
        .id;
        let cats = categories::list(pool, hid).await.unwrap();
        let i = cats.iter().position(|c| c.key == "together").unwrap();
        Day { today, home, math, math_start, together: cats[i].id.clone(), g_together: format!("g{}", i + 1) }
    }

    fn reply(d: &Day, math_said: Option<&str>, walk_said: Option<&str>) -> MockReply {
        MockReply::Json(json!({ "activities": [
            { "title": "Fractions", "block": "o1", "category": null, "students": ["s1"], "together": false, "said": math_said },
            { "title": "Nature walk", "block": null, "category": d.g_together, "students": [], "together": true, "said": walk_said },
        ]}))
    }

    async fn kit(d: impl FnOnce(&Day) -> Vec<MockReply>) -> (AiKit, Day) {
        let mut a = AiKit::new("voice_logging").await.with_speech();
        let day = day(&a).await;
        let replies = d(&day);
        a.mock_with(|m| m.on("voice_logging@1", replies));
        (a, day)
    }

    fn date(d: NaiveDate) -> String {
        d.format("%Y-%m-%d").to_string()
    }

    /// Eli's minutes in attendance today.
    async fn minutes_today(a: &AiKit, d: &Day) -> i64 {
        let hid = &a.k.guardian.household_id;
        attendance::summary(&a.k.app.pool, hid, d.home.tz(), &a.k.eli, d.today, d.today).await.unwrap().minutes
    }

    /// Where the last activity starts if it ends "now" (rounded down to 5 minutes), at `t`.
    fn ends_at(t: UtcTime, mins: i64, d: &Day) -> String {
        let day_start = time::local_to_utc(d.today.and_time(NaiveTime::MIN), d.home.tz());
        format_iso(stack_starts(&[mins], day_start, Some(t), day_start)[0])
    }

    /// V1: a recording of what was done today becomes, in one group: Math marked done (its length as
    /// said offered too) and the walk logged as done, ending now; nothing changes before accept;
    /// accepting each updates attendance. The recording was heard here; only the words went on.
    #[tokio::test]
    async fn voice_log_proposes_done_blocks() {
        let (a, d) = kit(|d| vec![reply(d, Some("thirty minutes"), Some("an hour"))]).await;
        let before = a.live_counts().await;
        let minutes_before = minutes_today(&a, &d).await;
        let t0 = Utc::now();
        let out = a
            .run(&a.k.guardian, "voice_logging", json!({ "date": date(d.today), "audio": speech_b64(WAV) }))
            .await
            .unwrap();
        let t1 = Utc::now();
        let drafts = a.pending("voice_logging").await;
        assert_eq!(drafts.len(), 3, "{drafts:#?}");
        assert_eq!(out["summary"], format!("Voice log · {}", d.today.format("%A, %B %-d")));

        let done = &drafts[0];
        assert_eq!((done["targetType"].as_str(), done["payload"]["op"].as_str()), (Some("schedule"), Some("status")));
        assert_eq!(done["targetId"], json!(d.math));
        assert_eq!(
            done["payload"]["data"],
            json!({ "blockId": d.math, "occurrenceStart": d.math_start, "status": "done" })
        );
        let meta = &done["payload"]["meta"];
        assert_eq!(
            (&meta["title"], &meta["planned"], &meta["said"], &meta["note"], &meta["counts"]),
            (&json!("Math"), &json!(45), &json!(30), &json!("lengthDiffers"), &json!(true))
        );
        assert_eq!(meta["heard"], SAID, "the group's head shows what was heard");
        assert!(meta.get("warnings").is_none() && meta.get("unclear").is_none(), "{meta}");

        let length = &drafts[1];
        assert_eq!(length["payload"]["op"], "move");
        assert_eq!(length["payload"]["data"]["newDuration"], json!(30));
        assert_eq!(length["payload"]["data"]["newStart"], json!(d.math_start));
        assert_eq!(length["payload"]["meta"]["lengthOnly"], json!(true));

        let walk = &drafts[2];
        assert_eq!(walk["payload"]["op"], "log");
        let data = &walk["payload"]["data"];
        assert_eq!(
            (&data["title"], &data["categoryId"], &data["together"], &data["durationMin"]),
            (&json!("Nature walk"), &json!(d.together), &json!(true), &json!(60))
        );
        assert_eq!(data["studentIds"], json!([]));
        let start = data["startAt"].as_str().unwrap();
        assert!([ends_at(t0, 60, &d), ends_at(t1, 60, &d)].contains(&start.to_string()), "{start}");
        assert_eq!(
            walk["payload"]["meta"],
            json!({
                "title": "Nature walk", "minutes": 60, "counts": true, "startIsPlaceholder": true,
                "groupId": walk["payload"]["meta"]["groupId"], "part": 3, "of": 3, "summary": out["summary"],
            })
        );
        assert!(drafts.iter().all(|x| x["payload"]["meta"]["groupId"] == done["payload"]["meta"]["groupId"]));

        // Heard here (D1, local), then the words to the model.
        let rows: Vec<(String, String, bool)> =
            sqlx::query_as("SELECT outcome, data_class, provider_local FROM ai_call_log ORDER BY rowid")
                .fetch_all(&a.k.app.pool)
                .await
                .unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0], ("ok".into(), "D1".into(), true));
        assert_eq!(rows[1].0, "ok");
        assert_eq!(a.stt().calls(), 1);

        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");
        assert_eq!(minutes_today(&a, &d).await, minutes_before);

        a.k.guardian("draft.accept", json!({ "id": done["id"] })).await.unwrap();
        assert_eq!(minutes_today(&a, &d).await, minutes_before + 45, "the plan's length, until the length is accepted");
        a.k.guardian("draft.accept", json!({ "id": length["id"] })).await.unwrap();
        assert_eq!(minutes_today(&a, &d).await, minutes_before + 30, "the length the guardian said");
        let r = a.k.guardian("draft.accept", json!({ "id": walk["id"] })).await.unwrap();
        assert_eq!(r["result"]["status"], "done");
        assert_eq!(minutes_today(&a, &d).await, minutes_before + 90);
    }

    /// V2: typed words skip speech-to-text and make the same drafts; a recording and words together,
    /// or neither, are refused before anything is read.
    #[tokio::test]
    async fn typed_words_skip_speech() {
        let (a, d) = kit(|d| vec![reply(d, Some("thirty minutes"), Some("an hour"))]).await;
        a.run(&a.k.guardian, "voice_logging", json!({ "date": date(d.today), "text": SAID })).await.unwrap();
        let drafts = a.pending("voice_logging").await;
        let ops: Vec<&str> = drafts.iter().map(|x| x["payload"]["op"].as_str().unwrap()).collect();
        assert_eq!(ops, ["status", "move", "log"]);
        assert_eq!(drafts[0]["payload"]["meta"]["heard"], SAID);
        assert_eq!(a.stt().calls(), 0, "nothing was heard");
        assert_eq!(a.outcomes().await, ["ok"], "one log row: the model");

        for input in [json!({ "audio": speech_b64(WAV), "text": SAID }), json!({ "date": date(d.today) })] {
            let e = a.run(&a.k.guardian, "voice_logging", input).await.unwrap_err();
            assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "text"), "{e:?}");
        }
        let e = a.run(&a.k.guardian, "voice_logging", json!({ "text": "x".repeat(2001) })).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "text"), "{e:?}");
        assert_eq!(a.outcomes().await, ["ok"]);
    }

    /// V3: a time the model "copied" that wasn't said counts as not said: an unplanned activity
    /// without minutes is left for the guardian (`unclear`), a planned one is marked done with a
    /// "check minutes" warning; with nothing usable the run's error names them and nothing is stored.
    #[tokio::test]
    async fn minutes_come_from_what_was_said() {
        let (mut a, d) = kit(|d| vec![reply(d, Some("thirty minutes"), Some("forty minutes"))]).await;
        a.run(&a.k.guardian, "voice_logging", json!({ "text": SAID })).await.unwrap();
        let drafts = a.pending("voice_logging").await;
        let ops: Vec<&str> = drafts.iter().map(|x| x["payload"]["op"].as_str().unwrap()).collect();
        assert_eq!(ops, ["status", "move"], "the walk isn't logged: {drafts:#?}");
        let meta = &drafts[0]["payload"]["meta"];
        assert_eq!(meta["unclear"], json!(["Nature walk"]));
        assert!(drafts.iter().all(|x| x["payload"]["meta"].get("warnings").is_none()), "no warning on the others");
        assert_eq!(meta["said"], json!(30));
        for x in &drafts {
            a.k.guardian("draft.discard", json!({ "id": x["id"] })).await.unwrap();
        }

        a.mock_with(|m| m.on("voice_logging@1", [reply(&d, Some("forty minutes"), Some("an hour"))]));
        a.run(&a.k.guardian, "voice_logging", json!({ "text": SAID })).await.unwrap();
        let drafts = a.pending("voice_logging").await;
        let ops: Vec<&str> = drafts.iter().map(|x| x["payload"]["op"].as_str().unwrap()).collect();
        assert_eq!(ops, ["status", "log"], "no length draft for a length nobody said");
        let meta = &drafts[0]["payload"]["meta"];
        assert_eq!((&meta["said"], &meta["warnings"]), (&Value::Null, &json!(["minutes_not_heard"])));
        assert!(meta.get("note").is_none());
        for x in &drafts {
            a.k.guardian("draft.discard", json!({ "id": x["id"] })).await.unwrap();
        }

        let vague = MockReply::Json(json!({ "activities": [
            { "title": "Nature walk", "block": null, "category": d.g_together, "students": [], "together": true, "said": "a couple of hours" },
            { "title": "Baking", "block": null, "category": d.g_together, "students": [], "together": true, "said": null },
        ]}));
        a.mock_with(|m| m.on("voice_logging@1", [vague]));
        let words = "We took a couple of hours for the nature walk and did some baking.";
        let e = a.run(&a.k.guardian, "voice_logging", json!({ "text": words })).await.unwrap_err();
        let msg = e.to_string();
        assert!(msg.contains("couldn't tell how long Nature walk, Baking took"), "{msg}");
        assert_eq!(a.pending("voice_logging").await.len(), 0, "nothing stored");
    }

    /// V4: every ref is checked: a block ref Hearth never gave, a category ref used as a block (the
    /// schema), a student ref Hearth never gave; the answer is refused and nothing is stored.
    #[tokio::test]
    async fn refs_are_checked() {
        let (mut a, d) = kit(|_| vec![]).await;
        let walk = |students: Value| json!({ "title": "Walk", "block": null, "category": d.g_together, "students": students, "together": false, "said": "an hour" });
        let math = |block: &str| json!({ "title": "Math", "block": block, "category": null, "students": [], "together": false, "said": null });
        let math_by = json!([{ "title": "Math", "block": "o1", "category": null, "students": ["s9"], "together": false, "said": null }]);
        for activities in [json!([math("o9")]), json!([math("g1")]), json!([walk(json!(["s9"]))]), math_by] {
            a.mock_with(|m| m.on("voice_logging@1", [MockReply::Json(json!({ "activities": activities }))]));
            let e = a.run(&a.k.guardian, "voice_logging", json!({ "text": SAID })).await.unwrap_err();
            assert!(matches!(&e, CoreError::Unavailable(m) if m.contains("couldn't be")), "{e:?}");
        }
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// V5: the model gets first names masked, no ids, no block notes, and the words fenced as data.
    #[tokio::test]
    async fn prompt_masks_names_and_fences_words() {
        let (a, d) = kit(|d| vec![reply(d, Some("thirty minutes"), Some("an hour"))]).await;
        a.run(&a.k.guardian, "voice_logging", json!({ "audio": speech_b64(WAV) })).await.unwrap();
        let sent = a.sent();
        for never in ["Eli", "June", "Nick", "PRIVATE-NOTE", "long division", &d.math, &a.k.eli, &a.k.june, &d.together]
        {
            assert!(!sent.contains(never), "{never} was sent");
        }
        let at = sent.find("thirty minutes of fractions").expect("the words were sent");
        let open = sent[..at].rfind("<data>").expect("inside a data fence");
        assert!(!sent[open..at].contains("</data>"), "the words are fenced as data");
        assert!(sent[at..].contains("</data>"));
        // The request is JSON, so the prompt's quotes arrive escaped.
        let r = |x: &str| format!(r#"\"ref\": \"{x}\""#);
        assert!(sent.contains(&r("o1")) && sent.contains(&r("s1")) && sent.contains(&r(&d.g_together)), "refs only");
    }

    /// V6: only today and the 14 days before it; on a past day the walk starts at 09:00 local.
    #[tokio::test]
    async fn dates_are_limited() {
        let (a, d) = kit(|d| vec![reply(d, Some("thirty minutes"), Some("an hour"))]).await;
        for day in [d.today + Duration::days(1), d.today - Duration::days(15)] {
            let e =
                a.run(&a.k.guardian, "voice_logging", json!({ "date": date(day), "text": SAID })).await.unwrap_err();
            assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "date"), "{e:?}");
        }
        let e = a.run(&a.k.guardian, "voice_logging", json!({ "date": "soon", "text": SAID })).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "date"), "{e:?}");

        // Three days ago Math wasn't planned, so only the walk is logged (o1 is refused if it isn't
        // given; this reply names only the walk).
        let past = d.today - Duration::days(3);
        let mut a = a;
        let walk_only = MockReply::Json(json!({ "activities": [
            { "title": "Nature walk", "block": null, "category": d.g_together, "students": [], "together": true, "said": "an hour" },
        ]}));
        a.mock_with(|m| m.on("voice_logging@1", [walk_only]));
        a.run(&a.k.guardian, "voice_logging", json!({ "date": date(past), "text": SAID })).await.unwrap();
        let drafts = a.pending("voice_logging").await;
        let nine = format_iso(time::local_to_utc(past.and_hms_opt(9, 0, 0).unwrap(), d.home.tz()));
        assert_eq!(drafts.len(), 1);
        assert_eq!(drafts[0]["payload"]["data"]["startAt"], json!(nine));
        assert_eq!(drafts[0]["payload"]["meta"]["summary"], format!("Voice log · {}", past.format("%A, %B %-d")));
        // Accepting it logs a done block on that day.
        let r = a.k.guardian("draft.accept", json!({ "id": drafts[0]["id"] })).await.unwrap();
        assert_eq!(
            (r["result"]["status"].as_str(), r["result"]["startAt"].as_str()),
            (Some("done"), Some(nine.as_str()))
        );
    }

    /// V6 (code): stacking back from now never starts before the day does, and a past day stacks
    /// forward from 09:00.
    #[test]
    fn start_times_are_stacked_by_code() {
        let t = |s: &str| time::parse_iso(s).unwrap();
        let day_start = t("2026-11-12T06:00:00Z");
        let nine = t("2026-11-12T15:00:00Z");
        // 13:07 local → ends 13:05; the walk (60) is last, so it ends then; math (30) before it.
        let now = t("2026-11-12T19:07:31Z");
        let s = stack_starts(&[30, 60], day_start, Some(now), nine);
        assert_eq!(s, [t("2026-11-12T17:35:00Z"), t("2026-11-12T18:05:00Z")]);
        // 00:20 local, an hour: it starts at midnight.
        let s = stack_starts(&[60], day_start, Some(t("2026-11-12T06:20:00Z")), nine);
        assert_eq!(s, [day_start]);
        let s = stack_starts(&[30, 60], day_start, None, nine);
        assert_eq!(s, [nine, t("2026-11-12T15:30:00Z")]);
    }

    /// V7: with a cloud model allowed for D1, only the words go: the recording is heard here, and no
    /// request part is audio or binary.
    #[tokio::test]
    async fn cloud_gets_text_never_audio() {
        let mut a = AiKit::at("voice_logging", "https://api.example.com/v1", Some(DataClass::D1)).await.with_speech();
        let d = day(&a).await;
        a.mock_with(|m| m.on("voice_logging@1", [reply(&d, Some("thirty minutes"), Some("an hour"))]));
        a.run(&a.k.guardian, "voice_logging", json!({ "audio": speech_b64(WAV) })).await.unwrap();
        let reqs = a.requests();
        assert_eq!(reqs.len(), 1);
        for m in &reqs[0].messages {
            assert!(m.parts.iter().all(|p| matches!(p, Part::Text(_))), "only text is sent");
        }
        assert!(a.sent().contains("thirty minutes of fractions"));
        assert!(!a.sent().contains("June"), "the name said is masked");
        let rows: Vec<(String, bool)> =
            sqlx::query_as("SELECT provider_id, provider_local FROM ai_call_log ORDER BY rowid")
                .fetch_all(&a.k.app.pool)
                .await
                .unwrap();
        assert_eq!(rows[0], ("speech:whisper.cpp".into(), true), "heard on this Hearth");
        assert!(!rows[1].1, "the words went to the cloud model");
    }

    /// Nothing heard in the recording is the run's error: the model is never asked, nothing stored.
    #[tokio::test]
    async fn nothing_heard_asks_no_model() {
        let a = AiKit::new("voice_logging").await.with_stt(hearth_core::ai::speech::mock::FakeStt::new().on(""));
        let e = a.run(&a.k.guardian, "voice_logging", json!({ "audio": speech_b64(WAV) })).await.unwrap_err();
        assert!(e.to_string().contains("couldn't make out any words"), "{e}");
        assert!(a.requests().is_empty(), "no model was asked");
        assert_eq!(a.count("ai_draft").await, 0);
        assert_eq!(a.outcomes().await, ["ok"], "only the engine's row");
    }

    /// The length said changes only the length: an occurrence of a repeating block that was moved
    /// earlier today stays where it was moved to (its id is still its original start).
    #[tokio::test]
    async fn length_draft_keeps_a_moved_occurrence_where_it_is() {
        let (mut a, d) = kit(|_| vec![]).await;
        let pool = a.k.app.pool.clone();
        let hid = a.k.guardian.household_id.clone();
        let tz = d.home.tz();
        ops::set_status(&pool, &a.k.guardian, &d.math, &d.math_start, "done").await.unwrap();
        let eli_cat = categories::by_key(&pool, &hid, &categories::student_key(&a.k.eli)).await.unwrap().id;
        let at = |day: NaiveDate, h: u32| format_iso(time::local_to_utc(day.and_hms_opt(h, 0, 0).unwrap(), tz));
        let reading = NewBlock {
            title: "Reading".into(),
            category_id: eli_cat,
            start_at: at(d.today - Duration::days(1), 7),
            duration_min: 45,
            student_ids: vec![a.k.eli.clone()],
            rrule: Some("FREQ=DAILY".into()),
            ..Default::default()
        };
        let reading = blocks::insert(&pool, &hid, &reading).await.unwrap().row.id;
        let (original, moved) = (at(d.today, 7), at(d.today, 11));
        ops::move_occurrence(&pool, &a.k.guardian, &reading, &original, &moved, None, Scope::This).await.unwrap();

        let said = MockReply::Json(json!({ "activities": [
            { "title": "Reading", "block": "o1", "category": null, "students": ["s1"], "together": false, "said": "thirty minutes" },
        ]}));
        a.mock_with(|m| m.on("voice_logging@1", [said]));
        a.run(&a.k.guardian, "voice_logging", json!({ "text": SAID })).await.unwrap();
        let drafts = a.pending("voice_logging").await;
        let ops_: Vec<&str> = drafts.iter().map(|x| x["payload"]["op"].as_str().unwrap()).collect();
        assert_eq!(ops_, ["status", "move"], "{drafts:#?}");
        assert_eq!(drafts[0]["payload"]["data"]["occurrenceStart"], json!(original));
        assert_eq!(drafts[1]["payload"]["data"]["newStart"], json!(moved), "it isn't moved back");
        for x in &drafts {
            a.k.guardian("draft.accept", json!({ "id": x["id"] })).await.unwrap();
        }
        let start = time::local_to_utc(d.today.and_time(NaiveTime::MIN), tz);
        let occ = all_occurrences(&pool, &hid, start, start + Duration::days(1))
            .await
            .unwrap()
            .into_iter()
            .find(|o| o.block_id == reading)
            .unwrap();
        assert_eq!((occ.start.as_str(), occ.duration_min, occ.status.as_str()), (moved.as_str(), 30, "done"));
    }

    /// V8: an occurrence already done before the run is neither offered nor proposed.
    #[tokio::test]
    async fn matched_block_already_done_is_skipped() {
        let (a, d) = kit(|d| vec![reply(d, Some("thirty minutes"), Some("an hour"))]).await;
        ops::set_status(&a.k.app.pool, &a.k.guardian, &d.math, &d.math_start, "done").await.unwrap();
        let pool = &a.k.app.pool;
        let hid = &a.k.guardian.household_id;
        let eli_cat = categories::by_key(pool, hid, &categories::student_key(&a.k.eli)).await.unwrap().id;
        let start = format_iso(time::local_to_utc(d.today.and_hms_opt(10, 0, 0).unwrap(), d.home.tz()));
        let spelling = NewBlock {
            title: "Spelling".into(),
            category_id: eli_cat,
            start_at: start.clone(),
            duration_min: 30,
            student_ids: vec![a.k.eli.clone()],
            ..Default::default()
        };
        let spelling = blocks::insert(pool, hid, &spelling).await.unwrap().row.id;
        a.run(&a.k.guardian, "voice_logging", json!({ "text": SAID })).await.unwrap();
        let sent = a.sent();
        assert!(sent.contains("Spelling") && !sent.contains("Math"), "the done block isn't offered");
        let drafts = a.pending("voice_logging").await;
        assert_eq!(drafts[0]["payload"]["data"]["blockId"], json!(spelling), "o1 is the block not yet done");
        assert!(drafts.iter().all(|x| x["targetId"] != json!(d.math)));
    }

    /// ADR-179: the words of a voice log are checked on this Hearth, typed or heard. A behavior
    /// note typed in, or a health detail heard in a recording, still makes the drafts, and every
    /// draft of the log records the class.
    #[tokio::test]
    async fn voice_log_words_are_checked_typed_or_heard() {
        let (a, d) = kit(|d| vec![reply(d, Some("thirty minutes"), Some("an hour"))]).await;
        let typed = format!("{SAID} Eli had a meltdown over the worksheet.");
        a.run(&a.k.guardian, "voice_logging", json!({ "date": date(d.today), "text": typed })).await.unwrap();
        let drafts = a.pending("voice_logging").await;
        assert_eq!(drafts.len(), 3);
        assert!(drafts.iter().all(|x| warnings(x) == ["sensitive_d2"]), "{drafts:#?}");
        for x in &drafts {
            a.k.guardian("draft.discard", json!({ "id": x["id"] })).await.unwrap();
        }

        let heard = format!("{SAID} June needs her inhaler before walks.");
        let mut a =
            AiKit::new("voice_logging").await.with_stt(hearth_core::ai::speech::mock::FakeStt::new().on(&heard));
        let d = day(&a).await;
        let replies = vec![reply(&d, Some("thirty minutes"), Some("an hour"))];
        a.mock_with(|m| m.on("voice_logging@1", replies));
        a.run(&a.k.guardian, "voice_logging", json!({ "date": date(d.today), "audio": speech_b64(WAV) }))
            .await
            .unwrap();
        assert_eq!(a.stt().calls(), 1);
        assert!(a.sent().contains("her inhaler before walks"), "the words heard were sent unchanged");
        let drafts = a.pending("voice_logging").await;
        assert!(!drafts.is_empty());
        assert!(drafts.iter().all(|x| warnings(x) == ["sensitive_d3"]), "{drafts:#?}");
    }
}
