//! Following a program window puts it on the household calendar (together lane, Appointment
//! category, `source = 'program'`). A projected window is one tentative block on the estimated
//! opening day; once official dates arrive the block moves to the opening, a closing block appears,
//! and reminder blocks are added (1 day before opening, 7 days before closing). Every sync refreshes them.

use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use chrono_tz::Tz;
use serde::Serialize;

use super::window::{self, WindowView};
use crate::auth::Actor;
use crate::db::Pool;
use crate::scheduler::blocks::{self, NewBlock};
use crate::time::now_iso;
use crate::{CoreError, CoreResult, audit};

#[derive(Debug, Clone, PartialEq)]
struct Want {
    key: &'static str,
    title: String,
    start: DateTime<Utc>,
    minutes: i64,
    notes: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FollowState {
    pub window_id: String,
    pub following: bool,
    /// The blocks on the calendar: (kind, start).
    pub blocks: Vec<(String, String)>,
    pub note: String,
}

fn tag(window_id: &str, key: &str) -> String {
    format!("program:{window_id}:{key}")
}

/// The blocks a household following `w` should have.
fn wanted(w: &WindowView, day_start: NaiveTime) -> Vec<Want> {
    let tz: Tz = w.timezone.parse().unwrap_or(chrono_tz::America::Chicago);
    let parse = |s: &Option<String>| {
        s.as_deref().and_then(|x| DateTime::parse_from_rfc3339(x).ok()).map(|d| d.with_timezone(&Utc))
    };
    match (parse(&w.opens_at), parse(&w.closes_at)) {
        (Some(o), Some(c)) => vec![
            Want {
                key: "window",
                title: format!("{} opens", w.program),
                start: o,
                minutes: 30,
                notes: format!("Official dates from the program feed (v{}).", w.feed_version),
            },
            Want {
                key: "close",
                title: format!("{} closes", w.program),
                start: c - Duration::minutes(30),
                minutes: 30,
                notes: "Last chance to apply.".into(),
            },
            Want {
                key: "remind-open",
                title: format!("Reminder: {} opens tomorrow", w.program),
                start: o - Duration::days(1),
                minutes: 15,
                notes: String::new(),
            },
            Want {
                key: "remind-close",
                title: format!("Reminder: {} closes in 7 days", w.program),
                start: c - Duration::days(7),
                minutes: 15,
                notes: String::new(),
            },
        ],
        _ => {
            // The projected opening day is the first day of the projected band.
            let first = w.timeline.start.parse::<NaiveDate>().ok().and_then(|start| {
                let total = w.timeline.end.parse::<NaiveDate>().ok().map(|e| (e - start).num_days() as f64)?;
                let off = (w.timeline.band.as_ref()?.left / 100.0 * total).round() as i64;
                Some(start + Duration::days(off))
            });
            let Some(day) = first else { return vec![] };
            let local = day.and_time(day_start).and_local_timezone(tz).single();
            let Some(local) = local else { return vec![] };
            vec![Want {
                key: "window",
                title: format!("{} (projected)", w.program),
                start: local.with_timezone(&Utc),
                minutes: 30,
                notes: format!(
                    "Estimate: {} It moves to the official dates automatically when they're published.",
                    w.sub
                ),
            }]
        }
    }
}

async fn appointment_category(pool: &Pool, household_id: &str) -> CoreResult<String> {
    sqlx::query_scalar("SELECT id FROM block_category WHERE household_id=? AND kind='appointment' ORDER BY key LIMIT 1")
        .bind(household_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("Appointment category"))
}

/// Bring one household's program blocks for `window_id` in line with the stored window.
pub async fn refresh(pool: &Pool, household_id: &str, window_id: &str, now: DateTime<Utc>) -> CoreResult<FollowState> {
    let w = window::load(pool, window_id, now).await?;
    let hh = crate::household::get(pool, household_id).await?;
    let day_start =
        NaiveTime::parse_from_str(&hh.day_start, "%H:%M").unwrap_or(NaiveTime::from_hms_opt(8, 0, 0).unwrap());
    let want = wanted(&w, day_start);
    let category = appointment_category(pool, household_id).await?;
    let existing: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, external_event_id FROM schedule_block WHERE household_id=? AND source='program' AND external_event_id LIKE ? AND deleted_at IS NULL",
    )
    .bind(household_id)
    .bind(format!("program:{window_id}:%"))
    .fetch_all(pool)
    .await?;
    for (id, ext) in &existing {
        if !want.iter().any(|x| &tag(window_id, x.key) == ext) {
            sqlx::query("DELETE FROM schedule_block WHERE id=?").bind(id).execute(pool).await?;
        }
    }
    let mut out = Vec::new();
    let mut main_block = None;
    for x in &want {
        let t = tag(window_id, x.key);
        let start = x.start.format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let found = existing.iter().find(|(_, e)| *e == t).map(|(id, _)| id.clone());
        let id = match found {
            Some(id) => {
                sqlx::query(
                    "UPDATE schedule_block SET title=?, start_at=?, duration_min=?, notes=?, updated_at=? WHERE id=?",
                )
                .bind(&x.title)
                .bind(&start)
                .bind(x.minutes)
                .bind(&x.notes)
                .bind(now_iso())
                .bind(&id)
                .execute(pool)
                .await?;
                id
            }
            None => {
                let b = blocks::insert(
                    pool,
                    household_id,
                    &NewBlock {
                        title: x.title.clone(),
                        category_id: category.clone(),
                        start_at: start.clone(),
                        duration_min: x.minutes,
                        together: true,
                        pinned: true,
                        notes: Some(x.notes.clone()),
                        source: Some("program".into()),
                        ..Default::default()
                    },
                )
                .await?;
                sqlx::query("UPDATE schedule_block SET external_event_id=? WHERE id=?")
                    .bind(&t)
                    .bind(&b.row.id)
                    .execute(pool)
                    .await?;
                b.row.id
            }
        };
        if x.key == "window" {
            main_block = Some(id);
        }
        out.push((x.key.to_string(), start));
    }
    sqlx::query("UPDATE program_window_follow SET calendar_block_id=? WHERE window_id=? AND household_id=?")
        .bind(main_block)
        .bind(window_id)
        .bind(household_id)
        .execute(pool)
        .await?;
    let note = if w.official {
        "Opening and closing are on your calendar with reminders.".to_string()
    } else {
        "Added as a tentative “projected window” event. It will move to the official dates automatically when they’re published.".to_string()
    };
    Ok(FollowState { window_id: window_id.to_string(), following: true, blocks: out, note })
}

