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

#[cfg(test)]
mod pipeline {
    //! S169: page change → pending → approve → sign → an install verifies the feed and updates its DB.
    use super::*;
    use crate::fetch::testserver::{Log, serve};
    use crate::{keys, publish};
    use hearth_core::programs::{client, verify};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    fn repo(p: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(p)
    }

    #[tokio::test]
    async fn snapshot_change_to_verified_install() {
        let pages = Arc::new(Mutex::new(HashMap::new()));
        let base = serve(pages.clone(), Arc::new(Mutex::new(Log::default()))).await;
        let feeds = std::env::temp_dir().join(format!("hearth-pipeline-{}", hearth_core::ids::new_id()));
        std::fs::create_dir_all(feeds.join("sources")).unwrap();
        std::fs::create_dir_all(feeds.join("published")).unwrap();
        // The real source file, pointed at the local server.
        let yaml = std::fs::read_to_string(repo("feeds/sources/us-tx-tefa.yaml"))
            .unwrap()
            .replace("https://educationfreedom.texas.gov", &format!("{base}/tefa"))
            .replace("https://comptroller.texas.gov/about/media-center/news/", &format!("{base}/news"));
        std::fs::write(feeds.join("sources/us-tx-tefa.yaml"), yaml).unwrap();
        std::fs::copy(repo("fixtures/feeds/us-tx.announced.json"), feeds.join("published/us-tx.json")).unwrap();
        let secret = keys::keygen(&feeds, false).unwrap();
        publish::sign(&feeds.join("published/us-tx.json"), &secret).unwrap();

        // An install syncs the announced feed.
        let pool = hearth_core::db::open_in_memory().await.unwrap();
        let key = verify::parse_key(&std::fs::read_to_string(feeds.join("public.key")).unwrap()).unwrap();
        let install = client::FeedClient::with_key(&format!("{base}/feeds"), key).unwrap();
        let publish_to_host = |feeds: &Path| {
            let mut p = pages.lock().unwrap();
            p.insert("/feeds/us-tx.json".into(), std::fs::read_to_string(feeds.join("published/us-tx.json")).unwrap());
            p.insert(
                "/feeds/us-tx.json.sig".into(),
                std::fs::read_to_string(feeds.join("published/us-tx.json.sig")).unwrap(),
            );
        };
        publish_to_host(&feeds);
        let st = client::sync(&pool, Some(&install), "US-TX").await.unwrap();
        assert_eq!(st.last_error, None);
        let closes = || async {
            sqlx::query_scalar::<_, Option<String>>(
                "SELECT closes_at FROM program_window WHERE id='us-tx/tefa/2027-28'",
            )
            .fetch_one(&pool)
            .await
            .unwrap()
        };
        assert_eq!(closes().await.as_deref(), Some("2027-03-30T23:59:00-05:00"));

        // The official page changes: the watcher proposes, a maintainer approves and signs.
        pages
            .lock()
            .unwrap()
            .insert("/tefa".into(), std::fs::read_to_string(repo("fixtures/html/tefa-extended.html")).unwrap());
        let http = crate::fetch::client().unwrap();
        let now: chrono::DateTime<chrono::Utc> = "2027-03-20T14:00:00Z".parse().unwrap();
        let report = run_once(&feeds, &http, now).await.unwrap();
        assert_eq!(report.pending.len(), 1);
        assert_eq!(report.errors.len(), 1, "the news page is missing on the test server");
        let id = report.pending[0].file_stem().unwrap().to_string_lossy().to_string();
        let file = publish::approve(&feeds, &id, "Sam", now).unwrap();
        publish::sign(&file, &secret).unwrap();
        publish_to_host(&feeds);

        // The install picks up the signed change.
        let st = client::sync(&pool, Some(&install), "US-TX").await.unwrap();
        assert_eq!((st.last_error, st.version.as_deref()), (None, Some("2027.3.20.1")));
        assert_eq!(closes().await.as_deref(), Some("2027-04-13T23:59:00-05:00"));
        let change: String = sqlx::query_scalar("SELECT change FROM program_window_history ORDER BY rowid LIMIT 1")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(change.contains("approved by Sam"));
        // A second run with the same page proposes nothing.
        let again = run_once(&feeds, &http, now + chrono::Duration::hours(6)).await.unwrap();
        assert!(again.pending.is_empty());
        let _ = std::fs::remove_dir_all(feeds);
    }
}
