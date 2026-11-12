//! One watcher run: for each program, fetch every source once, snapshot, extract, compare with the
//! published record and write a pending proposal when something changed.

use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::{diff, extract, fetch, sources};

#[derive(Debug, Default)]
pub struct Report {
    pub pending: Vec<PathBuf>,
    pub errors: Vec<String>,
}

pub async fn run_once(feeds: &Path, http: &reqwest::Client, now: chrono::DateTime<chrono::Utc>) -> Result<Report> {
    let stamp = now.format("%Y%m%dT%H%M%SZ").to_string();
    let created = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let mut report = Report::default();
    for p in sources::load_dir(&feeds.join("sources"))? {
        let (snaps, failed) = fetch::fetch_program(http, &p, &feeds.join("snapshots"), &stamp).await?;
        report.errors.extend(failed.into_iter().map(|f| format!("{} {}: {}", p.program, f.source.url, f.error)));
        let found: Vec<_> = snaps.iter().flat_map(|s| extract::candidates(&s.source, &s.body)).collect();
        let published = diff::read_published(feeds, &p.jurisdiction)?;
        if let Some(pending) = diff::propose(&p, published.as_ref(), &found, &created) {
            report.pending.push(diff::write_pending(&feeds.join("pending"), &pending)?);
        }
    }
    Ok(report)
}