/// Portable SQL (ADR-178): runs unchanged on SQLite and, with `$n` placeholders, on Postgres.
pub(crate) const FOLLOW_SQL: &str =
    "INSERT INTO program_window_follow (window_id, household_id) VALUES (?, ?) ON CONFLICT DO NOTHING";

pub async fn follow(pool: &Pool, actor: &Actor, window_id: &str, now: DateTime<Utc>) -> CoreResult<FollowState> {
    actor.require_guardian()?;
    sqlx::query(FOLLOW_SQL).bind(window_id).bind(&actor.household_id).execute(pool).await?;
    let st = refresh(pool, &actor.household_id, window_id, now).await?;
    audit::record(pool, Some(actor), "program.follow", window_id, serde_json::json!({})).await?;
    Ok(st)
}

pub async fn unfollow(pool: &Pool, actor: &Actor, window_id: &str) -> CoreResult<FollowState> {
    actor.require_guardian()?;
    sqlx::query("DELETE FROM schedule_block WHERE household_id=? AND source='program' AND external_event_id LIKE ?")
        .bind(&actor.household_id)
        .bind(format!("program:{window_id}:%"))
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM program_window_follow WHERE window_id=? AND household_id=?")
        .bind(window_id)
        .bind(&actor.household_id)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "program.unfollow", window_id, serde_json::json!({})).await?;
    Ok(FollowState { window_id: window_id.into(), following: false, blocks: vec![], note: String::new() })
}

pub async fn is_following(pool: &Pool, household_id: &str, window_id: &str) -> CoreResult<bool> {
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM program_window_follow WHERE window_id=? AND household_id=?")
        .bind(window_id)
        .bind(household_id)
        .fetch_one(pool)
        .await?;
    Ok(n > 0)
}

