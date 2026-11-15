//! Weekly link checker for the library: HEAD first, GET if the server won't answer HEAD, 15 s
//! timeout. Records `ok`, `broken` (the server says it's gone) or `unreachable` (no answer) with
//! the date checked. Links found broken or unreachable are never shown as live; unchecked links can
//! be opened (and, with the check off, every link reads as unchecked). Off unless
//! `[library] link_check` is on (ADR in DECISIONS.md, "Library link check is opt-in"); only links
//! the Library shows are checked (enabled packs, active content plugins). A run where no site on
//! two or more hosts answers is treated as "this computer is offline": the last results stay and
//! the next try waits a day; after [`OFFLINE_SKIPS`] such runs in a row the results are written
//! anyway, so a set of dead hosts is not retried forever or shown as live.

use std::time::Duration;

use chrono::{DateTime, Utc};

use crate::CoreResult;
use crate::db::Pool;
use crate::time::format_iso;

pub const TIMEOUT: Duration = Duration::from_secs(15);
pub const EVERY_DAYS: i64 = 7;
/// After a run skipped as offline, the next try waits this long (not the next hourly pass).
pub const OFFLINE_RETRY_HOURS: i64 = 24;
/// All-failed runs skipped as offline in a row before the next one is written anyway.
pub const OFFLINE_SKIPS: u32 = 3;
/// `setting` key: the last run skipped as offline, and how many in a row.
const SKIPPED_KEY: &str = "library.linkcheck.offline";

#[derive(serde::Serialize, serde::Deserialize)]
struct Skipped {
    at: String,
    runs: u32,
}

async fn skipped(pool: &Pool) -> CoreResult<Option<Skipped>> {
    // An unreadable entry counts as none.
    Ok(crate::settings::get::<Skipped>(pool, SKIPPED_KEY).await.unwrap_or(None))
}

/// The link checker's HTTP client.
pub struct Http {
    client: reqwest::Client,
    /// A hosted Hearth: public internet addresses only (ADR-160).
    public_only: bool,
}

fn builder(timeout: Duration) -> reqwest::ClientBuilder {
    reqwest::Client::builder().timeout(timeout).user_agent(concat!(
        "Hearth/",
        env!("CARGO_PKG_VERSION"),
        " (homeschool app; weekly link check)"
    ))
}

/// The checker's client: it follows up to 10 redirects, so a moved page is judged by where it lands.
pub fn client(timeout: Duration) -> Http {
    Http { client: builder(timeout).build().expect("http client"), public_only: false }
}

/// [`client`] on a hosted Hearth, where a content plugin's links come from a household: it reaches
/// public internet addresses only. Every name is looked up through `resolver` on each connection
/// and only public answers are used, a link or redirect to a literal non-public address is never
/// requested, and a redirect may lead only to http(s) (ADR-160).
pub fn public_client(timeout: Duration, resolver: std::sync::Arc<dyn crate::egress::Resolve>) -> Http {
    let b = crate::egress::public_only(builder(timeout), resolver).redirect(crate::egress::redirects(10));
    Http { client: b.build().expect("http client"), public_only: true }
}

/// `ok`, `broken` or `unreachable`. On a hosted Hearth a link to a non-public address is
/// `unreachable` without a request.
pub async fn check_one(http: &Http, url: &str) -> &'static str {
    if http.public_only && !reqwest::Url::parse(url).is_ok_and(|u| crate::egress::public_url(&u)) {
        return "unreachable";
    }
    let http = &http.client;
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

/// The resources the Library shows (the same filter as `library::resources`): a disabled pack or a
/// disabled or paused content plugin's links are not requested.
macro_rules! shown {
    () => {
        " FROM resource r JOIN pack p ON p.id = r.pack_id WHERE p.enabled = 1
         AND (r.source_pack_id IS NULL OR EXISTS (SELECT 1 FROM active_install i WHERE i.plugin_id = r.source_pack_id
              AND (r.household_id IS NULL OR i.household_id = r.household_id)))"
    };
}

/// Is a check due (a shown link never checked, or the oldest check is a week old), and not within
/// a day of a run skipped as offline?
pub async fn due(pool: &Pool, now: DateTime<Utc>) -> CoreResult<bool> {
    if let Some(s) = skipped(pool).await?
        && crate::time::parse_iso(&s.at).is_ok_and(|t| now - t < chrono::Duration::hours(OFFLINE_RETRY_HOURS))
    {
        return Ok(false);
    }
    let oldest: Option<String> =
        sqlx::query_scalar(concat!("SELECT MIN(COALESCE(r.link_checked_at, ''))", shown!())).fetch_one(pool).await?;
    Ok(match oldest.as_deref() {
        None => false,
        Some("") => true,
        Some(t) => crate::time::parse_iso(t).map(|t| now - t >= chrono::Duration::days(EVERY_DAYS)).unwrap_or(true),
    })
}

/// The host part of a link, for telling "every site is down" from "this one site is down".
fn host(url: &str) -> Option<String> {
    reqwest::Url::parse(url).ok()?.host_str().map(str::to_ascii_lowercase)
}

