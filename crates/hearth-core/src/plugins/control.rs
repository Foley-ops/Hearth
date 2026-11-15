//! The guardian's switches for code plugins (Plugin API v1 §10): a global kill switch that stops
//! every code plugin at once, and a per-plugin pause. Both stop runs, views, actions and event
//! delivery; nothing is uninstalled and waiting events are kept.

use serde_json::json;

use super::KILL_SWITCH;
use crate::auth::Actor;
use crate::db::Pool;
use crate::{CoreError, CoreResult, audit, settings};

/// Turn every code plugin off (or back on).
pub async fn set_kill_switch(pool: &Pool, actor: &Actor, on: bool) -> CoreResult<()> {
    actor.require_guardian()?;
    settings::set(pool, KILL_SWITCH, &on).await?;
    audit::record(pool, Some(actor), "plugin.killSwitch", "plugins", json!({ "on": on })).await?;
    if !on {
        super::events::WAKE.notify_one();
    }
    Ok(())
}

/// Pause one code plugin. [`super::events::resume`] turns it back on.
pub async fn pause(pool: &Pool, actor: &Actor, plugin_id: &str) -> CoreResult<()> {
    actor.require_guardian()?;
    let n = sqlx::query("UPDATE plugin_install SET paused=1 WHERE household_id=? AND plugin_id=? AND kind='code'")
        .bind(&actor.household_id)
        .bind(plugin_id)
        .execute(pool)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(CoreError::not_found("code plugin"));
    }
    audit::record(pool, Some(actor), "plugin.pause", plugin_id, json!({})).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::plugins::runtime::tests::{PROBE, action, blobs, install_probe};
    use crate::scheduler::testkit::week;
    use serde_json::json;

    #[tokio::test(flavor = "multi_thread")]
    async fn pause_and_kill_switch_stop_plugins_without_removing_them() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_probe(&pool, &b, &w.actor, &["read:students"], json!({})).await;
        action(&pool, &b, &w.actor, json!({})).await.unwrap();

        pause(&pool, &w.actor, PROBE).await.unwrap();
        assert!(action(&pool, &b, &w.actor, json!({})).await.is_err());
        assert!(crate::plugins::slots::contributions(&pool, &w.actor, "progress.report").await.unwrap().is_empty());
        assert!(
            crate::plugins::events::paused(&pool, &w.actor.household_id).await.unwrap().is_empty(),
            "a pause the guardian chose is not a failure notice"
        );
        crate::plugins::events::resume(&pool, &b, &w.actor, PROBE, None).await.unwrap();
        action(&pool, &b, &w.actor, json!({})).await.unwrap();

        let co = Actor { role: crate::auth::Role::Coteacher, ..w.actor.clone() };
        assert!(set_kill_switch(&pool, &co, true).await.is_err(), "guardians only");
        assert!(pause(&pool, &co, PROBE).await.is_err());
        set_kill_switch(&pool, &w.actor, true).await.unwrap();
        assert!(crate::plugins::kill_switch_on(&pool).await.unwrap());
        assert!(action(&pool, &b, &w.actor, json!({})).await.is_err());
        set_kill_switch(&pool, &w.actor, false).await.unwrap();
        action(&pool, &b, &w.actor, json!({})).await.unwrap();
        let still: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM plugin_install").fetch_one(&pool).await.unwrap();
        assert_eq!(still, 1);
        let audited: Vec<String> = sqlx::query_scalar(
            "SELECT action FROM audit_log WHERE action IN ('plugin.pause','plugin.resume','plugin.killSwitch') ORDER BY at, rowid",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(audited, ["plugin.pause", "plugin.resume", "plugin.killSwitch", "plugin.killSwitch"]);
    }

    /// The call log keeps every host call, allowed or denied.
    #[tokio::test(flavor = "multi_thread")]
    async fn every_host_call_is_logged() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_probe(&pool, &b, &w.actor, &["read:students"], json!({})).await;
        action(&pool, &b, &w.actor, json!({ "call": "query", "input": { "entity": "students" } })).await.unwrap();
        let _ = action(&pool, &b, &w.actor, json!({ "call": "query", "input": { "entity": "grades" } })).await;
        action(&pool, &b, &w.actor, json!({ "call": "log", "input": { "message": "hi" } })).await.unwrap();
        let calls = crate::plugins::audit_log::list(&pool, &w.actor, None, 50).await.unwrap();
        let seen: Vec<(String, Option<String>, bool)> =
            calls.iter().rev().map(|c| (c.function.clone(), c.capability.clone(), c.allowed)).collect();
        assert_eq!(
            seen,
            [
                ("hearth_log".to_string(), None, true), // hearth_init at install
                ("hearth_query".to_string(), Some("read:students".to_string()), true),
                ("hearth_query".to_string(), Some("read:grades".to_string()), false),
                ("hearth_log".to_string(), None, true),
            ]
        );
        assert!(calls.iter().all(|c| c.plugin_id == PROBE && c.bytes_in > 0));
        let co = Actor { role: crate::auth::Role::Coteacher, ..w.actor.clone() };
        assert!(crate::plugins::audit_log::list(&pool, &co, None, 50).await.is_err());
    }
}
