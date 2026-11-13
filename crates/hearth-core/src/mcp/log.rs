//! MCP calls in the AI log (AI_INTEGRATION §7): one `ai_call_log` row per call a connected app
//! makes, with the app as actor, what it called, the data class and how it ended. Like every AI log
//! row it holds metadata only, never arguments or results (ADR-100).

use super::Caller;
use super::connections::AuthFailure;
use crate::CoreResult;
use crate::ai::DataClass;
use crate::ai::ledger::{self, CallRecord};
use crate::db::Pool;

/// Write one row for a call `caller` made. `what` is a tool name, a listing method such as
/// `tools/list`, or a fixed key for a name the client sent that Hearth does not know; the row's
/// feature key is `mcp:<what>`.
pub async fn log_call(pool: &Pool, caller: &Caller, what: &str, class: DataClass, outcome: &str) -> CoreResult<()> {
    let feature_key = format!("mcp:{what}");
    ledger::record(
        pool,
        &CallRecord {
            household_id: &caller.actor.household_id,
            actor: format!("app:{}", caller.connection_id),
            feature_key: Some(&feature_key),
            mcp_app_id: Some(&caller.connection_id),
            data_class: class,
            provider_id: None,
            model: None,
        },
        outcome,
    )
    .await
}

/// Write one row for a token that named a connection but was refused: revoked, expired, its
/// creator no longer a guardian there, or used over the wrong transport. The row names the
/// connection (actor `app:<id>`), feature key `mcp:auth`, class D0. A token that names no
/// connection, or a database failure, has no household to log under: a warning goes to the server
/// log instead (never the token).
pub async fn log_denial(pool: &Pool, f: &AuthFailure) -> CoreResult<()> {
    let (household_id, id, outcome) = match f {
        AuthFailure::Revoked { household_id, id } => (household_id, id, "denied_revoked"),
        AuthFailure::Expired { household_id, id } => (household_id, id, "denied_expired"),
        AuthFailure::NotGuardian { household_id, id } => (household_id, id, "denied_owner"),
        AuthFailure::WrongTransport { household_id, id } => (household_id, id, "denied_transport"),
        AuthFailure::Unknown => {
            tracing::warn!("MCP: refused an unknown connection token");
            return Ok(());
        }
        AuthFailure::Internal(e) => {
            tracing::warn!("MCP: could not check a connection token: {e}");
            return Ok(());
        }
    };
    ledger::record(
        pool,
        &CallRecord {
            household_id,
            actor: format!("app:{id}"),
            feature_key: Some("mcp:auth"),
            mcp_app_id: Some(id),
            data_class: DataClass::D0,
            provider_id: None,
            model: None,
        },
        outcome,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::mcp::{Scope, Transport};
    use crate::scheduler::testkit::week;

    #[tokio::test]
    async fn a_call_is_logged_with_the_app_tool_class_and_outcome() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let caller = Caller {
            connection_id: "conn1".into(),
            app_name: "Desk app".into(),
            scope: Scope::Read,
            transport: Transport::Http,
            actor: w.actor.clone(),
        };
        log_call(&pool, &caller, "hearth_get_gradebook", DataClass::D2, "ok").await.unwrap();
        let row: (String, String, Option<String>, Option<String>, String, String, Option<String>) = sqlx::query_as(
            "SELECT household_id, actor, feature_key, mcp_app_id, data_class, outcome, provider_id FROM ai_call_log",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(
            row,
            (
                w.actor.household_id.clone(),
                "app:conn1".into(),
                Some("mcp:hearth_get_gradebook".into()),
                Some("conn1".into()),
                "D2".into(),
                "ok".into(),
                None
            )
        );
    }
}
