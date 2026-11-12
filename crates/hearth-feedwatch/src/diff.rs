//! Compare what the pages say with the published record. A difference becomes a pending proposal
//! (`feeds/pending/<program>-<timestamp>.json`) that a maintainer reviews against the official page.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{NaiveTime, TimeZone};
use chrono_tz::Tz;
use hearth_core::programs::verify::Feed;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::extract::Candidate;
use crate::sources::Program;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Dates {
    pub opens: Option<String>,
    pub closes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Pending {
    pub id: String,
    pub program: String,
    pub jurisdiction: String,
    pub window_id: String,
    pub cycle: String,
    pub created_at: String,
    pub before: Dates,
    pub after: Dates,
    pub evidence: Vec<Candidate>,
}

/// `2027-02-03` + `09:00` in `tz` → `2027-02-03T09:00:00-06:00`; without a time, the date alone.
fn stamp_of(c: &Candidate, tz: Tz) -> String {
    match c.time.as_deref().and_then(|t| NaiveTime::parse_from_str(t, "%H:%M").ok()) {
        Some(t) => match tz.from_local_datetime(&c.date.and_time(t)).single() {
            Some(dt) => dt.to_rfc3339(),
            None => c.date.to_string(),
        },
        None => c.date.to_string(),
    }
}

/// The published window this program/cycle refers to, if any.
pub fn published_window<'a>(p: &Program, feed: Option<&'a Feed>) -> Option<&'a Value> {
    let id = format!("{}/{}", p.program, p.cycle_hint);
    feed?.windows.iter().find(|w| w.get("id").and_then(Value::as_str) == Some(id.as_str()))
}

/// Same instant? (Accepts date-only values compared by date.)
fn same(a: &Option<String>, b: &Option<String>) -> bool {
    match (a, b) {
        (Some(x), Some(y)) => {
            let parse = |s: &str| chrono::DateTime::parse_from_rfc3339(s).ok();
            match (parse(x), parse(y)) {
                (Some(dx), Some(dy)) => dx == dy,
                _ => x.get(..10) == y.get(..10),
            }
        }
        (None, None) => true,
        _ => false,
    }
}

/// A proposal when the pages state dates that differ from the published record; none when the
/// pages say nothing (silence is not a change) or agree.
pub fn propose(p: &Program, published: Option<&Feed>, found: &[Candidate], created_at: &str) -> Option<Pending> {
    let tz: Tz = p.timezone.parse().unwrap_or(chrono_tz::America::Chicago);
    let pick = |kind: &str| {
        // Prefer the primary source, then any.
        found
            .iter()
            .filter(|c| c.kind == kind)
            .min_by_key(|c| p.sources.iter().position(|s| s.url == c.source_url).unwrap_or(usize::MAX))
    };
    let after =
        Dates { opens: pick("opens").map(|c| stamp_of(c, tz)), closes: pick("closes").map(|c| stamp_of(c, tz)) };
    if after.opens.is_none() && after.closes.is_none() {
        return None;
    }
    let w = published_window(p, published);
    let official = w.and_then(|w| w.get("official")).filter(|o| !o.is_null());
    let get = |k: &str| official.and_then(|o| o.get(k)).and_then(Value::as_str).map(str::to_string);
    let before = Dates { opens: get("opens"), closes: get("closes") };
    // A side the pages do not mention keeps its published value.
    let after = Dates {
        opens: after.opens.or_else(|| before.opens.clone()),
        closes: after.closes.or_else(|| before.closes.clone()),
    };
    if same(&before.opens, &after.opens) && same(&before.closes, &after.closes) {
        return None;
    }
    let stamp = created_at.replace([':', '-'], "");
    let evidence = found.to_vec();
    Some(Pending {
        id: format!("{}-{stamp}", p.slug()),
        program: p.program.clone(),
        jurisdiction: p.jurisdiction.clone(),
        window_id: format!("{}/{}", p.program, p.cycle_hint),
        cycle: p.cycle_hint.clone(),
        created_at: created_at.to_string(),
        before,
        after,
        evidence,
    })
}

pub fn write_pending(dir: &Path, pending: &Pending) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("{}.json", pending.id));
    std::fs::write(&path, serde_json::to_string_pretty(pending)? + "\n").with_context(|| path.display().to_string())?;
    Ok(path)
}

pub fn read_pending(dir: &Path, id: &str) -> Result<Pending> {
    let path = dir.join(format!("{id}.json"));
    let text = std::fs::read_to_string(&path).with_context(|| format!("no pending change {id}"))?;
    Ok(serde_json::from_str(&text)?)
}

/// Read `published/<jurisdiction>.json` without verifying (the watcher compares, it does not trust).
pub fn read_published(feeds: &Path, jurisdiction: &str) -> Result<Option<Feed>> {
    let path = feeds.join("published").join(format!("{}.json", jurisdiction.to_lowercase()));
    if !path.exists() {
        return Ok(None);
    }
    Ok(Some(serde_json::from_slice(&std::fs::read(&path)?).with_context(|| path.display().to_string())?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract::candidates;
    use crate::sources::load_dir;

    fn repo(p: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(p)
    }

    fn tefa() -> Program {
        load_dir(&repo("feeds/sources")).unwrap().into_iter().find(|p| p.program == "us-tx/tefa").unwrap()
    }

    fn announced() -> Feed {
        serde_json::from_slice(&std::fs::read(repo("fixtures/feeds/us-tx.announced.json")).unwrap()).unwrap()
    }

    fn page(name: &str) -> Vec<Candidate> {
        let html = std::fs::read_to_string(repo("fixtures/html").join(name)).unwrap();
        candidates(&tefa().sources[0], &html)
    }

    #[test]
    fn extension_makes_exactly_one_pending_file() {
        let dir = std::env::temp_dir().join(format!("hearth-pending-{}", hearth_core::ids::new_id()));
        let published = announced();
        let mut written = Vec::new();
        for name in ["tefa-no-dates.html", "tefa-announced.html", "tefa-extended.html"] {
            if let Some(p) = propose(&tefa(), Some(&published), &page(name), "2027-03-20T14:00:00Z") {
                written.push(write_pending(&dir, &p).unwrap());
            }
        }
        assert_eq!(written.len(), 1);
        let files: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
        assert_eq!(files.len(), 1);
        let p = read_pending(&dir, "us-tx-tefa-20270320T140000Z").unwrap();
        assert_eq!(p.window_id, "us-tx/tefa/2027-28");
        assert_eq!(p.before.closes.as_deref(), Some("2027-03-30T23:59:00-05:00"));
        assert_eq!(p.after.closes.as_deref(), Some("2027-04-13T23:59:00-05:00"));
        assert_eq!(p.after.opens, p.before.opens, "the opening did not change");
        assert!(p.evidence.iter().any(|c| c.evidence.contains("extended from March 30, 2027 to April 13, 2027")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn first_announcement_against_a_projection() {
        let projected: Feed =
            serde_json::from_slice(&std::fs::read(repo("fixtures/feeds/us-tx.projected.json")).unwrap()).unwrap();
        let p = propose(&tefa(), Some(&projected), &page("tefa-announced.html"), "2027-01-20T14:00:00Z").unwrap();
        assert_eq!(p.before, Dates::default());
        assert_eq!(p.after.opens.as_deref(), Some("2027-02-03T09:00:00-06:00"));
    }
}
