//! Fetch each source once per run (20 s timeout, identifying user agent) and keep a snapshot of
//! what the page said under `feeds/snapshots/<program>/<timestamp>-<role>.html`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};

use crate::sources::{Program, Source};

pub const USER_AGENT: &str = concat!(
    "HearthFeedWatch/",
    env!("CARGO_PKG_VERSION"),
    " (Hearth homeschool app; checks public program dates a few times a day)"
);

pub fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder().timeout(Duration::from_secs(20)).user_agent(USER_AGENT).build()?)
}

#[derive(Debug, Clone)]
pub struct Snapshot {
    pub source: Source,
    pub path: PathBuf,
    pub body: String,
}

#[derive(Debug, Clone)]
pub struct Failed {
    pub source: Source,
    pub error: String,
}

/// One request per source. A failure for one source is reported and the others still run.
pub async fn fetch_program(
    http: &reqwest::Client,
    p: &Program,
    snapshots: &Path,
    stamp: &str,
) -> Result<(Vec<Snapshot>, Vec<Failed>)> {
    let dir = snapshots.join(&p.program);
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let (mut ok, mut failed) = (Vec::new(), Vec::new());
    for (i, s) in p.sources.iter().enumerate() {
        let got = async {
            let r = http.get(&s.url).send().await?.error_for_status()?;
            r.text().await
        }
        .await;
        match got {
            Ok(body) => {
                let path = dir.join(format!("{stamp}-{i}-{}.html", s.role));
                std::fs::write(&path, &body).with_context(|| format!("writing {}", path.display()))?;
                ok.push(Snapshot { source: s.clone(), path, body });
            }
            Err(e) => failed.push(Failed { source: s.clone(), error: e.to_string() }),
        }
    }
    Ok((ok, failed))
}

#[cfg(test)]
pub(crate) mod testserver {
    //! A local HTTP server for tests (never the network): serves `pages` by path, counts hits,
    //! and records the user agent.
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[derive(Default)]
    pub struct Log {
        pub hits: HashMap<String, usize>,
        pub agents: Vec<String>,
    }

    pub async fn serve(pages: Arc<Mutex<HashMap<String, String>>>, log: Arc<Mutex<Log>>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { return };
                let (pages, log) = (pages.clone(), log.clone());
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let agent = req
                        .lines()
                        .find(|l| l.to_ascii_lowercase().starts_with("user-agent:"))
                        .map(|l| l[11..].trim().to_string())
                        .unwrap_or_default();
                    {
                        let mut l = log.lock().unwrap();
                        *l.hits.entry(path.clone()).or_default() += 1;
                        l.agents.push(agent);
                    }
                    let body = pages.lock().unwrap().get(&path).cloned();
                    let (status, body) = match body {
                        Some(b) => ("200 OK", b),
                        None => ("404 Not Found", "missing".to_string()),
                    };
                    let head = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(head.as_bytes()).await;
                    let _ = sock.write_all(body.as_bytes()).await;
                });
            }
        });
        format!("http://{addr}")
    }
}

#[cfg(test)]
mod tests {
    use super::testserver::{Log, serve};
    use super::*;
    use crate::sources::parse;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    #[tokio::test]
    async fn one_request_per_source_and_a_snapshot_each() {
        let pages = Arc::new(Mutex::new(HashMap::from([(
            "/tefa".to_string(),
            "<html><body>Applications open February 3, 2027.</body></html>".to_string(),
        )])));
        let log = Arc::new(Mutex::new(Log::default()));
        let base = serve(pages, log.clone()).await;
        let yaml = format!(
            "program: us-tx/tefa\njurisdiction: US-TX\ncycle_hint: '2027-28'\nsources:\n  - url: {base}/tefa\n    role: primary\n    extract: {{ kind: html_text }}\n  - url: {base}/gone\n    role: secondary\n    extract: {{ kind: html_text }}\n"
        );
        let p = parse(&yaml).unwrap();
        let dir = std::env::temp_dir().join(format!("hearth-snap-{}", hearth_core::ids::new_id()));
        let (ok, failed) = fetch_program(&client().unwrap(), &p, &dir, "20261112T140000Z").await.unwrap();
        assert_eq!(ok.len(), 1);
        assert_eq!(failed.len(), 1, "a missing page is reported, not fatal");
        assert!(ok[0].path.ends_with("us-tx/tefa/20261112T140000Z-0-primary.html"));
        assert!(std::fs::read_to_string(&ok[0].path).unwrap().contains("February 3, 2027"));
        let l = log.lock().unwrap();
        assert_eq!(l.hits.get("/tefa"), Some(&1));
        assert_eq!(l.hits.get("/gone"), Some(&1));
        assert!(l.agents.iter().all(|a| a.starts_with("HearthFeedWatch/")));
        let _ = std::fs::remove_dir_all(dir);
    }
}
