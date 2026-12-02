//! Audit log: every mutating service records who did what to which target.

use serde_json::Value;

use crate::CoreResult;
use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::time::now_iso;

/// Write one audit row. `actor` is `None` for system actions (first-run setup, feed sync).
pub async fn record(pool: &Pool, actor: Option<&Actor>, action: &str, target: &str, detail: Value) -> CoreResult<()> {
    record_with(pool, actor, action, target, detail).await
}

/// `record` on a given executor, such as a transaction, so the row commits (or not) with the
/// change it records.
pub async fn record_with<'e>(
    ex: impl sqlx::SqliteExecutor<'e>,
    actor: Option<&Actor>,
    action: &str,
    target: &str,
    detail: Value,
) -> CoreResult<()> {
    sqlx::query(
        "INSERT INTO audit_log (id, at, user_id, household_id, action, target, detail_json) VALUES (?,?,?,?,?,?,?)",
    )
    .bind(new_id())
    .bind(now_iso())
    .bind(actor.map(|a| a.user_id.clone()))
    .bind(actor.map(|a| a.household_id.clone()))
    .bind(action)
    .bind(target)
    .bind(detail.to_string())
    .execute(ex)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, serde::Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct AuditRow {
    pub id: String,
    pub at: String,
    pub user_id: Option<String>,
    pub action: String,
    pub target: Option<String>,
    pub detail_json: Option<String>,
}

/// Most recent rows first.
pub async fn recent(pool: &Pool, limit: i64) -> CoreResult<Vec<AuditRow>> {
    Ok(sqlx::query_as("SELECT * FROM audit_log ORDER BY at DESC, id DESC LIMIT ?").bind(limit).fetch_all(pool).await?)
}

#[cfg(test)]
mod tests {
    use crate::auth::{Actor, Role};
    use crate::db::open_in_memory;
    use crate::{household, students};

    #[tokio::test]
    async fn student_create_writes_one_audit_row() {
        let pool = open_in_memory().await.unwrap();
        let h = household::create(&pool, "H", "US-TX", "America/Chicago").await.unwrap();
        let actor =
            Actor { user_id: "guardian-1".into(), role: Role::Guardian, household_id: h.id.clone(), student_id: None };
        let s = students::create(
            &pool,
            &actor,
            students::NewStudent { display_name: "Eli".into(), birthdate: "2015-09-01".into(), ..Default::default() },
        )
        .await
        .unwrap();
        let rows = super::recent(&pool, 10).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].action, "student.create");
        assert_eq!(rows[0].target.as_deref(), Some(s.id.as_str()));
        assert_eq!(rows[0].user_id.as_deref(), Some("guardian-1"));
    }
}
