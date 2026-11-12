//! Projections: before an agency announces a cycle, estimate it from the previous one (same months,
//! one year later), clearly labeled as an estimate with its basis. Replaced when official dates are approved.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Datelike, Months, Utc};
use hearth_core::programs::verify::Feed;
use serde_json::{Value, json};

use crate::diff;
use crate::publish::{next_version, published_path};

fn part_of_month(day: u32) -> &'static str {
    match day {
        1..=10 => "early",
        11..=20 => "mid",
        _ => "late",
    }
}

/// Add a `projected` window for `program`'s `cycle` (e.g. "2027-28") from the latest earlier cycle
/// with official dates. Returns the published file.
pub fn project(feeds: &Path, jurisdiction: &str, program: &str, cycle: &str, now: DateTime<Utc>) -> Result<PathBuf> {
    let mut feed: Feed = diff::read_published(feeds, jurisdiction)?.context("no published feed to project from")?;
    let id = format!("{program}/{cycle}");
    if let Some(w) = feed.windows.iter().find(|w| w["id"] == id.as_str())
        && !w["official"].is_null()
    {
        bail!("{id} already has official dates");
    }
    let opens_of = |w: &Value| w["official"]["opens"].as_str().and_then(|s| DateTime::parse_from_rfc3339(s).ok());
    let prev = feed
        .windows
        .iter()
        .filter(|w| w["id"].as_str().is_some_and(|i| i.starts_with(&format!("{program}/"))) && opens_of(w).is_some())
        .max_by_key(|w| opens_of(w))
        .cloned()
        .context("no earlier cycle with official dates")?;
    let o = opens_of(&prev).expect("filtered");
    let c = prev["official"]["closes"].as_str().and_then(|s| DateTime::parse_from_rfc3339(s).ok());
    let year =
        |d: chrono::DateTime<chrono::FixedOffset>| d.date_naive().checked_add_months(Months::new(12)).expect("date");
    let next_open = year(o);
    let prev_cycle = prev["cycle"].as_str().unwrap_or("").split_whitespace().next().unwrap_or("").to_string();
    let projected = json!({
        "opens": next_open.format("%Y-%m").to_string(),
        "closes": c.map(|c| year(c).format("%Y-%m").to_string()),
        "label": format!("{} {}", part_of_month(o.day()), next_open.format("%B %Y")),
        "basis": format!("{prev_cycle} window opened {}", o.format("%Y-%m-%d")),
        "basis_cycle": o.year().to_string(),
        "agency": prev.get("agency").cloned().unwrap_or(Value::Null),
        "estimate": true
    });
    let window = json!({
        "id": id,
        "program": prev["program"],
        "cycle": format!("{cycle} application"),
        "status": "projected",
        "timezone": prev["timezone"],
        "projected": projected,
        "official": null,
        "sources": prev["sources"],
        "history": prev["history"],
        "watch": prev["watch"],
        "links": prev["links"]
    });
    match feed.windows.iter().position(|w| w["id"] == id.as_str()) {
        Some(i) => feed.windows[i] = window,
        None => feed.windows.push(window),
    }
    feed.version = next_version(Some(&feed.version), now);
    feed.generated_at = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let path = published_path(feeds, jurisdiction);
    std::fs::write(&path, serde_json::to_string_pretty(&feed)? + "\n")?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_february_2027_from_the_2026_cycle() {
        let feeds = std::env::temp_dir().join(format!("hearth-proj-{}", hearth_core::ids::new_id()));
        std::fs::create_dir_all(feeds.join("published")).unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/feeds/us-tx.2026-cycle.json");
        std::fs::copy(fixture, feeds.join("published/us-tx.json")).unwrap();
        let now: DateTime<Utc> = "2026-11-12T15:00:00Z".parse().unwrap();
        let path = project(&feeds, "US-TX", "us-tx/tefa", "2027-28", now).unwrap();
        let feed: Feed = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let w = feed.windows.iter().find(|w| w["id"] == "us-tx/tefa/2027-28").unwrap();
        assert_eq!(w["status"], "projected");
        assert!(w["official"].is_null());
        assert_eq!(w["projected"]["opens"], "2027-02", "projected opens 2027-02");
        assert_eq!(w["projected"]["closes"], "2027-03");
        assert_eq!(w["projected"]["label"], "early February 2027");
        assert_eq!(w["projected"]["basis"], "2026-27 window opened 2026-02-04");
        assert_eq!(w["projected"]["estimate"], true);
        assert_eq!(w["history"].as_array().unwrap().len(), 2, "the previous cycle's history carries over");
        assert_eq!(feed.version, "2026.11.12.1");
        // The window state helpers read it as a projection.
        assert_eq!(w["cycle"], "2027-28 application");
        let _ = std::fs::remove_dir_all(feeds);
    }
}
