//! Program feed client: fetch `<feeds.url>/<jurisdiction>.json` and `.sig`, verify, and upsert the
//! windows with their sources and history. Any failure keeps the last good state and records why.

use std::time::Duration;

use ed25519_dalek::VerifyingKey;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::verify::{self, Feed, FeedError};
use crate::db::Pool;
use crate::time::now_iso;
use crate::{CoreError, CoreResult, settings};

/// Sync state per jurisdiction, kept in settings so the UI can say when it last checked and why it failed.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FeedStatus {
    pub enabled: bool,
    pub disabled_reason: Option<String>,
    pub version: Option<String>,
    pub last_checked_at: Option<String>,
    pub last_success_at: Option<String>,
    pub last_error: Option<String>,
    /// The windows on hand came from a feed whose signature verified.
    pub signature_verified: bool,
}

pub struct FeedClient {
    http: reqwest::Client,
    base: String,
    key: VerifyingKey,
}

impl FeedClient {
    /// `None` when `feeds.url` is empty (sync disabled).
    pub fn from_config(url: &str) -> Option<Self> {
        Self::with_key(url, verify::bundled_key())
    }

    pub fn with_key(url: &str, key: VerifyingKey) -> Option<Self> {
        let base = url.trim().trim_end_matches('/').to_string();
        if base.is_empty() {
            return None;
        }
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent(concat!("Hearth/", env!("CARGO_PKG_VERSION"), " (homeschool app; program feed)"))
            .build()
            .ok()?;
        Some(Self { http, base, key })
    }

    async fn get(&self, url: &str) -> Result<Option<Vec<u8>>, String> {
        let r = self.http.get(url).send().await.map_err(|e| format!("Could not reach the feed: {e}"))?;
        if r.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !r.status().is_success() {
            return Err(format!("The feed answered {}", r.status()));
        }
        Ok(Some(r.bytes().await.map_err(|e| e.to_string())?.to_vec()))
    }
}

fn status_key(jurisdiction: &str) -> String {
    format!("program_feed:{jurisdiction}")
}

pub async fn status(pool: &Pool, jurisdiction: &str) -> CoreResult<FeedStatus> {
    Ok(settings::get(pool, &status_key(jurisdiction)).await?.unwrap_or_default())
}

const STATUSES: [&str; 4] = ["projected", "announced", "open", "closed"];

fn s<'a>(w: &'a Value, k: &str) -> Option<&'a str> {
    w.get(k).and_then(Value::as_str)
}

/// Replace this jurisdiction's windows with the feed's, in one transaction.
pub(crate) async fn upsert(pool: &Pool, feed: &Feed, now: &str) -> Result<(), String> {
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    for w in &feed.windows {
        let id = s(w, "id").ok_or("window without id")?;
        let status = s(w, "status").filter(|x| STATUSES.contains(x)).ok_or(format!("{id}: unknown status"))?;
        let official = w.get("official").filter(|o| !o.is_null());
        let json =
            |k: &str, default: &str| w.get(k).filter(|v| !v.is_null()).map_or(default.to_string(), Value::to_string);
        sqlx::query(
            "INSERT INTO program_window (id, jurisdiction_id, program, cycle, status, opens_at, closes_at, timezone,
               projected_json, watch_json, links_json, feed_version, last_checked_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
             ON CONFLICT(id) DO UPDATE SET program=?3, cycle=?4, status=?5, opens_at=?6, closes_at=?7, timezone=?8,
               projected_json=?9, watch_json=?10, links_json=?11, feed_version=?12, last_checked_at=?13",
        )
        .bind(id)
        .bind(&feed.jurisdiction)
        .bind(s(w, "program").unwrap_or(id))
        .bind(s(w, "cycle").unwrap_or(""))
        .bind(status)
        .bind(official.and_then(|o| s(o, "opens")))
        .bind(official.and_then(|o| s(o, "closes")))
        .bind(s(w, "timezone").unwrap_or("America/Chicago"))
        .bind(w.get("projected").filter(|v| !v.is_null()).map(Value::to_string))
        .bind(json("watch", "[]"))
        .bind(json("links", "{}"))
        .bind(&feed.version)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
        for table in ["program_window_source", "program_window_history"] {
            sqlx::query(sqlx::AssertSqlSafe(format!("DELETE FROM {table} WHERE window_id=?")))
                .bind(id)
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
        }
        for src in w.get("sources").and_then(Value::as_array).into_iter().flatten() {
            let role = match (s(src, "role"), s(src, "name")) {
                (Some(r), Some(n)) => format!("{r}|{n}"),
                (Some(r), None) => r.to_string(),
                _ => "primary".into(),
            };
            sqlx::query(
                "INSERT INTO program_window_source (window_id, url, role, checked_at, result) VALUES (?,?,?,?,?)",
            )
            .bind(id)
            .bind(s(src, "url").unwrap_or_default())
            .bind(role)
            .bind(s(src, "checked").unwrap_or(now))
            .bind(s(src, "result").unwrap_or_default())
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
        }
        for h in w.get("history").and_then(Value::as_array).into_iter().flatten() {
            sqlx::query("INSERT INTO program_window_history (window_id, on_date, change) VALUES (?,?,?)")
                .bind(id)
                .bind(s(h, "date").unwrap_or_default())
                .bind(s(h, "change").unwrap_or_default())
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
        }
    }
    tx.commit().await.map_err(|e| e.to_string())
}