/// Check every link the Library shows. Returns how many are not ok, or `None` when no site on two
/// or more hosts answered at all: that means this computer is offline, so no result is written
/// (the last results stay, and `due` waits [`OFFLINE_RETRY_HOURS`] before the next try). One host
/// that never answers is just a dead site, and after [`OFFLINE_SKIPS`] skipped runs in a row the
/// next all-failed run is written too, so dead hosts are not retried forever or shown as live.
pub async fn check_all(pool: &Pool, http: &Http, now: DateTime<Utc>) -> CoreResult<Option<usize>> {
    let rows: Vec<(String, String)> =
        sqlx::query_as(concat!("SELECT r.id, r.url", shown!(), " ORDER BY r.id")).fetch_all(pool).await?;
    let hosts: std::collections::HashSet<Option<String>> = rows.iter().map(|(_, url)| host(url)).collect();
    let mut results = Vec::with_capacity(rows.len());
    for (id, url) in rows {
        results.push((id, check_one(http, &url).await));
    }
    if hosts.len() >= 2 && results.iter().all(|(_, s)| *s == "unreachable") {
        let runs = skipped(pool).await?.map_or(0, |s| s.runs);
        if runs < OFFLINE_SKIPS {
            crate::settings::set(pool, SKIPPED_KEY, &Skipped { at: format_iso(now), runs: runs + 1 }).await?;
            return Ok(None);
        }
    }
    sqlx::query("DELETE FROM setting WHERE key=?").bind(SKIPPED_KEY).execute(pool).await?;
    let mut bad = 0;
    for (id, status) in results {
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
    Ok(Some(bad))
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
        assert_eq!(check_all(&pool, &http, now).await.unwrap(), Some(7));
        let khan: (String, String) =
            sqlx::query_as("SELECT link_status, link_checked_at FROM resource WHERE id='core-resources:khan-academy'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(khan, ("ok".into(), "2026-11-12T15:00:00Z".into()));
        assert!(!due(&pool, now + chrono::Duration::days(3)).await.unwrap());
        assert!(due(&pool, now + chrono::Duration::days(7)).await.unwrap());
    }

    fn refused_url() -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        drop(l);
        format!("http://127.0.0.1:{port}/x")
    }

    /// Show only Khan Academy and Easy Peasy (every other row comes from a paused plugin), at `a`
    /// and `b`.
    async fn show_two(pool: &Pool, a: &str, b: &str) {
        sqlx::query("UPDATE resource SET source_pack_id='paused-plugin' WHERE id NOT IN ('core-resources:khan-academy', 'core-resources:easy-peasy')")
            .execute(pool)
            .await
            .unwrap();
        for (id, url) in [("core-resources:khan-academy", a), ("core-resources:easy-peasy", b)] {
            let n = sqlx::query("UPDATE resource SET url=? WHERE id=?").bind(url).bind(id).execute(pool).await.unwrap();
            assert_eq!(n.rows_affected(), 1, "{id}");
        }
    }

    async fn statuses(pool: &Pool) -> Vec<(String, Option<String>)> {
        sqlx::query_as(concat!("SELECT r.link_status, r.link_checked_at", shown!(), " ORDER BY r.id"))
            .fetch_all(pool)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn offline_run_writes_nothing_and_backs_off() {
        // No site on two hosts answers (both point at a port that refuses connections): the
        // computer is treated as offline, nothing is stamped, and the next try waits a day.
        let pool = open_in_memory().await.unwrap();
        let mut now: DateTime<Utc> = "2026-11-12T15:00:00Z".parse().unwrap();
        let refused = refused_url();
        show_two(&pool, &refused, &refused.replace("127.0.0.1", "localhost")).await;
        // A short timeout: on some systems a refused connection is only reported after retries.
        let http = client(Duration::from_millis(300));
        for _ in 0..OFFLINE_SKIPS {
            assert!(due(&pool, now).await.unwrap());
            assert_eq!(check_all(&pool, &http, now).await.unwrap(), None);
            assert!(statuses(&pool).await.iter().all(|r| *r == ("unchecked".to_string(), None)));
            assert!(!due(&pool, now + chrono::Duration::hours(1)).await.unwrap(), "not retried hourly");
            now += chrono::Duration::hours(OFFLINE_RETRY_HOURS);
        }
        // Still no answer after that many days: the dead hosts are stamped, not retried forever.
        assert!(due(&pool, now).await.unwrap());
        assert_eq!(check_all(&pool, &http, now).await.unwrap(), Some(2));
        let stamp = Some(format_iso(now));
        assert_eq!(statuses(&pool).await, [("unreachable".into(), stamp.clone()), ("unreachable".into(), stamp)]);
        assert!(!due(&pool, now + chrono::Duration::days(1)).await.unwrap());
        assert!(due(&pool, now + chrono::Duration::days(EVERY_DAYS)).await.unwrap());
    }

    #[tokio::test]
    async fn one_dead_host_is_not_offline() {
        // The only link the Library shows is on a host that refuses connections: that is a dead
        // site, not an offline computer. It is stamped at once and not re-checked within the hour.
        let pool = open_in_memory().await.unwrap();
        let now: DateTime<Utc> = "2026-11-12T15:00:00Z".parse().unwrap();
        sqlx::query("UPDATE resource SET source_pack_id='paused-plugin' WHERE id != 'core-resources:khan-academy'")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("UPDATE resource SET url=? WHERE id='core-resources:khan-academy'")
            .bind(refused_url())
            .execute(&pool)
            .await
            .unwrap();
        let http = client(Duration::from_millis(300));
        assert_eq!(check_all(&pool, &http, now).await.unwrap(), Some(1));
        assert_eq!(statuses(&pool).await, [("unreachable".into(), Some(format_iso(now)))]);
        assert!(!due(&pool, now + chrono::Duration::hours(1)).await.unwrap());
    }

    #[tokio::test]
    async fn one_answer_ends_an_offline_streak() {
        let seen = mock::Seen::default();
        let base = mock::serve(Arc::new(|_, _, _| (200, "fine".into())), seen).await;
        let pool = open_in_memory().await.unwrap();
        let now: DateTime<Utc> = "2026-11-12T15:00:00Z".parse().unwrap();
        let refused = refused_url();
        show_two(&pool, &refused, &refused.replace("127.0.0.1", "localhost")).await;
        let http = client(Duration::from_millis(300));
        assert_eq!(check_all(&pool, &http, now).await.unwrap(), None);
        // Back online the next day: one site answers, so both results are written and the streak
        // is over.
        let later = now + chrono::Duration::hours(OFFLINE_RETRY_HOURS);
        sqlx::query("UPDATE resource SET url=? WHERE id='core-resources:easy-peasy'")
            .bind(format!("{base}/ok"))
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(check_all(&pool, &http, later).await.unwrap(), Some(1));
        assert!(skipped(&pool).await.unwrap().is_none());
        let stamp = Some(format_iso(later));
        assert_eq!(statuses(&pool).await, [("ok".into(), stamp.clone()), ("unreachable".into(), stamp)]);
    }

    #[tokio::test]
    async fn links_the_library_does_not_show_are_not_requested() {
        let seen = mock::Seen::default();
        let handler: mock::Handler = Arc::new(|_, _, _| (200, "fine".into()));
        let base = mock::serve(handler, seen.clone()).await;
        let pool = open_in_memory().await.unwrap();
        let now: DateTime<Utc> = "2026-11-12T15:00:00Z".parse().unwrap();
        sqlx::query("UPDATE resource SET url=? || '/' || replace(id, ':', '-')")
            .bind(&base)
            .execute(&pool)
            .await
            .unwrap();
        // Every row but Khan Academy's comes from a content plugin that is disabled or paused (not in
        // active_plugin), so the Library hides it.
        sqlx::query("UPDATE resource SET source_pack_id='paused-plugin' WHERE id != 'core-resources:khan-academy'")
            .execute(&pool)
            .await
            .unwrap();
        let http = client(Duration::from_secs(2));
        assert_eq!(check_all(&pool, &http, now).await.unwrap(), Some(0));
        let paths: Vec<String> = seen.0.lock().unwrap().iter().map(|r| r.1.clone()).collect();
        assert!(paths.iter().all(|p| p == "/core-resources-khan-academy"), "{paths:?}");
        assert!(!paths.is_empty());
        let hidden: Option<String> = sqlx::query_scalar(
            "SELECT link_checked_at FROM resource WHERE id != 'core-resources:khan-academy' LIMIT 1",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(hidden, None);
        assert!(!due(&pool, now).await.unwrap(), "hidden rows never make the check due");
    }

    /// ADR-160: on a hosted Hearth a link (a household's content plugin may supply one) never
    /// reaches this server's own network: not by a name that resolves inward, not by a literal
    /// address. A redirect to one is refused too (`egress::redirects`, tested there).
    #[tokio::test]
    async fn hosted_checks_reach_public_addresses_only() {
        use crate::egress::tests::{Listener, Rebinding};
        let l = Listener::start("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").await;
        let literal = format!("http://127.0.0.1:{}/ok", l.port);
        assert_eq!(check_one(&client(Duration::from_secs(2)), &literal).await, "ok", "a desktop Hearth checks it");
        assert_eq!(l.connections(), 1);
        let dns = Rebinding::new(&[&["127.0.0.1"], &["10.0.0.5", "::1"]]);
        let hosted = public_client(Duration::from_secs(2), dns.clone());
        assert_eq!(check_one(&hosted, &literal).await, "unreachable");
        assert_eq!(check_one(&hosted, &format!("http://inside.example:{}/ok", l.port)).await, "unreachable");
        assert_eq!(l.connections(), 1, "the hosted check never connected");
        assert!(!dns.asked().is_empty() && dns.asked().iter().all(|h| h == "inside.example"));
    }
}
