//! The events bus (Plugin API v1 §7). Core services call [`emit`]. An event is stored only when a
//! code plugin of the household subscribes to it (and the guardian granted `events:<event>`), with
//! one delivery per subscriber. [`deliver`] runs in the background: deliveries go to `on_event` in
//! order per plugin, at least once, with the event id as the idempotency key. A failed delivery is
//! retried on the next run and blocks the ones behind it. Five failures in a row pause the plugin
//! and tell the guardian (Today and the Plugins screen).

use std::sync::LazyLock;

use chrono::{DateTime, Datelike, Duration, Utc};
use serde_json::{Value, json};
use tokio::sync::Notify;

use crate::auth::{Actor, Role};
use crate::blobs::BlobStore;
use crate::db::Pool;
use crate::{CoreResult, audit, ids, time};

/// The §7 events.
pub const EVENTS: [&str; 12] = [
    "assignment.created",
    "assignment.submitted",
    "assignment.graded",
    "block.status_changed",
    "reading.session_logged",
    "reading.finished",
    "textbook.section_done",
    "progress.flag_raised",
    "week.started",
    "term.started",
    "term.ended",
    "compliance.task_due",
];

/// Failed deliveries in a row before a plugin is paused.
pub const PAUSE_AFTER: i64 = 5;

/// Wakes the delivery worker when something was emitted.
pub static WAKE: LazyLock<Notify> = LazyLock::new(Notify::new);

/// Subscribers of `event` in a household: enabled, unpaused v1 code plugins granted `events:<event>`.
async fn subscribers(pool: &Pool, household_id: &str, event: &str) -> CoreResult<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT plugin_id FROM plugin_install WHERE household_id=? AND kind='code' AND api='1' AND enabled=1
         AND EXISTS (SELECT 1 FROM json_each(granted_json) WHERE value = 'events:' || ?) ORDER BY plugin_id",
    )
    .bind(household_id)
    .bind(event)
    .fetch_all(pool)
    .await?)
}

/// Store `event` for every subscriber. Returns the event id, or `None` when nobody listens.
pub async fn publish(pool: &Pool, household_id: &str, event: &str, payload: Value) -> CoreResult<Option<String>> {
    debug_assert!(EVENTS.contains(&event), "unknown event {event}");
    let subs = subscribers(pool, household_id, event).await?;
    if subs.is_empty() {
        return Ok(None);
    }
    let id = ids::new_id();
    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT INTO plugin_event (id, household_id, seq, event, payload_json, at)
         VALUES (?, ?, (SELECT COALESCE(MAX(seq), 0) + 1 FROM plugin_event WHERE household_id=?), ?, ?, ?)",
    )
    .bind(&id)
    .bind(household_id)
    .bind(household_id)
    .bind(event)
    .bind(payload.to_string())
    .bind(time::now_iso())
    .execute(&mut *tx)
    .await?;
    for p in &subs {
        sqlx::query("INSERT INTO plugin_delivery (household_id, plugin_id, event_id) VALUES (?, ?, ?)")
            .bind(household_id)
            .bind(p)
            .bind(&id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    WAKE.notify_one();
    Ok(Some(id))
}

/// Emit from a core service. Never fails the service: a problem is logged and the work goes on.
pub async fn emit(pool: &Pool, household_id: &str, event: &str, payload: Value) {
    if let Err(e) = publish(pool, household_id, event, payload).await {
        tracing::warn!("plugin event {event} not stored: {e}");
    }
}

/// The actor a background delivery runs as.
fn system_actor(household_id: &str, plugin_id: &str) -> Actor {
    Actor {
        user_id: format!("plugin:{plugin_id}"),
        role: Role::Guardian,
        household_id: household_id.into(),
        student_id: None,
    }
}

#[derive(sqlx::FromRow)]
struct Pending {
    event_id: String,
    event: String,
    payload_json: String,
    at: String,
}

/// What one delivery run did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Report {
    pub delivered: usize,
    pub failed: usize,
    pub paused: Vec<String>,
}

