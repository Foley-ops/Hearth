//! The log of every host-function call (Plugin API v1 §10).

use serde::Serialize;

use super::host::HostCall;
use crate::CoreResult;
use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;

/// Written in one transaction (a run makes at most `host::MAX_HOST_CALLS` calls).
pub async fn record(pool: &Pool, household_id: &str, plugin_id: &str, calls: &[HostCall]) -> CoreResult<()> {
    if calls.is_empty() {
        return Ok(());
    }
    let mut tx = pool.begin().await?;
    for c in calls {
        sqlx::query(
            "INSERT INTO plugin_call_log (id, household_id, plugin_id, function, capability, allowed, bytes_in, bytes_out, at)
             VALUES (?,?,?,?,?,?,?,?,?)",
        )
        .bind(new_id())
        .bind(household_id)
        .bind(plugin_id)
        .bind(&c.function)
        .bind(&c.capability)
        .bind(c.allowed)
        .bind(c.bytes_in as i64)
        .bind(c.bytes_out as i64)
        .bind(&c.at)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LoggedCall {
    pub plugin_id: String,
    pub function: String,
    pub capability: Option<String>,
    pub allowed: bool,
    pub bytes_in: i64,
    pub bytes_out: i64,
    pub at: String,
}

/// The household's latest host calls, optionally for one plugin.
pub async fn list(pool: &Pool, actor: &Actor, plugin_id: Option<&str>, limit: i64) -> CoreResult<Vec<LoggedCall>> {
    actor.require_guardian()?;
    Ok(sqlx::query_as(
        "SELECT plugin_id, function, capability, allowed, bytes_in, bytes_out, at FROM plugin_call_log
         WHERE household_id=? AND (? IS NULL OR plugin_id=?) ORDER BY at DESC, rowid DESC LIMIT ?",
    )
    .bind(&actor.household_id)
    .bind(plugin_id)
    .bind(plugin_id)
    .bind(limit.clamp(1, 1000))
    .fetch_all(pool)
    .await?)
}
