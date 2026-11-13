//! Example Hearth code plugin: "Reading minutes by week", one column per student, for the last
//! eight weeks (weeks start on Monday). Needs `report`, `read:students` and `read:reading`.

use extism_pdk::*;
use serde_json::{Value, json};

#[host_fn]
extern "ExtismHost" {
    fn hearth_read(entity: String) -> String;
}

const WEEKS: i64 = 8;

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn parse(date: &str) -> Option<i64> {
    let mut it = date.get(..10)?.split('-').map(|p| p.parse::<i64>().ok());
    Some(days_from_civil(it.next()??, it.next()??, it.next()??))
}

/// The Monday on or before `day` (1970-01-01 was a Thursday).
fn monday(day: i64) -> i64 {
    day - (day + 3).rem_euclid(7)
}

fn label(day: i64) -> String {
    let (y, m, d) = civil_from_days(day);
    format!("{y:04}-{m:02}-{d:02}")
}

#[plugin_fn]
pub fn report(input: String) -> FnResult<String> {
    let input: Value = serde_json::from_str(&input)?;
    let today = input["today"].as_str().and_then(parse).unwrap_or(0);
    let students: Value = serde_json::from_str(&unsafe { hearth_read("students".into())? })?;
    let sessions: Value = serde_json::from_str(&unsafe { hearth_read("reading".into())? })?;
    let students = students.as_array().cloned().unwrap_or_default();
    let first = monday(today) - 7 * (WEEKS - 1);
    let mut totals = vec![vec![0i64; students.len()]; WEEKS as usize];
    for s in sessions.as_array().into_iter().flatten() {
        let (Some(day), Some(min)) = (s["date"].as_str().and_then(parse), s["minutes"].as_i64()) else { continue };
        let week = (monday(day) - first) / 7;
        if !(0..WEEKS).contains(&week) || day > today {
            continue;
        }
        if let Some(i) = students.iter().position(|st| st["id"] == s["studentId"]) {
            totals[week as usize][i] += min;
        }
    }
    let mut columns = vec!["Week of".to_string()];
    columns.extend(students.iter().map(|s| s["displayName"].as_str().unwrap_or("?").to_string()));
    columns.push("Total".into());
    let rows: Vec<Value> = totals
        .iter()
        .enumerate()
        .map(|(w, mins)| {
            let mut row = vec![json!(label(first + 7 * w as i64))];
            row.extend(mins.iter().map(|m| json!(m)));
            row.push(json!(mins.iter().sum::<i64>()));
            Value::Array(row)
        })
        .collect();
    Ok(json!({ "title": "Reading minutes by week", "columns": columns, "rows": rows }).to_string())
}