/// Deliver pending events (the background worker; tests call it directly). `blobs` gives a
/// household's blob store.
pub async fn deliver(
    pool: &Pool,
    blobs: &(dyn Fn(&str) -> BlobStore + Sync),
    opts: &super::runtime::RunOptions,
) -> CoreResult<Report> {
    let mut report = Report::default();
    let queues: Vec<(String, String)> = sqlx::query_as(
        "SELECT DISTINCT d.household_id, d.plugin_id FROM plugin_delivery d
         JOIN plugin_install i ON i.household_id=d.household_id AND i.plugin_id=d.plugin_id
         WHERE d.status='pending' AND i.enabled=1 AND i.paused=0 ORDER BY d.household_id, d.plugin_id",
    )
    .fetch_all(pool)
    .await?;
    if queues.is_empty() || super::kill_switch_on(pool).await? {
        return Ok(report);
    }
    for (household, plugin) in queues {
        let actor = system_actor(&household, &plugin);
        let b = blobs(&household);
        let pending: Vec<Pending> = sqlx::query_as(
            "SELECT e.id AS event_id, e.event, e.payload_json, e.at FROM plugin_delivery d
             JOIN plugin_event e ON e.id=d.event_id
             WHERE d.household_id=? AND d.plugin_id=? AND d.status='pending' ORDER BY e.seq",
        )
        .bind(&household)
        .bind(&plugin)
        .fetch_all(pool)
        .await?;
        for p in pending {
            let input = json!({
                "event": p.event, "id": p.event_id, "at": p.at,
                "payload": serde_json::from_str::<Value>(&p.payload_json).unwrap_or(Value::Null),
            });
            let result = match super::runtime::load(pool, &b, &actor, &plugin).await {
                Ok(loaded) => {
                    let limits = super::host::Limits::resolve(
                        &loaded.manifest.code.as_ref().map(|c| c.limits.clone()).unwrap_or_default(),
                    );
                    let granted = loaded.granted.clone();
                    super::runtime::run_module(
                        pool,
                        &actor,
                        &plugin,
                        &loaded.wasm,
                        granted.clone(),
                        "on_event",
                        input,
                        limits,
                        opts,
                    )
                    .await
                    .and_then(|o| check_output(&o.output).map(|_| (o.output, granted, o.ai)))
                }
                Err(e) => Err(e),
            };
            match result {
                Ok((output, granted, ai)) => {
                    drafts_from(pool, &household, &plugin, &granted, &output, ai.as_ref()).await;
                    sqlx::query(
                        "UPDATE plugin_delivery SET status='delivered', attempts=attempts+1, last_error=NULL, delivered_at=?
                         WHERE household_id=? AND plugin_id=? AND event_id=?",
                    )
                    .bind(time::now_iso())
                    .bind(&household)
                    .bind(&plugin)
                    .bind(&p.event_id)
                    .execute(pool)
                    .await?;
                    sqlx::query("UPDATE plugin_install SET event_failures=0 WHERE household_id=? AND plugin_id=?")
                        .bind(&household)
                        .bind(&plugin)
                        .execute(pool)
                        .await?;
                    report.delivered += 1;
                }
                Err(e) => {
                    report.failed += 1;
                    if failed(pool, &household, &plugin, &p.event_id, &e.to_string()).await? {
                        report.paused.push(plugin.clone());
                    }
                    // Keep the order: nothing behind a failed delivery goes first.
                    break;
                }
            }
        }
    }
    Ok(report)
}

/// `on_event` returns `{ ok: true, drafts? }`.
fn check_output(out: &Value) -> CoreResult<()> {
    if out["ok"] == json!(true) {
        Ok(())
    } else {
        Err(crate::CoreError::invalid("plugin", "on_event did not return { \"ok\": true }"))
    }
}

/// Drafts a delivery returned, each checked like `hearth_draft`. A refused draft is logged and
/// dropped; the delivery still counts as delivered.
async fn drafts_from(
    pool: &Pool,
    household: &str,
    plugin: &str,
    granted: &[String],
    output: &Value,
    ai: Option<&crate::ai::gateway::Provenance>,
) {
    // At most MAX_DRAFTS_PER_RUN per delivery; refusals are audited once per delivery, not per draft.
    let proposed = output["drafts"].as_array().cloned().unwrap_or_default();
    let mut refused = proposed.len().saturating_sub(super::host::MAX_DRAFTS_PER_RUN);
    let mut first_error = None;
    for d in proposed.into_iter().take(super::host::MAX_DRAFTS_PER_RUN) {
        if let Err(e) = super::host_fns::propose(pool, household, plugin, granted, &d, ai, None).await {
            refused += 1;
            first_error.get_or_insert(match e {
                super::host::HostError::Denied(m) | super::host::HostError::Failed(m) => m,
            });
        }
    }
    if refused > 0 {
        let actor = system_actor(household, plugin);
        let detail = json!({ "refused": refused, "error": first_error.unwrap_or_else(|| "too many drafts".into()) });
        let _ = audit::record(pool, Some(&actor), "plugin.draftRefused", plugin, detail).await;
    }
}

