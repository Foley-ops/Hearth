//! Read tools a feature's model may call before it answers (Ask Hearth, S340).
//!
//! The tools are Hearth's own MCP read tools (`commands::mcp::ASK_TOOLS`), run in-process as the
//! guardian who asked, plus [`TIME_TOTALS`], which exists only here. The model never sees or
//! sends an id:
//! - **Refs in.** Every id argument must be a ref Hearth handed out, of the right kind
//!   ([`unmask_args`]); a raw id, or a ref Hearth never gave, is refused before the tool runs.
//! - **Refs out, fail-closed.** Every id in a result becomes a ref ([`mask_ids`]). A key that
//!   names an id Hearth has no kind for is removed, and any string that still looks like an id is
//!   swapped for its ref or `[record]`, so a new field in a read tool can never leak one.
//! - **Small results.** A result is cut to what answering needs ([`slim`]: values removed, never
//!   computed) and refused over [`MAX_RESULT`] bytes.
//!
//! This file is the one documented exception to "no registry round trip" for context builders:
//! it calls `mcp::call_read_tool`, the MCP read handlers themselves (read scope, already scoped to
//! the actor's household and allow-listed by ADR-104).

use std::sync::LazyLock;

use chrono::{NaiveDate, Utc};
use hearth_core::ai::types::{ToolCall, ToolSpec};
use hearth_core::ai::validate;
use hearth_core::analytics::Range;
use hearth_core::time::{format_date, parse_date};
use hearth_core::{CoreError, CoreResult, attendance, household, students};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Refs, common, records};
use crate::Ctx;
use crate::commands::mcp;
use crate::registry::parse;

/// Hearth's own time totals: in-process only, never an MCP tool.
pub const TIME_TOTALS: &str = "hearth_time_totals";
/// Tool turns one run may take.
pub const MAX_LOOKUPS: usize = 6;
/// The largest tool result sent back, in bytes, after ids are masked.
pub const MAX_RESULT: usize = 24_000;
/// Longer lists are cut to this many entries (with `"truncated": true`).
pub const MAX_LIST: usize = 40;
/// The longest range the time totals cover, in days.
const MAX_TOTAL_DAYS: i64 = 400;

/// Id keys and the ref kind their values take (the letters in this module's parent docs).
const KEY_KIND: &[(&str, &str)] = &[
    ("studentId", "s"),
    ("studentIds", "s"),
    ("courseId", "c"),
    ("assignmentId", "a"),
    ("blockId", "b"),
    ("lessonId", "l"),
    ("textbookId", "x"),
    ("bookId", "k"),
    ("structureNodeId", "n"),
    ("nodeId", "n"),
    ("categoryId", "g"),
    ("termId", "t"),
    ("unitId", "u"),
];

/// A bare `id` takes its kind from the list it is in. An `id` anywhere else is removed.
const ARRAY_KIND: &[(&str, &str)] = &[
    ("students", "s"),
    ("courses", "c"),
    ("assignments", "a"),
    ("entries", "r"),
    ("reading", "r"),
    ("textbooks", "x"),
    ("nodes", "n"),
    ("children", "n"),
    ("flags", "f"),
];

/// Hearth's ids (`ids::new_id`, ULIDs).
static ULID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b[0-9A-HJKMNP-TV-Z]{26}\b").expect("ulid"));

