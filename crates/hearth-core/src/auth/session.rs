//! Server-side sessions: random 256-bit ids, a CSRF token each, fixed expiry by role.

use chrono::Duration;
use serde::Serialize;

use crate::auth::{Actor, Role};
use crate::db::Pool;
use crate::time::{UtcTime, format_iso, now_utc, parse_iso};
use crate::{CoreError, CoreResult};

/// Random hex token of `bytes` bytes.
pub fn random_token(bytes: usize) -> CoreResult<String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(CoreError::internal)?;
    Ok(hex::encode(buf))
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub user_id: String,
    pub created_at: String,
    pub expires_at: String,
    pub device: Option<String>,
    pub csrf_token: String,
}

/// Session lifetime: 30 days for adults, 12 hours for students.
pub fn lifetime(role: Role) -> Duration {
    match role {
        Role::Student => Duration::hours(12),
        _ => Duration::days(30),
    }
}

pub async fn create_at(
    pool: &Pool,
    user_id: &str,
    role: Role,
    device: Option<&str>,
    now: UtcTime,
) -> CoreResult<Session> {
    let id = random_token(32)?;
    let csrf = random_token(32)?;
    sqlx::query("INSERT INTO session (id,user_id,created_at,expires_at,device,csrf_token) VALUES (?,?,?,?,?,?)")
        .bind(&id)
        .bind(user_id)
        .bind(format_iso(now))
        .bind(format_iso(now + lifetime(role)))
        .bind(device)
        .bind(&csrf)
        .execute(pool)
        .await?;
    Ok(sqlx::query_as("SELECT * FROM session WHERE id=?").bind(&id).fetch_one(pool).await?)
}

pub async fn create(pool: &Pool, user_id: &str, role: Role, device: Option<&str>) -> CoreResult<Session> {
    create_at(pool, user_id, role, device, now_utc()).await
}

/// A live session and the actor it belongs to.
#[derive(Debug, Clone)]
pub struct Validated {
    pub session: Session,
    pub actor: Actor,
}

/// Look up a session; missing, expired or revoked sessions are `Forbidden`.
pub async fn validate_at(pool: &Pool, id: &str, now: UtcTime) -> CoreResult<Validated> {
    let session: Session = sqlx::query_as("SELECT * FROM session WHERE id=?")
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::forbidden("not signed in"))?;
    if parse_iso(&session.expires_at)? <= now {
        return Err(CoreError::forbidden("session expired"));
    }
    let row: (String, String, Option<String>) =
        sqlx::query_as("SELECT role, household_id, student_id FROM app_user WHERE id=?")
            .bind(&session.user_id)
            .fetch_optional(pool)
            .await?
            .ok_or_else(|| CoreError::forbidden("not signed in"))?;
    let role = Role::parse(&row.0).ok_or_else(|| CoreError::internal("bad role"))?;
    let actor = Actor { user_id: session.user_id.clone(), role, household_id: row.1, student_id: row.2 };
    Ok(Validated { session, actor })
}

pub async fn validate(pool: &Pool, id: &str) -> CoreResult<Validated> {
    validate_at(pool, id, now_utc()).await
}

pub async fn revoke(pool: &Pool, id: &str) -> CoreResult<()> {
    sqlx::query("DELETE FROM session WHERE id=?").bind(id).execute(pool).await?;
    Ok(())
}

/// Revoke every session of a user (e.g. after a PIN or password change).
pub async fn revoke_user(pool: &Pool, user_id: &str) -> CoreResult<()> {
    sqlx::query("DELETE FROM session WHERE user_id=?").bind(user_id).execute(pool).await?;
    Ok(())
}

/// Delete expired sessions; returns how many.
pub async fn purge_expired_at(pool: &Pool, now: UtcTime) -> CoreResult<u64> {
    Ok(sqlx::query("DELETE FROM session WHERE expires_at <= ?")
        .bind(format_iso(now))
        .execute(pool)
        .await?
        .rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::testutil;

    async fn user(pool: &Pool, hid: &str) {
        sqlx::query("INSERT INTO app_user (id,household_id,role,display_name,created_at,updated_at) VALUES ('u1',?,'guardian','G','x','x')")
            .bind(hid)
            .execute(pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn expired_and_revoked_rejected() {
        let pool = open_in_memory().await.unwrap();
        let (h, _) = testutil::guardian(&pool).await;
        user(&pool, &h.id).await;
        let now = parse_iso("2026-11-12T12:00:00Z").unwrap();
        let s = create_at(&pool, "u1", Role::Guardian, None, now).await.unwrap();
        assert_eq!(s.id.len(), 64);
        let v = validate_at(&pool, &s.id, now + Duration::days(29)).await.unwrap();
        assert_eq!(v.actor.role, Role::Guardian);
        assert!(matches!(validate_at(&pool, &s.id, now + Duration::days(31)).await, Err(CoreError::Forbidden(_))));
        assert_eq!(purge_expired_at(&pool, now + Duration::days(31)).await.unwrap(), 1);

        let s2 = create_at(&pool, "u1", Role::Student, None, now).await.unwrap();
        assert!(validate_at(&pool, &s2.id, now + Duration::hours(13)).await.is_err());
        let s3 = create_at(&pool, "u1", Role::Guardian, None, now).await.unwrap();
        revoke(&pool, &s3.id).await.unwrap();
        assert!(matches!(validate_at(&pool, &s3.id, now).await, Err(CoreError::Forbidden(_))));
    }
}