/// Record a failed delivery; pause the plugin after [`PAUSE_AFTER`] in a row. Returns whether it paused.
async fn failed(pool: &Pool, household: &str, plugin: &str, event_id: &str, error: &str) -> CoreResult<bool> {
    sqlx::query(
        "UPDATE plugin_delivery SET attempts=attempts+1, last_error=? WHERE household_id=? AND plugin_id=? AND event_id=?",
    )
    .bind(error)
    .bind(household)
    .bind(plugin)
    .bind(event_id)
    .execute(pool)
    .await?;
    let n: i64 = sqlx::query_scalar(
        "UPDATE plugin_install SET event_failures=event_failures+1 WHERE household_id=? AND plugin_id=? RETURNING event_failures",
    )
    .bind(household)
    .bind(plugin)
    .fetch_one(pool)
    .await?;
    if n < PAUSE_AFTER {
        return Ok(false);
    }
    sqlx::query("UPDATE plugin_install SET paused=1 WHERE household_id=? AND plugin_id=?")
        .bind(household)
        .bind(plugin)
        .execute(pool)
        .await?;
    let actor = system_actor(household, plugin);
    audit::record(pool, Some(&actor), "plugin.paused", plugin, json!({ "failures": n, "error": error })).await?;
    Ok(true)
}

/// Plugins paused after failed deliveries, for the guardian's Today list: (id, name).
pub async fn paused(pool: &Pool, household_id: &str) -> CoreResult<Vec<(String, String)>> {
    Ok(sqlx::query_as(
        "SELECT plugin_id, name FROM plugin_install WHERE household_id=? AND paused=1 AND enabled=1 AND event_failures>=?
         ORDER BY name",
    )
    .bind(household_id)
    .bind(PAUSE_AFTER)
    .fetch_all(pool)
    .await?)
}

/// Turn a paused plugin back on; its waiting deliveries are retried. `public_only` is the hosted
/// server's guard for `hearth_init` (ADR-160).
pub async fn resume(
    pool: &Pool,
    blobs: &BlobStore,
    actor: &Actor,
    plugin_id: &str,
    public_only: Option<&super::Guard>,
) -> CoreResult<()> {
    actor.require_guardian()?;
    // It starts again the way an enable does: hearth_init first (Plugin API v1 §6). If that fails it stays paused.
    let row: Option<(String, String, bool)> = sqlx::query_as(
        "SELECT package_blob, granted_json, enabled FROM plugin_install WHERE household_id=? AND plugin_id=? AND paused=1",
    )
    .bind(&actor.household_id)
    .bind(plugin_id)
    .fetch_optional(pool)
    .await?;
    if let Some((blob, granted, true)) = row
        && !blob.is_empty()
    {
        let loaded = super::install::load(&blobs.get(&blob)?)?;
        let granted: Vec<String> = serde_json::from_str(&granted).unwrap_or_default();
        super::install::init(pool, actor, &loaded, &granted, public_only).await?;
    }
    let n = sqlx::query("UPDATE plugin_install SET paused=0, event_failures=0 WHERE household_id=? AND plugin_id=?")
        .bind(&actor.household_id)
        .bind(plugin_id)
        .execute(pool)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(crate::CoreError::not_found("plugin"));
    }
    audit::record(pool, Some(actor), "plugin.resume", plugin_id, json!({})).await?;
    WAKE.notify_one();
    Ok(())
}