/// Poll the feed for `jurisdiction`. Never fails on network or feed problems: those are recorded
/// in the returned status and the windows already stored stay as they were.
pub async fn sync(pool: &Pool, client: Option<&FeedClient>, jurisdiction: &str) -> CoreResult<FeedStatus> {
    let mut st = status(pool, jurisdiction).await?;
    let now = now_iso();
    let Some(client) = client else {
        st.enabled = false;
        st.disabled_reason = Some("Program feed sync is off: no feed URL is configured.".into());
        settings::set(pool, &status_key(jurisdiction), &st).await?;
        return Ok(st);
    };
    st.enabled = true;
    st.disabled_reason = None;
    st.last_checked_at = Some(now.clone());
    let url = format!("{}/{}.json", client.base, jurisdiction.to_lowercase());
    let result: Result<Feed, String> = async {
        let bytes = client.get(&url).await?.ok_or("The feed file was not found")?;
        let sig = client.get(&format!("{url}.sig")).await?;
        let sig = sig.map(|b| String::from_utf8_lossy(&b).to_string());
        let feed = verify::verify_with(&client.key, &bytes, sig.as_deref(), st.version.as_deref())
            .map_err(|e: FeedError| e.to_string())?;
        if !feed.jurisdiction.eq_ignore_ascii_case(jurisdiction) {
            return Err(format!("The feed is for {}, not {jurisdiction}", feed.jurisdiction));
        }
        upsert(pool, &feed, &now).await?;
        Ok(feed)
    }
    .await;
    match result {
        Ok(feed) => {
            st.version = Some(feed.version);
            st.last_success_at = Some(now.clone());
            st.last_error = None;
            st.signature_verified = true;
            sqlx::query("UPDATE program_window SET last_checked_at=? WHERE jurisdiction_id=?")
                .bind(&now)
                .bind(jurisdiction)
                .execute(pool)
                .await?;
            // Followed windows move on the calendar when their dates change.
            super::follow::refresh_all(pool, jurisdiction, chrono::Utc::now()).await?;
        }
        Err(e) => {
            tracing::warn!("program feed {jurisdiction}: {e}");
            st.last_error = Some(e);
        }
    }
    settings::set(pool, &status_key(jurisdiction), &st).await?;
    Ok(st)
}