/// After a feed sync: move every follower's blocks.
pub async fn refresh_all(pool: &Pool, jurisdiction: &str, now: DateTime<Utc>) -> CoreResult<()> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT f.household_id, f.window_id FROM program_window_follow f JOIN program_window w ON w.id=f.window_id
         WHERE w.jurisdiction_id=?",
    )
    .bind(jurisdiction)
    .fetch_all(pool)
    .await?;
    for (hh, w) in rows {
        refresh(pool, &hh, &w, now).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::programs::{client, verify};
    use crate::scheduler::testkit::week;
    use chrono_tz::America::Chicago;

    async fn apply(pool: &Pool, name: &str) {
        let dir = format!("{}/../../fixtures/feeds", env!("CARGO_MANIFEST_DIR"));
        let bytes = std::fs::read(format!("{dir}/{name}")).unwrap();
        let sig = std::fs::read_to_string(format!("{dir}/{name}.sig")).unwrap();
        let feed = verify::verify_with(&verify::testkey::signing().verifying_key(), &bytes, Some(&sig), None).unwrap();
        client::upsert(pool, &feed, "2026-11-12T16:00:00Z").await.unwrap();
    }

    async fn program_blocks(pool: &Pool) -> Vec<(String, String, String)> {
        sqlx::query_as(
            "SELECT external_event_id, title, start_at FROM schedule_block WHERE source='program' ORDER BY start_at",
        )
        .fetch_all(pool)
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn projected_then_announced_moves_the_block() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let now = window::at(Chicago, 2026, 11, 12, 10);
        apply(&pool, "us-tx.projected.json").await;
        let id = "us-tx/tefa/2027-28";

        let st = follow(&pool, &w.actor, id, now).await.unwrap();
        assert!(st.note.contains("tentative"));
        let b = program_blocks(&pool).await;
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].1, "Texas Education Freedom Accounts (projected)");
        // Feb 1, 2027 at the household's day start (08:00 CT) = 14:00 UTC.
        assert_eq!(b[0].2, "2027-02-01T14:00:00Z");
        let main: Option<String> =
            sqlx::query_scalar("SELECT calendar_block_id FROM program_window_follow").fetch_one(&pool).await.unwrap();
        let lane: Option<String> = sqlx::query_scalar("SELECT student_id FROM block_lane WHERE block_id=?")
            .bind(main.clone().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(lane, None, "together lane");

        // Official dates arrive: the same block moves to the opening; closing + reminders appear.
        apply(&pool, "us-tx.announced.json").await;
        refresh_all(&pool, "US-TX", now).await.unwrap();
        let b = program_blocks(&pool).await;
        let get = |k: &str| b.iter().find(|x| x.0.ends_with(k)).unwrap().clone();
        assert_eq!(b.len(), 4);
        assert_eq!(get(":window").2, "2027-02-03T15:00:00Z");
        assert_eq!(get(":window").1, "Texas Education Freedom Accounts opens");
        assert_eq!(get(":remind-open").2, "2027-02-02T15:00:00Z");
        assert_eq!(get(":remind-close").2, "2027-03-24T04:59:00Z");
        assert_eq!(get(":close").2, "2027-03-31T04:29:00Z");
        let main2: Option<String> =
            sqlx::query_scalar("SELECT calendar_block_id FROM program_window_follow").fetch_one(&pool).await.unwrap();
        assert_eq!(main, main2, "the tentative block moved rather than being replaced");

        // ADR-170: the opening, marked done and then deleted, stays as a tombstone, and the next
        // refresh makes the date again as a new live block.
        let opening = main2.clone().unwrap();
        crate::scheduler::ops::set_status(&pool, &w.actor, &opening, "2027-02-03T15:00:00Z", "done").await.unwrap();
        blocks::delete(&pool, &w.actor, &opening).await.unwrap();
        refresh_all(&pool, "US-TX", now).await.unwrap();
        let live: Vec<(String, String)> = sqlx::query_as(
            "SELECT id, start_at FROM schedule_block WHERE external_event_id LIKE '%:window' AND deleted_at IS NULL",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(live.len(), 1);
        assert_ne!(live[0].0, opening);
        assert_eq!(live[0].1, "2027-02-03T15:00:00Z");
        let main3: Option<String> =
            sqlx::query_scalar("SELECT calendar_block_id FROM program_window_follow").fetch_one(&pool).await.unwrap();
        assert_eq!(main3.as_deref(), Some(live[0].0.as_str()));
        assert!(blocks::get(&pool, &w.actor.household_id, &opening).await.is_err(), "the tombstone stays hidden");

        // Students cannot follow; unfollow removes everything.
        let eli = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(follow(&pool, &eli, id, now).await.is_err());
        unfollow(&pool, &w.actor, id).await.unwrap();
        assert!(program_blocks(&pool).await.is_empty());
        assert!(!is_following(&pool, &w.actor.household_id, id).await.unwrap());
    }
}
