//! Program feed polling: once on start, then every `feeds.poll_hours`; `sync_now` forces a poll.
//! Runs in a background task and never blocks a request.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio::sync::Mutex;

use super::client::{self, FeedClient, FeedStatus};
use crate::CoreResult;
use crate::db::Pool;

pub trait Clock: Send + Sync {
    fn now(&self) -> DateTime<Utc>;
}

pub struct SystemClock;
impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

pub struct Poller {
    pool: Pool,
    client: Option<FeedClient>,
    poll_hours: u32,
    last_poll: Mutex<Option<DateTime<Utc>>>,
    /// Number of polls run (for tests and diagnostics).
    pub polls: AtomicU32,
}

impl Poller {
    pub fn new(pool: Pool, client: Option<FeedClient>, poll_hours: u32) -> Self {
        Self { pool, client, poll_hours: poll_hours.max(1), last_poll: Mutex::new(None), polls: AtomicU32::new(0) }
    }

    pub fn from_config(pool: Pool, feeds: &crate::config::Feeds) -> Self {
        let client = if feeds.public_key.trim().is_empty() {
            FeedClient::from_config(&feeds.url)
        } else {
            match super::verify::parse_key(&feeds.public_key) {
                Ok(key) => FeedClient::with_key(&feeds.url, key),
                Err(e) => {
                    tracing::warn!("feeds.public_key is not usable ({e}); feed sync is off");
                    None
                }
            }
        };
        Self::new(pool, client, feeds.poll_hours)
    }

    /// Jurisdictions in use by households on this install.
    async fn jurisdictions(&self) -> CoreResult<Vec<String>> {
        Ok(sqlx::query_scalar("SELECT DISTINCT jurisdiction_id FROM household ORDER BY jurisdiction_id")
            .fetch_all(&self.pool)
            .await?)
    }

    /// Poll every jurisdiction now. Returns the status of each.
    pub async fn sync_now(&self, now: DateTime<Utc>) -> CoreResult<Vec<(String, FeedStatus)>> {
        let mut last = self.last_poll.lock().await;
        let mut out = Vec::new();
        for j in self.jurisdictions().await? {
            let st = client::sync(&self.pool, self.client.as_ref(), &j).await?;
            out.push((j, st));
        }
        *last = Some(now);
        self.polls.fetch_add(1, Ordering::Relaxed);
        Ok(out)
    }

    /// Poll if this is the first tick since start or `poll_hours` have passed.
    pub async fn tick(&self, now: DateTime<Utc>) -> CoreResult<bool> {
        let due = match *self.last_poll.lock().await {
            None => true,
            Some(t) => now - t >= chrono::Duration::hours(self.poll_hours as i64),
        };
        if due {
            self.sync_now(now).await?;
        }
        Ok(due)
    }

    /// Background loop: tick every minute against `clock`.
    pub fn spawn(self: Arc<Self>, clock: Arc<dyn Clock>) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            loop {
                if let Err(e) = self.tick(clock.now()).await {
                    tracing::warn!("program feed poll failed: {e}");
                }
                tokio::time::sleep(Duration::from_secs(60)).await;
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    struct Fake(std::sync::Mutex<DateTime<Utc>>);
    impl Clock for Fake {
        fn now(&self) -> DateTime<Utc> {
            *self.0.lock().unwrap()
        }
    }

    #[tokio::test]
    async fn polls_on_start_then_every_poll_hours() {
        let pool = open_in_memory().await.unwrap();
        week(&pool).await;
        let p = Poller::new(pool.clone(), None, 24);
        let clock = Fake(std::sync::Mutex::new("2026-11-12T08:00:00Z".parse().unwrap()));
        let advance = |h: i64| {
            let mut t = clock.0.lock().unwrap();
            *t += chrono::Duration::hours(h);
        };
        assert!(p.tick(clock.now()).await.unwrap(), "polls on start");
        advance(1);
        assert!(!p.tick(clock.now()).await.unwrap());
        advance(22);
        assert!(!p.tick(clock.now()).await.unwrap());
        advance(1);
        assert!(p.tick(clock.now()).await.unwrap(), "24 hours later");
        assert_eq!(p.polls.load(Ordering::Relaxed), 2);
        // Forcing a poll resets the clock.
        advance(3);
        p.sync_now(clock.now()).await.unwrap();
        advance(23);
        assert!(!p.tick(clock.now()).await.unwrap());
        assert_eq!(p.polls.load(Ordering::Relaxed), 3);
        // With no feed URL the status says why sync is off.
        let jur: String = sqlx::query_scalar("SELECT jurisdiction_id FROM household").fetch_one(&pool).await.unwrap();
        let st = client::status(&pool, &jur).await.unwrap();
        assert!(!st.enabled && st.disabled_reason.is_some());
    }

    #[tokio::test]
    async fn background_loop_does_not_block() {
        let pool = open_in_memory().await.unwrap();
        week(&pool).await;
        let p = Arc::new(Poller::new(pool, None, 24));
        let handle = p.clone().spawn(Arc::new(SystemClock));
        // The first poll happens in the background; the caller continues at once.
        for _ in 0..100 {
            if p.polls.load(Ordering::Relaxed) == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(p.polls.load(Ordering::Relaxed), 1);
        handle.abort();
    }
}
