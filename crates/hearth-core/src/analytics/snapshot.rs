//! `metric_snapshot`: a per-student cache of computed metrics. Always safe to throw away.

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::db::Pool;
use crate::{CoreError, CoreResult, time};

/// A cached result and when it was computed.
pub struct Cached<T> {
    pub computed_at: String,
    pub value: T,
}

pub async fn get<T: DeserializeOwned>(
    pool: &Pool,
    student_id: &str,
    metric: &str,
    range: &str,
) -> CoreResult<Option<Cached<T>>> {
    let row: Option<(String, String)> = sqlx::query_as(
        "SELECT computed_at, json FROM metric_snapshot WHERE student_id=? AND metric_key=? AND range_key=?",
    )
    .bind(student_id)
    .bind(metric)
    .bind(range)
    .fetch_optional(pool)
    .await?;
    Ok(row.and_then(|(at, j)| serde_json::from_str(&j).ok().map(|value| Cached { computed_at: at, value })))
}

pub async fn put<T: Serialize>(pool: &Pool, student_id: &str, metric: &str, range: &str, value: &T) -> CoreResult<()> {
    let json = serde_json::to_string(value).map_err(CoreError::internal)?;
    sqlx::query(
        "INSERT INTO metric_snapshot (student_id, metric_key, range_key, computed_at, json) VALUES (?,?,?,?,?)
         ON CONFLICT (student_id, metric_key, range_key) DO UPDATE SET computed_at=excluded.computed_at, json=excluded.json",
    )
    .bind(student_id)
    .bind(metric)
    .bind(range)
    .bind(time::now_iso())
    .bind(json)
    .execute(pool)
    .await?;
    Ok(())
}

/// Drop a student's cached metrics (after their data changes).
pub async fn clear(pool: &Pool, student_id: &str) -> CoreResult<()> {
    sqlx::query("DELETE FROM metric_snapshot WHERE student_id=?").bind(student_id).execute(pool).await?;
    Ok(())
}
