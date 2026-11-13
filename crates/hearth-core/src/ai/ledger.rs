//! The AI call log (`ai_call_log`, AI_INTEGRATION §7 "AI log"): one row per model call attempt,
//! denial, cache hit or block. Rows hold metadata only (who, which feature or app, the data class,
//! where it went, tokens, outcome), never prompt text, output text or keys.
//!
//! A call writes a `started` row before the provider is reached ([`begin`]), so it is logged even if
//! Hearth stops mid-call, and [`finish`] sets the outcome.

use super::DataClass;
use super::types::Usage;
use crate::db::Pool;
use crate::{CoreResult, ids, time};

/// Who called and about what.
#[derive(Debug, Clone)]
pub struct CallRecord<'a> {
    pub household_id: &'a str,
    /// `user:<id>`, `plugin:<id>` or `app:<id>`.
    pub actor: String,
    pub feature_key: Option<&'a str>,
    pub mcp_app_id: Option<&'a str>,
    pub data_class: DataClass,
    pub provider_id: Option<&'a str>,
    pub model: Option<&'a str>,
}

/// A started call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallId(String);

impl CallId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

async fn insert(pool: &Pool, r: &CallRecord<'_>, outcome: &str) -> CoreResult<CallId> {
    let id = ids::new_id();
    sqlx::query(
        "INSERT INTO ai_call_log (id, at, household_id, actor, feature_key, mcp_app_id, data_class, provider_id, model, outcome)
         VALUES (?,?,?,?,?,?,?,?,?,?)",
    )
    .bind(&id)
    .bind(time::now_iso())
    .bind(r.household_id)
    .bind(&r.actor)
    .bind(r.feature_key)
    .bind(r.mcp_app_id)
    .bind(r.data_class.as_str())
    .bind(r.provider_id)
    .bind(r.model)
    .bind(outcome)
    .execute(pool)
    .await?;
    Ok(CallId(id))
}

/// Log a call that is about to reach a provider.
pub async fn begin(pool: &Pool, r: &CallRecord<'_>) -> CoreResult<CallId> {
    insert(pool, r, "started").await
}

/// Set a started call's outcome and token counts.
pub async fn finish(pool: &Pool, id: &CallId, outcome: &str, usage: Usage) -> CoreResult<()> {
    sqlx::query("UPDATE ai_call_log SET outcome=?, tokens_in=?, tokens_out=? WHERE id=?")
        .bind(outcome)
        .bind(usage.input_tokens.map(i64::from))
        .bind(usage.output_tokens.map(i64::from))
        .bind(&id.0)
        .execute(pool)
        .await?;
    Ok(())
}

/// Log something that did not reach a provider: a denial, a cache hit, a block.
pub async fn record(pool: &Pool, r: &CallRecord<'_>, outcome: &str) -> CoreResult<()> {
    insert(pool, r, outcome).await.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    #[tokio::test]
    async fn begin_finish_and_record() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let r = CallRecord {
            household_id: &w.actor.household_id,
            actor: format!("user:{}", w.actor.user_id),
            feature_key: Some("probe"),
            mcp_app_id: None,
            data_class: DataClass::D0,
            provider_id: Some("p1"),
            model: Some("m"),
        };
        let id = begin(&pool, &r).await.unwrap();
        let o: String = sqlx::query_scalar("SELECT outcome FROM ai_call_log WHERE id=?")
            .bind(id.as_str())
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(o, "started");
        finish(&pool, &id, "ok", Usage { input_tokens: Some(10), output_tokens: Some(3) }).await.unwrap();
        record(&pool, &r, "denied_feature_off").await.unwrap();
        let rows: Vec<(String, Option<i64>, Option<i64>, String)> =
            sqlx::query_as("SELECT outcome, tokens_in, tokens_out, data_class FROM ai_call_log ORDER BY outcome DESC")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(
            rows,
            [("ok".into(), Some(10), Some(3), "D0".into()), ("denied_feature_off".into(), None, None, "D0".into())]
        );
    }
}