fn kind_for(table: &[(&str, &'static str)], key: &str) -> Option<&'static str> {
    table.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

fn is_id_key(key: &str) -> bool {
    key == "id" || key.ends_with("Id") || key.ends_with("Ids") || key.ends_with("_id")
}

/// The time totals' input schema (the same rules as the MCP tools' schemas).
fn time_totals_schema() -> Value {
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "type": "object",
        "properties": {
            "studentId": { "type": "string", "pattern": "^[A-Za-z0-9_-]{1,64}$" },
            "from": { "type": "string", "pattern": "^\\d{4}-\\d{2}-\\d{2}$", "description": "First day, in household dates." },
            "to": { "type": "string", "pattern": "^\\d{4}-\\d{2}-\\d{2}$", "description": "Last day, in household dates." }
        },
        "required": ["studentId"],
        "additionalProperties": false
    })
}

/// The model's view of these tools: the MCP read tools' published specs, plus the time totals.
pub fn specs(names: &[&str]) -> Vec<ToolSpec> {
    let mut out = mcp::tool_specs(names);
    if names.contains(&TIME_TOTALS) {
        out.push(ToolSpec {
            name: TIME_TOTALS.into(),
            description: "Totals the school time Hearth counted for one student over a date range, from the \
                          blocks marked done on the calendar: school days, minutes, hours, and minutes by \
                          subject. Without dates, the current term. Shares: time totals."
                .into(),
            parameters: time_totals_schema(),
        });
    }
    out
}

/// Run one tool call the model made: allowed, its arguments parsed and checked against the tool's
/// schema, refs turned into ids, the tool run as `ctx`'s actor, and its result slimmed, masked and
/// size-checked. An error goes back to the model as the tool's result (it may correct itself).
pub async fn run(ctx: &Ctx, allowed: &[&str], refs: &mut Refs, tc: &ToolCall) -> CoreResult<Value> {
    let name = tc.name.as_str();
    if !allowed.contains(&name) {
        return Err(CoreError::invalid("tool", "Ask Hearth can't use that tool"));
    }
    let spec = specs(&[name])
        .into_iter()
        .next()
        .ok_or_else(|| CoreError::invalid("tool", "Ask Hearth can't use that tool"))?;
    let mut args = match &tc.arguments {
        Some(v) => v.clone(),
        None if tc.arguments_raw.trim().is_empty() => json!({}),
        None => serde_json::from_str(&tc.arguments_raw)
            .map_err(|_| CoreError::invalid("arguments", "Those arguments weren't valid JSON"))?,
    };
    if args.is_null() {
        args = json!({});
    }
    let validator = validate::compile(&spec.parameters)?;
    validate::check(&validator, &args).map_err(|errs| CoreError::invalid("arguments", errs.join("; ")))?;
    unmask_args(&mut args, refs)?;
    let mut out = if name == TIME_TOTALS {
        time_totals(ctx, args).await?
    } else {
        mcp::call_read_tool(ctx.clone(), name, args).await?
    };
    slim(name, &mut out);
    mask_ids(&mut out, refs);
    if out.to_string().len() > MAX_RESULT {
        return Err(CoreError::invalid("result", "That answer was too large; ask for a shorter range or one student"));
    }
    Ok(out)
}

/// A tool's error as the model may read it: any id in it becomes its ref or `[record]`.
pub fn error_text(e: &CoreError, refs: &Refs) -> String {
    sweep(&e.to_string(), refs)
}

/// Refs → ids in a tool's arguments. Every id key must hold refs of its kind that Hearth gave; any
/// other id-like key is refused, so the model can never pass a raw id.
pub fn unmask_args(v: &mut Value, refs: &Refs) -> CoreResult<()> {
    match v {
        Value::Object(m) => {
            for (k, x) in m.iter_mut() {
                match (kind_for(KEY_KIND, k), x) {
                    (Some(kind), Value::String(s)) => *s = refs.id(kind, s, k)?.to_string(),
                    (Some(kind), Value::Array(a)) => {
                        for e in a {
                            match e {
                                Value::String(s) => *s = refs.id(kind, s, k)?.to_string(),
                                _ => {
                                    return Err(CoreError::invalid(
                                        k.clone(),
                                        "That isn't one of the records Hearth gave the AI",
                                    ));
                                }
                            }
                        }
                    }
                    (Some(_), Value::Null) => {}
                    (Some(_), _) => {
                        return Err(CoreError::invalid(k.clone(), "That isn't one of the records Hearth gave the AI"));
                    }
                    (None, _) if is_id_key(k) => {
                        return Err(CoreError::invalid(k.clone(), "That isn't one of the records Hearth gave the AI"));
                    }
                    (None, x) => unmask_args(x, refs)?,
                }
            }
            Ok(())
        }
        Value::Array(a) => a.iter_mut().try_for_each(|x| unmask_args(x, refs)),
        _ => Ok(()),
    }
}

/// Ids → refs in a tool's result, fail-closed: mapped id keys become refs (a bare `id` by the list
/// it is in, keeping the record's title for citations), other id keys are removed, and any
/// remaining id-shaped string becomes its ref or `[record]`.
pub fn mask_ids(v: &mut Value, refs: &mut Refs) {
    mask_in(v, refs, None);
    // After every id key is mapped, so a stray id gets the ref its record was given anywhere.
    sweep_ids(v, refs);
}

fn mask_in(v: &mut Value, refs: &mut Refs, list_kind: Option<&'static str>) {
    match v {
        Value::Object(m) => {
            let title = ["title", "name"].iter().find_map(|k| m.get(*k).and_then(Value::as_str)).map(str::to_string);
            let keys: Vec<String> = m.keys().cloned().collect();
            for k in keys {
                if k == "id" {
                    match (list_kind, m.get("id").and_then(Value::as_str).map(str::to_string)) {
                        (Some(kind), Some(id)) => {
                            let r = refs.add(kind, &id);
                            if let Some(t) = &title {
                                refs.set_title(&r, t);
                            }
                            m.insert(k, json!(r));
                        }
                        _ => {
                            m.remove(&k);
                        }
                    }
                } else if let Some(kind) = kind_for(KEY_KIND, &k) {
                    let keep = match m.get_mut(&k) {
                        Some(Value::String(s)) => {
                            *s = refs.add(kind, s);
                            true
                        }
                        Some(Value::Array(a)) => {
                            a.retain(Value::is_string);
                            for e in a.iter_mut() {
                                if let Value::String(s) = e {
                                    *s = refs.add(kind, s);
                                }
                            }
                            true
                        }
                        Some(Value::Null) => true,
                        _ => false,
                    };
                    if !keep {
                        m.remove(&k);
                    }
                } else if is_id_key(&k) {
                    m.remove(&k);
                } else if let Some(x) = m.get_mut(&k) {
                    let kind = if x.is_array() { kind_for(ARRAY_KIND, &k) } else { None };
                    mask_in(x, refs, kind);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| mask_in(x, refs, list_kind)),
        _ => {}
    }
}

/// Every id-shaped string in `v` → its ref, else `[record]` (the model's own tool arguments, as
/// they go back to it: a raw id it made up is never resent). Object keys too: a map keyed by id
/// (`{"<id>": 30}`) never sends its keys.
pub fn sweep_ids(v: &mut Value, refs: &Refs) {
    match v {
        Value::String(s) => *s = sweep(s, refs),
        Value::Array(a) => a.iter_mut().for_each(|x| sweep_ids(x, refs)),
        Value::Object(m) if m.keys().any(|k| ULID.is_match(k)) => {
            for (k, mut x) in std::mem::take(m) {
                sweep_ids(&mut x, refs);
                m.insert(sweep(&k, refs), x);
            }
        }
        Value::Object(m) => m.values_mut().for_each(|x| sweep_ids(x, refs)),
        _ => {}
    }
}

/// Any id-shaped text → the ref already given for it, else `[record]`.
fn sweep(s: &str, refs: &Refs) -> String {
    ULID.replace_all(s, |c: &regex::Captures| refs.ref_of(&c[0]).unwrap_or("[record]").to_string()).into_owned()
}

/// What answering needs from a tool's result: values are only removed, never computed. The
/// Progress summary keeps its range, the flags shown (title, detail, chart, days), each course's
/// grade baseline and latest trend point, and the textbooks' titles; every list is then cut to
/// [`MAX_LIST`] entries.
pub fn slim(name: &str, v: &mut Value) {
    if name == "hearth_get_progress" {
        let s = v.get("summary").cloned().unwrap_or(Value::Null);
        let flags: Vec<Value> = s["flags"]["shown"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|f| json!({ "title": f["title"], "detail": f["detail"], "metric": f["metric"], "from": f["from"], "to": f["to"] }))
            .collect();
        let courses: Vec<Value> = s["courses"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| {
                json!({
                    "courseId": c["courseId"],
                    "title": c["title"],
                    "gradeBaseline": c["c1"]["baseline"],
                    "latestTrend": c["c1"]["ewma"].as_array().and_then(|e| e.last()).cloned().unwrap_or(Value::Null),
                })
            })
            .collect();
        let textbooks: Vec<Value> = s["textbooks"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| json!({ "textbookId": t["textbookId"], "title": t["title"] }))
            .collect();
        *v = json!({ "summary": { "scope": s["scope"], "flags": flags, "courses": courses, "textbooks": textbooks } });
    }
    cut_lists(v);
}

fn cut_lists(v: &mut Value) {
    match v {
        Value::Object(m) => {
            let mut cut = false;
            for x in m.values_mut() {
                if let Value::Array(a) = x
                    && a.len() > MAX_LIST
                {
                    a.truncate(MAX_LIST);
                    cut = true;
                }
                cut_lists(x);
            }
            if cut {
                m.insert("truncated".into(), json!(true));
            }
        }
        Value::Array(a) => {
            a.truncate(MAX_LIST);
            a.iter_mut().for_each(cut_lists);
        }
        _ => {}
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TimeReq {
    student_id: String,
    from: Option<String>,
    to: Option<String>,
}

fn day(field: &str, s: &str) -> CoreResult<NaiveDate> {
    parse_date(s).map_err(|_| CoreError::invalid(field, "Use a date like 2026-11-09"))
}

/// `hearth_time_totals`: the school time Hearth counted for one student (attendance, from done
/// calendar blocks), as the Compliance hours do. Every number is code's: days, minutes, hours to
/// one decimal, and minutes by subject. Without dates: the current term, else the last 12 weeks.
async fn time_totals(ctx: &Ctx, args: Value) -> CoreResult<Value> {
    let r: TimeReq = parse(args)?;
    let actor = ctx.actor()?.clone();
    let pool = ctx.pool();
    let s = students::get_in(pool, &actor, &r.student_id).await?;
    let tz = household::get(pool, &actor.household_id).await?.tz();
    let today = common::local_today(ctx, Utc::now()).await?;
    let term = match records::term_scope(ctx, None).await {
        Ok(t) => Some((t.from, t.to)),
        Err(CoreError::Invalid { .. }) => None,
        Err(e) => return Err(e),
    };
    let to = match &r.to {
        Some(d) => day("to", d)?,
        None => term.map(|(_, b)| b).unwrap_or(today),
    };
    let from = match &r.from {
        Some(d) => day("from", d)?,
        None => term.map(|(a, _)| a).unwrap_or_else(|| Range::Term.bounds(to, None).0),
    };
    if to < from {
        return Err(CoreError::invalid("to", "The last day is before the first day"));
    }
    if (to - from).num_days() + 1 > MAX_TOTAL_DAYS {
        return Err(CoreError::invalid("to", format!("Ask for at most {MAX_TOTAL_DAYS} days at a time")));
    }
    let a = attendance::summary(pool, &actor.household_id, tz, &s.id, from, to).await?;
    Ok(json!({
        "studentId": s.id,
        "from": format_date(from),
        "to": format_date(to),
        "schoolDays": a.days,
        "minutes": a.minutes,
        "hours": format!("{:.1}", a.minutes as f64 / 60.0),
        "minutesBySubject": a.by_subject,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ELI: &str = "01JAAAAAAAAAAAAAAAAAAAAAAA";
    const JUNE: &str = "01JBBBBBBBBBBBBBBBBBBBBBBB";
    const BOOK: &str = "01JCCCCCCCCCCCCCCCCCCCCCCC";

    #[test]
    fn mask_ids_maps_known_ids_and_drops_the_rest() {
        let mut refs = Refs::default();
        let mut v = json!({
            "students": [{ "id": ELI, "name": "Eli", "courses": [{ "id": "course-1", "title": "Math 5" }] }],
            "studentIds": [ELI, JUNE],
            "fooId": "secret-1",
            "other_id": "secret-2",
            "widgets": [{ "id": "secret-3", "title": "A widget" }],
            "textbook": { "id": "secret-4", "courseId": "course-1" },
        });
        mask_ids(&mut v, &mut refs);
        assert_eq!(v["students"][0]["id"], "s1");
        assert_eq!(v["students"][0]["courses"][0]["id"], "c1");
        assert_eq!(v["studentIds"], json!(["s1", "s2"]));
        assert_eq!(v["textbook"], json!({ "courseId": "c1" }), "an id under a plain object is removed");
        assert_eq!(v["widgets"][0], json!({ "title": "A widget" }), "an unmapped list's id is removed");
        let text = v.to_string();
        for never in ["secret", ELI, JUNE, "course-1"] {
            assert!(!text.contains(never), "{never} in {text}");
        }
        assert_eq!(refs.title("s1"), Some("Eli"));
        assert_eq!(refs.title("c1"), Some("Math 5"));
        assert_eq!(refs.get("c1"), Some(("c", "course-1")));
    }

    /// C-17: a flag's `subject` holds a textbook id under a key that isn't an id key; the sweep
    /// still swaps it, for its ref when Hearth gave one, else `[record]`.
    #[test]
    fn mask_ids_sweeps_id_shaped_strings() {
        let mut refs = Refs::default();
        let mut v = json!({
            "summary": {
                "textbooks": [{ "textbookId": BOOK, "title": "Sample Math 5" }],
                "flags": [{ "title": "Slow section", "subject": BOOK, "detail": format!("see {JUNE}") }],
                "minutesBy": { BOOK: 30, JUNE: 20 },
            }
        });
        mask_ids(&mut v, &mut refs);
        let text = v.to_string();
        assert!(!text.contains(BOOK) && !text.contains(JUNE), "{text}");
        assert_eq!(v["summary"]["flags"][0]["subject"], "x1");
        assert_eq!(v["summary"]["flags"][0]["detail"], "see [record]");
        assert_eq!(v["summary"]["minutesBy"], json!({ "x1": 30, "[record]": 20 }), "keys are swept too");
    }

    #[test]
    fn unmask_args_takes_only_refs_hearth_gave() {
        let mut refs = Refs::default();
        let s1 = refs.add("s", ELI);
        let c1 = refs.add("c", "course-1");
        let mut ok = json!({ "studentId": s1, "courseId": c1, "status": "todo" });
        unmask_args(&mut ok, &refs).unwrap();
        assert_eq!(ok, json!({ "studentId": ELI, "courseId": "course-1", "status": "todo" }));
        for bad in [
            json!({ "studentId": ELI }),
            json!({ "studentId": "s9" }),
            json!({ "studentId": "c1" }),
            json!({ "studentId": 7 }),
            json!({ "studentIds": ["s1", ELI] }),
            json!({ "widgetId": "w1" }),
        ] {
            let mut b = bad.clone();
            let e = unmask_args(&mut b, &refs).unwrap_err();
            assert!(e.to_string().contains("isn't one of the records"), "{bad}: {e}");
        }
    }

    #[test]
    fn slim_keeps_what_answering_needs() {
        let mut v = json!({ "summary": {
            "scope": { "studentId": ELI, "range": "term" },
            "flags": { "shown": [{ "id": "f-1", "title": "T", "detail": "D", "metric": "B1", "from": "2026-11-01",
                                    "to": "2026-11-13", "numbers": { "minutes": 42 }, "subject": BOOK }], "waiting": [] },
            "courses": [{ "courseId": "course-1", "title": "Math 5", "c1": { "ewma": [80.0, 85.0], "baseline": null, "items": [] } }],
            "a3": [1, 2, 3],
        }});
        slim("hearth_get_progress", &mut v);
        let s = &v["summary"];
        assert!(s.get("a3").is_none());
        assert_eq!(
            s["flags"][0],
            json!({ "title": "T", "detail": "D", "metric": "B1", "from": "2026-11-01", "to": "2026-11-13" })
        );
        assert_eq!(s["courses"][0]["latestTrend"], json!(85.0));
        let mut long = json!({ "assignments": (0..100).collect::<Vec<_>>() });
        slim("hearth_list_assignments", &mut long);
        assert_eq!(long["assignments"].as_array().unwrap().len(), MAX_LIST);
        assert_eq!(long["truncated"], true);
    }
}