/// Used by tests and the CLI: is there any window stored for this jurisdiction?
pub async fn window_count(pool: &Pool, jurisdiction: &str) -> CoreResult<i64> {
    sqlx::query_scalar("SELECT COUNT(*) FROM program_window WHERE jurisdiction_id=?")
        .bind(jurisdiction)
        .fetch_one(pool)
        .await
        .map_err(CoreError::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::programs::verify::testkey;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    type Files = Arc<Mutex<HashMap<String, Vec<u8>>>>;

    /// A tiny local HTTP server serving `files` by path (never the network).
    async fn serve(files: Files) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { return };
                let files = files.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let body = files.lock().unwrap().get(&path).cloned();
                    let (status, body) = match body {
                        Some(b) => ("200 OK", b),
                        None => ("404 Not Found", b"missing".to_vec()),
                    };
                    let head =
                        format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                    let _ = sock.write_all(head.as_bytes()).await;
                    let _ = sock.write_all(&body).await;
                });
            }
        });
        format!("http://{addr}")
    }

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/../../fixtures/feeds/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    #[tokio::test]
    async fn sync_verifies_upserts_and_keeps_last_good_state() {
        let pool = open_in_memory().await.unwrap();
        // Disabled without a URL, with a reason.
        assert!(FeedClient::from_config("  ").is_none());
        let st = sync(&pool, None, "US-TX").await.unwrap();
        assert!(!st.enabled);
        assert!(st.disabled_reason.unwrap().contains("no feed URL"));

        let files: Files = Arc::new(Mutex::new(HashMap::new()));
        let put = |path: &str, bytes: Vec<u8>| files.lock().unwrap().insert(path.to_string(), bytes);
        put("/feeds/us-tx.json", fixture("us-tx.valid.json"));
        put("/feeds/us-tx.json.sig", fixture("us-tx.valid.json.sig"));
        let base = serve(files.clone()).await;
        let client = FeedClient::with_key(&format!("{base}/feeds/"), testkey::signing().verifying_key()).unwrap();

        let st = sync(&pool, Some(&client), "US-TX").await.unwrap();
        assert_eq!(st.last_error, None);
        assert_eq!(st.version.as_deref(), Some("2026.11.12.1"));
        assert!(st.signature_verified && st.enabled);
        let (status, opens, last): (String, Option<String>, String) = sqlx::query_as(
            "SELECT status, opens_at, last_checked_at FROM program_window WHERE id='us-tx/tefa/2027-28'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!((status.as_str(), opens), ("projected", None));
        assert_eq!(Some(last), st.last_checked_at);
        let sources: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM program_window_source").fetch_one(&pool).await.unwrap();
        let history: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM program_window_history").fetch_one(&pool).await.unwrap();
        assert_eq!((sources, history), (2, 2));

        // Tampered bytes: rejected, last good state kept, error recorded.
        put("/feeds/us-tx.json", fixture("us-tx.tampered.json"));
        let st = sync(&pool, Some(&client), "US-TX").await.unwrap();
        assert!(st.last_error.as_deref().unwrap().contains("signature"));
        assert_eq!(st.version.as_deref(), Some("2026.11.12.1"));
        let status: String = sqlx::query_scalar("SELECT status FROM program_window").fetch_one(&pool).await.unwrap();
        assert_eq!(status, "projected");

        // Older version: rejected.
        put("/feeds/us-tx.json", fixture("us-tx.older.json"));
        put("/feeds/us-tx.json.sig", fixture("us-tx.older.json.sig"));
        let st = sync(&pool, Some(&client), "US-TX").await.unwrap();
        assert!(st.last_error.as_deref().unwrap().contains("older"));

        // Unsigned: rejected.
        put("/feeds/us-tx.json", fixture("us-tx.newer.json"));
        files.lock().unwrap().remove("/feeds/us-tx.json.sig");
        let st = sync(&pool, Some(&client), "US-TX").await.unwrap();
        assert!(st.last_error.as_deref().unwrap().contains("no signature"));

        // Newer, signed: official dates replace the projection.
        put("/feeds/us-tx.json.sig", fixture("us-tx.newer.json.sig"));
        let st = sync(&pool, Some(&client), "US-TX").await.unwrap();
        assert_eq!((st.last_error, st.version.as_deref()), (None, Some("2026.11.13.1")));
        let (status, opens): (String, Option<String>) =
            sqlx::query_as("SELECT status, opens_at FROM program_window").fetch_one(&pool).await.unwrap();
        assert_eq!((status.as_str(), opens.as_deref()), ("announced", Some("2027-02-03T09:00:00-06:00")));

        // Server gone: error recorded, data kept.
        let dead = FeedClient::with_key("http://127.0.0.1:9", testkey::signing().verifying_key()).unwrap();
        let st = sync(&pool, Some(&dead), "US-TX").await.unwrap();
        assert!(st.last_error.is_some());
        assert_eq!(window_count(&pool, "US-TX").await.unwrap(), 1);
        assert_eq!(status_of(&pool).await, "announced");
    }

    async fn status_of(pool: &Pool) -> String {
        sqlx::query_scalar("SELECT status FROM program_window").fetch_one(pool).await.unwrap()
    }
}