/// Clock events, checked by the background worker: `week.started` (once per ISO week, local time),
/// `term.started` / `term.ended` (on or after the day, within a week), and `compliance.task_due`
/// (open tasks due in the next seven days). Each is emitted once per week, term or task and due date.
pub async fn tick(pool: &Pool, now: DateTime<Utc>) -> CoreResult<()> {
    let households: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT household_id FROM plugin_install WHERE kind='code' AND enabled=1
         AND EXISTS (SELECT 1 FROM json_each(granted_json) WHERE value IN
           ('events:week.started','events:term.started','events:term.ended','events:compliance.task_due'))",
    )
    .fetch_all(pool)
    .await?;
    for h in households {
        let hh = crate::household::get(pool, &h).await?;
        let today = time::local_date(now, hh.tz());
        let iso = today.iso_week();
        let week = format!("{}-W{:02}", iso.year(), iso.week());
        once(pool, &h, "week.started", "$.week", &week, json!({ "week": week, "household_tz": hh.timezone })).await?;
        let terms: Vec<(String, String, String)> =
            sqlx::query_as("SELECT id, start_date, end_date FROM term WHERE household_id=?")
                .bind(&h)
                .fetch_all(pool)
                .await?;
        let recent = |d: &str| time::parse_date(d).is_ok_and(|d| d <= today && today - d <= Duration::days(7));
        for (id, start, end) in terms {
            if recent(&start) && time::parse_date(&end).is_ok_and(|e| e >= today) {
                once(pool, &h, "term.started", "$.term_id", &id, json!({ "term_id": id })).await?;
            }
            if time::parse_date(&end).is_ok_and(|e| e < today && today - e <= Duration::days(7)) {
                once(pool, &h, "term.ended", "$.term_id", &id, json!({ "term_id": id })).await?;
            }
        }
        let due: Vec<(String, String)> = sqlx::query_as(
            "SELECT id, due_on FROM compliance_task WHERE household_id=? AND status='open' AND due_on IS NOT NULL",
        )
        .bind(&h)
        .fetch_all(pool)
        .await?;
        for (id, on) in due {
            if time::parse_date(&on).is_ok_and(|d| d >= today && d - today <= Duration::days(7)) {
                let key = format!("{id}@{on}");
                once(pool, &h, "compliance.task_due", "$.key", &key, json!({ "task_id": id, "due": on, "key": key }))
                    .await?;
            }
        }
    }
    Ok(())
}

