//! Weekly link checker for the library: HEAD first, GET if the server won't answer HEAD, 15 s
//! timeout. Records `ok`, `broken` (the server says it's gone) or `unreachable` (no answer) with
//! the date checked. Only `ok` links are shown as live.

use std::time::Duration;

use chrono::{DateTime, Utc};

use crate::CoreResult;
use crate::db::Pool;
use crate::time::format_iso;

pub const TIMEOUT: Duration = Duration::from_secs(15);
pub const EVERY_DAYS: i64 = 7;

pub fn client(timeout: Duration) -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(timeout)
        .user_agent(concat!("Hearth/", env!("CARGO_PKG_VERSION"), " (homeschool app; weekly link check)"))
        .build()
        .expect("http client")
}

/// `ok`, `broken` or `unreachable`.
pub async fn check_one(http: &reqwest::Client, url: &str) -> &'static str {
    match http.head(url).send().await {
        Ok(r) if r.status().is_success() || r.status().is_redirection() => return "ok",
        Ok(r) if matches!(r.status().as_u16(), 404 | 410) => return "broken",
        Ok(_) => {}
        Err(e) if e.is_timeout() || e.is_connect() => return "unreachable",
        Err(_) => {}
    }
    // Some servers refuse HEAD (405, 403…): ask with GET before calling it broken.
    match http.get(url).send().await {
        Ok(r) if r.status().is_success() => "ok",
        Ok(_) => "broken",
        Err(_) => "unreachable",
    }
}

/// Is a check due (anything never checked, or the oldest check is a week old)?
pub async fn due(pool: &Pool, now: DateTime<Utc>) -> CoreResult<bool> {
    let oldest: Option<String> =
        sqlx::query_scalar("SELECT MIN(COALESCE(link_checked_at, '')) FROM resource").fetch_one(pool).await?;
    Ok(match oldest.as_deref() {
        None => false,
        Some("") => true,
        Some(t) => crate::time::parse_iso(t).map(|t| now - t >= chrono::Duration::days(EVERY_DAYS)).unwrap_or(true),
    })
}

/// Check every resource link. Returns how many are not ok.
pub async fn check_all(pool: &Pool, http: &reqwest::Client, now: DateTime<Utc>) -> CoreResult<usize> {
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT id, url FROM resource ORDER BY id").fetch_all(pool).await?;
    let mut bad = 0;
    for (id, url) in rows {
        let status = check_one(http, &url).await;
        if status != "ok" {
            bad += 1;
        }
        sqlx::query("UPDATE resource SET link_status=?, link_checked_at=? WHERE id=?")
            .bind(status)
            .bind(format_iso(now))
            .bind(&id)
            .execute(pool)
            .await?;
    }
    Ok(bad)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::oauth::mock;
    use crate::db::open_in_memory;
    use std::sync::Arc;

    #[tokio::test]
    async fn ok_broken_and_unreachable() {
        let handler: mock::Handler = Arc::new(|m, p, _| match (m, p) {
            (_, "/ok") => (200, "fine".into()),
            (_, "/gone") => (404, "".into()),
            ("HEAD", "/nohead") => (405, "".into()),
            ("GET", "/nohead") => (200, "fine".into()),
            _ => (500, "".into()),
        });
        let base = mock::serve(handler, mock::Seen::default()).await;
        // A port that refuses connections stands in for a dead host / timeout.
        let dead = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = l.local_addr().unwrap().port();
            drop(l);
            format!("http://127.0.0.1:{port}/x")
        };
        let http = client(Duration::from_secs(2));
        assert_eq!(check_one(&http, &format!("{base}/ok")).await, "ok");
        assert_eq!(check_one(&http, &format!("{base}/gone")).await, "broken");
        assert_eq!(check_one(&http, &format!("{base}/nohead")).await, "ok");
        assert_eq!(check_one(&http, &dead).await, "unreachable");

        // Against the database: point two resources at the local server.
        let pool = open_in_memory().await.unwrap();
        let now: DateTime<Utc> = "2026-11-12T15:00:00Z".parse().unwrap();
        assert!(due(&pool, now).await.unwrap(), "never checked");
        sqlx::query("UPDATE resource SET url=? WHERE id='core-resources:khan-academy'")
            .bind(format!("{base}/ok"))
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("UPDATE resource SET url=? WHERE id != 'core-resources:khan-academy'")
            .bind(format!("{base}/gone"))
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(check_all(&pool, &http, now).await.unwrap(), 7);
        let khan: (String, String) =
            sqlx::query_as("SELECT link_status, link_checked_at FROM resource WHERE id='core-resources:khan-academy'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(khan, ("ok".into(), "2026-11-12T15:00:00Z".into()));
        assert!(!due(&pool, now + chrono::Duration::days(3)).await.unwrap());
        assert!(due(&pool, now + chrono::Duration::days(7)).await.unwrap());
    }
}
