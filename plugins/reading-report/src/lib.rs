//! org.hearth.example.reading-report (Plugin API v1 §12): weekly reading minutes per student.
//!
//! `run_report` draws the last six weeks (Monday to Sunday, the household's own dates) as a
//! stat, a bar chart and a table; `run_action` `export_csv` hands back the same numbers as a CSV.
//! Every number is added up here from the logged sessions; the plugin reads only names and
//! reading logs and proposes nothing.
use std::collections::BTreeMap;

use chrono::{Datelike, Duration, NaiveDate};
use extism_pdk::*;
use serde_json::{Value, json};

#[host_fn("extism:host/user")]
extern "ExtismHost" {
    fn hearth_query(input: String) -> String;
    fn hearth_now(input: String) -> String;
}

const WEEKS: i64 = 6;

fn host_json(out: String) -> FnResult<Value> {
    Ok(serde_json::from_str(&out)?)
}

fn query(input: Value) -> FnResult<Vec<Value>> {
    let out = host_json(unsafe { hearth_query(input.to_string())? })?;
    Ok(out["rows"].as_array().cloned().unwrap_or_default())
}

/// Today in the household's time zone (`hearth_now`'s `local_date`; the UTC date as a fallback).
fn today() -> FnResult<NaiveDate> {
    let now = host_json(unsafe { hearth_now("{}".to_string())? })?;
    let day = now["local_date"].as_str().or_else(|| now["utc"].as_str().and_then(|u| u.get(..10))).unwrap_or("");
    NaiveDate::parse_from_str(day, "%Y-%m-%d")
        .map_err(|_| Error::msg("hearth_now returned no date").into())
}

fn monday(d: NaiveDate) -> NaiveDate {
    d - Duration::days(d.weekday().num_days_from_monday() as i64)
}

/// Minutes per student per week, oldest week first.
struct Table {
    weeks: Vec<NaiveDate>,
    students: Vec<(String, String)>,
    minutes: BTreeMap<(String, NaiveDate), i64>,
}

impl Table {
    fn get(&self, student: &str, week: NaiveDate) -> i64 {
        self.minutes.get(&(student.to_string(), week)).copied().unwrap_or(0)
    }
}

fn build(params: &Value) -> FnResult<Table> {
    let this_week = monday(today()?);
    let weeks: Vec<NaiveDate> = (0..WEEKS).rev().map(|i| this_week - Duration::weeks(i)).collect();
    let mut student_filter = json!({ "archived": false });
    if let Some(id) = params["student_id"].as_str() {
        student_filter["id"] = json!(id);
    }
    let students: Vec<(String, String)> =
        query(json!({ "entity": "students", "fields": ["id", "displayName"], "filter": student_filter }))?
            .iter()
            .map(|s| (s["id"].as_str().unwrap_or("").to_string(), s["displayName"].as_str().unwrap_or("").to_string()))
            .collect();
    let since = weeks[0].format("%Y-%m-%d").to_string();
    let sessions = query(json!({
        "entity": "reading", "fields": ["studentId", "onDate", "minutes"],
        "filter": { "onDate": { "gte": since } }, "limit": 1000
    }))?;
    let mut minutes = BTreeMap::new();
    for s in sessions {
        let (Some(student), Some(on), Some(m)) = (s["studentId"].as_str(), s["onDate"].as_str(), s["minutes"].as_i64()) else {
            continue;
        };
        let Ok(day) = NaiveDate::parse_from_str(on, "%Y-%m-%d") else { continue };
        let week = monday(day);
        if week <= this_week && students.iter().any(|(id, _)| id == student) {
            *minutes.entry((student.to_string(), week)).or_insert(0) += m;
        }
    }
    Ok(Table { weeks, students, minutes })
}

fn label(week: NaiveDate) -> String {
    week.format("%b %-d").to_string()
}

#[plugin_fn]
pub fn hearth_init(_input: String) -> FnResult<String> {
    Ok(json!({ "ok": true }).to_string())
}

#[plugin_fn]
pub fn run_report(input: String) -> FnResult<String> {
    let i: Value = serde_json::from_str(&input)?;
    let t = build(&i["params"])?;
    let this_week = *t.weeks.last().unwrap();
    let total: i64 = t.students.iter().map(|(id, _)| t.get(id, this_week)).sum();
    let x: Vec<Value> = t.weeks.iter().map(|w| json!(label(*w))).collect();
    let series: Vec<Value> = t
        .students
        .iter()
        .map(|(id, name)| json!({ "name": name, "values": t.weeks.iter().map(|w| t.get(id, *w)).collect::<Vec<_>>() }))
        .collect();
    let mut columns = vec![json!("Week of")];
    columns.extend(t.students.iter().map(|(_, n)| json!(n)));
    let rows: Vec<Value> = t
        .weeks
        .iter()
        .rev()
        .map(|w| {
            let mut r = vec![json!(label(*w))];
            r.extend(t.students.iter().map(|(id, _)| json!(t.get(id, *w))));
            json!(r)
        })
        .collect();
    let mut blocks = vec![json!({ "type": "stat", "label": "This week", "value": format!("{total} min"),
        "note": format!("Week of {}", label(this_week)) })];
    if t.students.is_empty() {
        blocks.push(json!({ "type": "text", "text": "No students yet." }));
    } else {
        blocks.push(json!({ "type": "chart", "kind": "bar", "title": "Minutes per week", "x": x, "series": series }));
        blocks.push(json!({ "type": "table", "caption": "Minutes per week", "columns": columns, "rows": rows }));
    }
    blocks.push(json!({ "type": "text", "text": "Minutes come from logged reading sessions." }));
    blocks.push(json!({ "type": "button", "label": "Export CSV", "action": "export_csv" }));
    Ok(json!({ "ui": "1", "title": "Reading minutes by week", "blocks": blocks }).to_string())
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}

#[plugin_fn]
pub fn run_action(input: String) -> FnResult<String> {
    let i: Value = serde_json::from_str(&input)?;
    if i["action"] != "export_csv" {
        return Ok(json!({ "ok": false, "message": "Unknown action" }).to_string());
    }
    let t = build(&i["params"])?;
    let mut csv = String::from("week_of");
    for (_, name) in &t.students {
        csv.push(',');
        csv.push_str(&csv_field(name));
    }
    csv.push('\n');
    for w in &t.weeks {
        csv.push_str(&w.format("%Y-%m-%d").to_string());
        for (id, _) in &t.students {
            csv.push_str(&format!(",{}", t.get(id, *w)));
        }
        csv.push('\n');
    }
    Ok(json!({
        "ok": true,
        "message": format!("Exported {} weeks of reading minutes.", t.weeks.len()),
        "download": { "filename": "reading-minutes.csv", "content_type": "text/csv", "text": csv }
    })
    .to_string())
}