/// Publish a clock event unless one with the same key was already stored.
async fn once(pool: &Pool, household: &str, event: &str, path: &str, key: &str, payload: Value) -> CoreResult<()> {
    let seen: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM plugin_event WHERE household_id=? AND event=? AND json_extract(payload_json, ?)=?",
    )
    .bind(household)
    .bind(event)
    .bind(path)
    .bind(key)
    .fetch_one(pool)
    .await?;
    if seen == 0 {
        publish(pool, household, event, payload).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::plugins::runtime::RunOptions;
    use crate::plugins::runtime::tests::{PROBE, blobs, probe_package};
    use crate::plugins::{InstallOptions, install};
    use crate::scheduler::testkit::{Week, week};

    async fn setup(events: &[&str], caps: &[&str]) -> (Pool, Week, BlobStore) {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        let mut approved: Vec<String> = caps.iter().map(|c| c.to_string()).collect();
        approved.push("ui:report".into());
        approved.extend(events.iter().map(|e| format!("events:{e}")));
        let opts = InstallOptions { approved, allow_unsigned: true, ..Default::default() };
        install(&pool, &b, &w.actor, &probe_package("1.0.0", caps, events, json!({})), &opts).await.unwrap();
        (pool, w, b)
    }

    async fn run(pool: &Pool, b: &BlobStore) -> Report {
        let b = b.clone();
        deliver(pool, &move |_: &str| b.clone(), &RunOptions::default()).await.unwrap()
    }

    /// Event ids the probe recorded in its storage, in the order it saw them.
    async fn recorded(pool: &Pool) -> Vec<String> {
        let v: Option<String> =
            sqlx::query_scalar("SELECT value_json FROM plugin_kv WHERE plugin_id=? AND key='events'")
                .bind(PROBE)
                .fetch_optional(pool)
                .await
                .unwrap();
        let v: Value = v.map(|s| serde_json::from_str(&s).unwrap()).unwrap_or(json!([]));
        v.as_array().unwrap().iter().map(|e| e["id"].as_str().unwrap().to_string()).collect()
    }

    /// The S247 check: a recording plugin gets every subscribed event once, in order, after the fact.
    #[tokio::test(flavor = "multi_thread")]
    async fn subscribed_events_arrive_in_order_once() {
        let (pool, w, b) = setup(&["block.status_changed", "week.started"], &["storage"]).await;
        let h = &w.actor.household_id;
        let block = crate::scheduler::blocks::create(
            &pool,
            &w.actor,
            crate::scheduler::blocks::NewBlock {
                title: "Math".into(),
                category_id: w.cat_eli.clone(),
                start_at: "2026-11-10T15:00:00Z".into(),
                duration_min: 45,
                student_ids: vec![w.eli.clone()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let occ = "2026-11-10T15:00:00Z";
        crate::scheduler::ops::set_status(&pool, &w.actor, &block.row.id, occ, "done").await.unwrap();
        // Unchanged status: no event.
        crate::scheduler::ops::set_status(&pool, &w.actor, &block.row.id, occ, "done").await.unwrap();
        publish(&pool, h, "week.started", json!({ "week": "2026-W46" })).await.unwrap().unwrap();
        publish(&pool, h, "week.started", json!({ "week": "2026-W47" })).await.unwrap().unwrap();
        assert!(publish(&pool, h, "reading.finished", json!({})).await.unwrap().is_none(), "nobody listens");
        assert!(recorded(&pool).await.is_empty(), "delivery is asynchronous");

        let report = run(&pool, &b).await;
        assert_eq!((report.delivered, report.failed), (3, 0));
        let expected: Vec<String> =
            sqlx::query_scalar("SELECT id FROM plugin_event ORDER BY seq").fetch_all(&pool).await.unwrap();
        assert_eq!(recorded(&pool).await, expected);
        let first: String = sqlx::query_scalar("SELECT payload_json FROM plugin_event ORDER BY seq LIMIT 1")
            .fetch_one(&pool)
            .await
            .unwrap();
        let first: Value = serde_json::from_str(&first).unwrap();
        assert_eq!((first["old"].as_str(), first["new"].as_str()), (Some("planned"), Some("done")));
        assert_eq!(run(&pool, &b).await.delivered, 0, "nothing is delivered twice");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn failures_hold_the_queue_and_pause_after_five() {
        let (pool, w, b) = setup(&["week.started"], &["storage"]).await;
        let h = &w.actor.household_id;
        publish(&pool, h, "week.started", json!({ "fail": true })).await.unwrap();
        let next = publish(&pool, h, "week.started", json!({ "week": "2026-W47" })).await.unwrap().unwrap();
        for i in 1..=PAUSE_AFTER {
            let r = run(&pool, &b).await;
            assert_eq!((r.delivered, r.failed), (0, 1), "run {i}: the event behind the failure waits");
            assert_eq!(!r.paused.is_empty(), i == PAUSE_AFTER);
        }
        assert_eq!(paused(&pool, h).await.unwrap().len(), 1, "the guardian is told");
        assert_eq!(run(&pool, &b).await, Report::default(), "a paused plugin gets nothing");
        let audited: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM audit_log WHERE action='plugin.paused'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(audited, 1);
        // Once the cause is fixed, resuming delivers what waited, in order.
        sqlx::query("UPDATE plugin_event SET payload_json='{}' WHERE id<>?").bind(&next).execute(&pool).await.unwrap();
        resume(&pool, &b, &w.actor, PROBE, None).await.unwrap();
        assert_eq!(run(&pool, &b).await.delivered, 2);
        assert!(paused(&pool, h).await.unwrap().is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn drafts_returned_by_on_event_need_their_capability() {
        let (pool, w, b) = setup(&["week.started"], &["storage", "draft:schedule"]).await;
        let h = &w.actor.household_id;
        let ok = json!({ "entity": "schedule", "op": "create", "data": { "title": "Review" } });
        let refused = json!({ "entity": "assignments", "op": "create", "data": { "title": "Quiz" } });
        publish(&pool, h, "week.started", json!({ "draft": ok })).await.unwrap();
        publish(&pool, h, "week.started", json!({ "draft": refused })).await.unwrap();
        assert_eq!(run(&pool, &b).await.delivered, 2);
        let drafts: Vec<String> =
            sqlx::query_scalar("SELECT target_type FROM ai_draft WHERE status='pending' AND source='plugin'")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(drafts, ["schedule"]);
        let refusals: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM audit_log WHERE action='plugin.draftRefused'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(refusals, 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn clock_events_fire_once_each() {
        let (pool, _w, _b) = setup(&["week.started", "term.started"], &["storage"]).await;
        let now = |s: &str| DateTime::parse_from_rfc3339(s).unwrap().to_utc();
        tick(&pool, now("2026-11-10T15:00:00Z")).await.unwrap();
        tick(&pool, now("2026-11-12T15:00:00Z")).await.unwrap();
        let weeks: Vec<String> = sqlx::query_scalar(
            "SELECT json_extract(payload_json, '$.week') FROM plugin_event WHERE event='week.started' ORDER BY seq",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(weeks, ["2026-W46"]);
        tick(&pool, now("2026-11-16T15:00:00Z")).await.unwrap();
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM plugin_event WHERE event='week.started'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(n, 2);
    }
}
