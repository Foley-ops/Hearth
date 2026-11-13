//! Connected AI apps (AI_INTEGRATION §3.3, ADR-107): a guardian creates a connection with a scope
//! and a transport and is shown its token once; Hearth keeps only a SHA-256 hash of it. A
//! connection expires after 90 days and can be revoked at any time. An app always acts as the
//! guardian who created the connection, re-checked on every request, so it never runs as a student,
//! a co-teacher or someone who has left the household.

use chrono::Duration;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::Digest;

use super::{Caller, Scope, Transport};
use crate::auth::{Actor, Role, session, users};
use crate::db::Pool;
use crate::time::{UtcTime, format_iso, parse_iso};
use crate::{CoreError, CoreResult, audit, ids};

/// Every Hearth connection token starts with this (a versioned prefix, so a leaked token is easy
/// to recognise and a future format can coexist).
pub const TOKEN_PREFIX: &str = "hm1_";
/// A connection's fixed lifetime (§3.3 "expire after 90 days by default"; D25: no picker).
pub const LIFETIME_DAYS: i64 = 90;
/// `last_used_at` is written at most once in this many seconds per connection.
const TOUCH_EVERY_SECS: i64 = 60;
const MAX_APP_NAME: usize = 80;

/// The stored form of a token: lowercase hex SHA-256. Tokens are 256-bit random values, so a fast
/// hash is enough (no password hashing) and the lookup goes through the unique index.
pub fn hash_token(token: &str) -> String {
    hex::encode(sha2::Sha256::digest(token.as_bytes()))
}

/// A connection as the guardian sees it. Never carries the token or its hash.
#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    pub id: String,
    pub app_name: String,
    pub scope: String,
    pub transport: String,
    pub created_by: String,
    pub created_at: String,
    pub expires_at: String,
    pub last_used_at: Option<String>,
    pub revoked_at: Option<String>,
}

const COLUMNS: &str = "id, app_name, scope, transport, created_by, created_at, expires_at, last_used_at, revoked_at";

/// What the guardian asks for.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewConnection {
    pub app_name: String,
    pub scope: Scope,
    pub transport: Transport,
    /// The guardian turned on "I understand" for admin scope.
    #[serde(default)]
    pub acknowledge_admin: bool,
}

/// A new connection and its token, which is shown to the guardian once and never again.
#[derive(Debug, Clone, Serialize)]
pub struct Created {
    pub connection: Connection,
    pub token: String,
}

async fn get(pool: &Pool, household_id: &str, id: &str) -> CoreResult<Connection> {
    let sql = format!("SELECT {COLUMNS} FROM mcp_connection WHERE id=? AND household_id=?");
    sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .bind(household_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("connection"))
}

/// Create a connection for the guardian's household. `hosted`: this is a hosted Hearth, where apps
/// connect only through sign-in (OAuth, §3.2), so no static token is ever issued.
pub async fn create_at(
    pool: &Pool,
    actor: &Actor,
    n: NewConnection,
    hosted: bool,
    now: UtcTime,
) -> CoreResult<Created> {
    actor.require_guardian()?;
    let app_name = n.app_name.trim().to_string();
    if app_name.is_empty() {
        return Err(CoreError::invalid("appName", "Name the app you are connecting"));
    }
    if app_name.chars().count() > MAX_APP_NAME {
        return Err(CoreError::invalid("appName", format!("Use at most {MAX_APP_NAME} characters")));
    }
    if hosted {
        return Err(CoreError::invalid("transport", "On a hosted Hearth, connect from your AI app with sign-in"));
    }
    if n.transport == Transport::Oauth {
        return Err(CoreError::invalid("transport", "This kind of app connects through sign-in"));
    }
    if n.scope == Scope::Admin && !n.acknowledge_admin {
        return Err(CoreError::invalid("acknowledgeAdmin", "Turn on “I understand” to give this app admin access"));
    }
    let token = format!("{TOKEN_PREFIX}{}", session::random_token(32)?);
    let id = ids::new_id();
    let created_at = format_iso(now);
    let expires_at = format_iso(now + Duration::days(LIFETIME_DAYS));
    let acknowledged = (n.scope == Scope::Admin).then(|| created_at.clone());
    sqlx::query(
        "INSERT INTO mcp_connection (id, household_id, created_by, app_name, scope, transport, token_hash,
           admin_acknowledged_at, created_at, expires_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&actor.household_id)
    .bind(&actor.user_id)
    .bind(&app_name)
    .bind(n.scope.as_str())
    .bind(n.transport.as_str())
    .bind(hash_token(&token))
    .bind(&acknowledged)
    .bind(&created_at)
    .bind(&expires_at)
    .execute(pool)
    .await?;
    audit::record(
        pool,
        Some(actor),
        "mcp.connection.create",
        &id,
        json!({ "appName": app_name, "scope": n.scope.as_str(), "transport": n.transport.as_str() }),
    )
    .await?;
    Ok(Created { connection: get(pool, &actor.household_id, &id).await?, token })
}

/// The household's connections that have not been revoked, newest first (expired ones included,
/// so the guardian sees them lapse).
pub async fn list(pool: &Pool, actor: &Actor) -> CoreResult<Vec<Connection>> {
    actor.require_guardian()?;
    let sql = format!(
        "SELECT {COLUMNS} FROM mcp_connection WHERE household_id=? AND revoked_at IS NULL
         ORDER BY created_at DESC, id DESC"
    );
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(&actor.household_id).fetch_all(pool).await?)
}

/// Revoke a connection of the guardian's household. Its token stops working on the next request.
/// `NotFound` for an unknown id, another household's connection, or one already revoked.
pub async fn revoke_at(pool: &Pool, actor: &Actor, id: &str, now: UtcTime) -> CoreResult<Connection> {
    actor.require_guardian()?;
    let n = sqlx::query(
        "UPDATE mcp_connection SET revoked_at=?, revoked_by=?
         WHERE id=? AND household_id=? AND revoked_at IS NULL",
    )
    .bind(format_iso(now))
    .bind(&actor.user_id)
    .bind(id)
    .bind(&actor.household_id)
    .execute(pool)
    .await?
    .rows_affected();
    if n == 0 {
        return Err(CoreError::not_found("connection"));
    }
    audit::record(pool, Some(actor), "mcp.connection.revoke", id, json!({})).await?;
    get(pool, &actor.household_id, id).await
}

/// The household that has an unrevoked stdio connection not yet expired at `now`, if any: the
/// desktop's local endpoint runs only while one exists (S309, ADR-108). A desktop database holds one
/// household; were there more, the oldest connection's household is returned.
pub async fn stdio_household_at(pool: &Pool, now: UtcTime) -> CoreResult<Option<String>> {
    Ok(sqlx::query_scalar(
        "SELECT household_id FROM mcp_connection
         WHERE transport='stdio' AND revoked_at IS NULL AND expires_at > ?
         ORDER BY created_at, id LIMIT 1",
    )
    .bind(format_iso(now))
    .fetch_optional(pool)
    .await?)
}

/// Why a token was refused. The variants that name a connection are written to the AI log
/// ([`super::log::log_denial`]); an unknown token names no household, so it is not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthFailure {
    /// Not a Hearth token, or no connection has it.
    Unknown,
    /// The token belongs to a connection made for another transport (a stdio token over HTTP).
    WrongTransport {
        household_id: String,
        id: String,
    },
    Revoked {
        household_id: String,
        id: String,
    },
    Expired {
        household_id: String,
        id: String,
    },
    /// The connection's creator is no longer a guardian of its household.
    NotGuardian {
        household_id: String,
        id: String,
    },
    /// The database could not be read.
    Internal(String),
}

#[derive(sqlx::FromRow)]
struct AuthRow {
    id: String,
    household_id: String,
    app_name: String,
    scope: String,
    transport: String,
    expires_at: String,
    revoked_at: Option<String>,
    created_by: String,
}

/// Authenticate a connection token arriving over `transport` at `now`: the connection must exist,
/// be for this transport, not be revoked or expired, and its creator must still be a guardian of
/// its household. Returns the app's [`Caller`], acting as that guardian.
pub async fn authenticate_at(
    pool: &Pool,
    token: &str,
    transport: Transport,
    now: UtcTime,
) -> Result<Caller, AuthFailure> {
    if !token.starts_with(TOKEN_PREFIX) {
        return Err(AuthFailure::Unknown);
    }
    let internal = |e: CoreError| AuthFailure::Internal(e.to_string());
    let row: Option<AuthRow> = sqlx::query_as(
        "SELECT c.id, c.household_id, c.app_name, c.scope, c.transport, c.expires_at, c.revoked_at, c.created_by
         FROM mcp_connection c WHERE c.token_hash = ?1",
    )
    .bind(hash_token(token))
    .fetch_optional(pool)
    .await
    .map_err(|e| internal(e.into()))?;
    let Some(c) = row else { return Err(AuthFailure::Unknown) };
    let (household_id, id) = (c.household_id.clone(), c.id.clone());
    if c.transport != transport.as_str() {
        return Err(AuthFailure::WrongTransport { household_id, id });
    }
    if c.revoked_at.is_some() {
        return Err(AuthFailure::Revoked { household_id, id });
    }
    // An unreadable expiry counts as expired (fail closed).
    if parse_iso(&c.expires_at).map_or(true, |at| at <= now) {
        return Err(AuthFailure::Expired { household_id, id });
    }
    let actor = match users::get(pool, &c.created_by).await {
        Ok(u) => u.actor().ok(),
        Err(CoreError::NotFound(_)) => None,
        Err(e) => return Err(internal(e)),
    };
    let Some(actor) = actor.filter(|a| a.role == Role::Guardian && a.household_id == c.household_id) else {
        return Err(AuthFailure::NotGuardian { household_id, id });
    };
    let scope = Scope::parse(&c.scope).ok_or_else(|| AuthFailure::Internal(format!("bad scope {}", c.scope)))?;
    sqlx::query(
        "UPDATE mcp_connection SET last_used_at=?1 WHERE id=?2 AND (last_used_at IS NULL OR last_used_at < ?3)",
    )
    .bind(format_iso(now))
    .bind(&c.id)
    .bind(format_iso(now - Duration::seconds(TOUCH_EVERY_SECS)))
    .execute(pool)
    .await
    .map_err(|e| internal(e.into()))?;
    Ok(Caller { connection_id: c.id, app_name: c.app_name, scope, transport, actor })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::users::{SetupGuardian, signup_guardian};
    use crate::db::open_in_memory;
    use crate::students::{self, NewStudent};

    fn t0() -> UtcTime {
        "2026-11-13T15:00:00Z".parse().unwrap()
    }

    /// A household with a real guardian user (connections reference `app_user`).
    async fn guardian(pool: &Pool, login: &str) -> Actor {
        let (_, user) = signup_guardian(
            pool,
            SetupGuardian {
                guardian_name: "Sam".into(),
                login: login.into(),
                password: "correct horse battery".into(),
                household_name: "Home".into(),
                jurisdiction_id: "US-TX".into(),
                timezone: "America/Chicago".into(),
            },
        )
        .await
        .unwrap();
        user.actor().unwrap()
    }

    fn new(scope: Scope, transport: Transport) -> NewConnection {
        NewConnection { app_name: "  Desk app ".into(), scope, transport, acknowledge_admin: false }
    }

    async fn create(pool: &Pool, actor: &Actor, transport: Transport, at: UtcTime) -> Created {
        create_at(pool, actor, new(Scope::Read, transport), false, at).await.unwrap()
    }

    async fn log_rows(pool: &Pool) -> Vec<(String, Option<String>, Option<String>, String, String)> {
        sqlx::query_as("SELECT actor, feature_key, mcp_app_id, data_class, outcome FROM ai_call_log ORDER BY at, id")
            .fetch_all(pool)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn token_is_shown_once_and_stored_hashed() {
        let pool = open_in_memory().await.unwrap();
        let g = guardian(&pool, "sam").await;
        let c = create(&pool, &g, Transport::Http, t0()).await;
        assert!(c.token.starts_with("hm1_") && c.token.len() == 68, "{}", c.token);
        assert_eq!(c.connection.app_name, "Desk app");
        assert_eq!(c.connection.expires_at, "2027-02-11T15:00:00Z", "90 days");
        assert_eq!(c.connection.created_by, g.user_id);
        let stored: (Option<String>, Option<String>) =
            sqlx::query_as("SELECT token_hash, admin_acknowledged_at FROM mcp_connection")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(stored.0.as_deref(), Some(hash_token(&c.token).as_str()));
        assert!(!stored.0.unwrap().contains("hm1_"));
        assert_eq!(stored.1, None);
        // The token appears nowhere else in the database.
        let audit: String =
            sqlx::query_scalar("SELECT detail_json FROM audit_log WHERE action='mcp.connection.create'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(!audit.contains(&c.token[4..]));
        let listed = serde_json::to_value(list(&pool, &g).await.unwrap()).unwrap();
        assert_eq!(listed.as_array().unwrap().len(), 1);
        let keys: Vec<&String> = listed[0].as_object().unwrap().keys().collect();
        assert!(!keys.iter().any(|k| k.contains("token") || k.contains("hash")), "{keys:?}");
        // Two connections never share a token.
        let d = create(&pool, &g, Transport::Http, t0()).await;
        assert_ne!(c.token, d.token);
    }

    #[tokio::test]
    async fn revoked_tokens_are_rejected() {
        let pool = open_in_memory().await.unwrap();
        let g = guardian(&pool, "sam").await;
        let c = create(&pool, &g, Transport::Http, t0()).await;
        let caller = authenticate_at(&pool, &c.token, Transport::Http, t0()).await.unwrap();
        assert_eq!(
            caller,
            Caller {
                connection_id: c.connection.id.clone(),
                app_name: "Desk app".into(),
                scope: Scope::Read,
                transport: Transport::Http,
                actor: g.clone()
            }
        );
        let r = revoke_at(&pool, &g, &c.connection.id, t0() + Duration::minutes(5)).await.unwrap();
        assert_eq!(r.revoked_at.as_deref(), Some("2026-11-13T15:05:00Z"));
        let by: Option<String> =
            sqlx::query_scalar("SELECT revoked_by FROM mcp_connection").fetch_one(&pool).await.unwrap();
        assert_eq!(by.as_deref(), Some(g.user_id.as_str()));
        assert!(list(&pool, &g).await.unwrap().is_empty(), "a revoked connection leaves the list");
        let f = authenticate_at(&pool, &c.token, Transport::Http, t0() + Duration::minutes(6)).await.unwrap_err();
        assert_eq!(f, AuthFailure::Revoked { household_id: g.household_id.clone(), id: c.connection.id.clone() });
        crate::mcp::log_denial(&pool, &f).await.unwrap();
        assert_eq!(
            log_rows(&pool).await,
            [(
                format!("app:{}", c.connection.id),
                Some("mcp:auth".into()),
                Some(c.connection.id.clone()),
                "D0".into(),
                "denied_revoked".into()
            )]
        );
        // Revoking twice is not found; the audit log has both create and revoke.
        assert!(matches!(revoke_at(&pool, &g, &c.connection.id, t0()).await, Err(CoreError::NotFound(_))));
        let actions: Vec<String> =
            sqlx::query_scalar("SELECT action FROM audit_log WHERE action LIKE 'mcp.%' ORDER BY action")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(actions, ["mcp.connection.create", "mcp.connection.revoke"]);
    }

    #[tokio::test]
    async fn expired_tokens_are_rejected() {
        let pool = open_in_memory().await.unwrap();
        let g = guardian(&pool, "sam").await;
        let old = create(&pool, &g, Transport::Http, t0() - Duration::days(91)).await;
        let f = authenticate_at(&pool, &old.token, Transport::Http, t0()).await.unwrap_err();
        assert_eq!(f, AuthFailure::Expired { household_id: g.household_id.clone(), id: old.connection.id.clone() });
        crate::mcp::log_denial(&pool, &f).await.unwrap();
        assert_eq!(log_rows(&pool).await[0].4, "denied_expired");
        // The boundary: a second before expiry works, at expiry exactly it does not.
        let c = create(&pool, &g, Transport::Http, t0()).await;
        let expiry = t0() + Duration::days(LIFETIME_DAYS);
        assert!(authenticate_at(&pool, &c.token, Transport::Http, expiry - Duration::seconds(1)).await.is_ok());
        assert!(matches!(
            authenticate_at(&pool, &c.token, Transport::Http, expiry).await,
            Err(AuthFailure::Expired { .. })
        ));
    }

    #[tokio::test]
    async fn unknown_tokens_are_rejected_and_not_logged() {
        let pool = open_in_memory().await.unwrap();
        let g = guardian(&pool, "sam").await;
        let c = create(&pool, &g, Transport::Http, t0()).await;
        for token in [
            "",
            "hm1_",
            "nope",
            &c.token[4..],
            format!("hm1_{}", "0".repeat(64)).as_str(),
            c.token.to_uppercase().as_str(),
        ] {
            let f = authenticate_at(&pool, token, Transport::Http, t0()).await.unwrap_err();
            assert_eq!(f, AuthFailure::Unknown, "{token}");
            crate::mcp::log_denial(&pool, &f).await.unwrap();
        }
        assert!(log_rows(&pool).await.is_empty(), "no household is known for an unknown token");
    }

    #[tokio::test]
    async fn a_connection_never_runs_as_a_student_or_former_guardian() {
        let pool = open_in_memory().await.unwrap();
        let g = guardian(&pool, "sam").await;
        let c = create(&pool, &g, Transport::Http, t0()).await;
        sqlx::query("UPDATE app_user SET role='coteacher' WHERE id=?").bind(&g.user_id).execute(&pool).await.unwrap();
        let f = authenticate_at(&pool, &c.token, Transport::Http, t0()).await.unwrap_err();
        assert_eq!(f, AuthFailure::NotGuardian { household_id: g.household_id.clone(), id: c.connection.id.clone() });
        crate::mcp::log_denial(&pool, &f).await.unwrap();
        assert_eq!(log_rows(&pool).await[0].4, "denied_owner");
        sqlx::query("UPDATE app_user SET role='guardian' WHERE id=?").bind(&g.user_id).execute(&pool).await.unwrap();
        assert!(authenticate_at(&pool, &c.token, Transport::Http, t0()).await.is_ok());
        // A connection whose creator is a student user never authenticates.
        let eli = students::create(
            &pool,
            &g,
            NewStudent { display_name: "Eli".into(), birthdate: "2015-09-01".into(), ..Default::default() },
        )
        .await
        .unwrap();
        users::set_student_pin(&pool, &g, &eli.id, "1234").await.unwrap();
        let student = users::student_user(&pool, &eli.id).await.unwrap().unwrap();
        sqlx::query("UPDATE mcp_connection SET created_by=?").bind(&student.id).execute(&pool).await.unwrap();
        assert!(matches!(
            authenticate_at(&pool, &c.token, Transport::Http, t0()).await,
            Err(AuthFailure::NotGuardian { .. })
        ));
        // Nor does one whose creator is a guardian of another household.
        let other = guardian(&pool, "kim").await;
        sqlx::query("UPDATE mcp_connection SET created_by=?").bind(&other.user_id).execute(&pool).await.unwrap();
        assert!(matches!(
            authenticate_at(&pool, &c.token, Transport::Http, t0()).await,
            Err(AuthFailure::NotGuardian { .. })
        ));
    }

    #[tokio::test]
    async fn students_and_coteachers_cannot_create_or_manage_connections() {
        let pool = open_in_memory().await.unwrap();
        let g = guardian(&pool, "sam").await;
        let c = create(&pool, &g, Transport::Http, t0()).await;
        let eli = students::create(
            &pool,
            &g,
            NewStudent { display_name: "Eli".into(), birthdate: "2015-09-01".into(), ..Default::default() },
        )
        .await
        .unwrap();
        let student = Actor {
            user_id: "u-eli".into(),
            role: Role::Student,
            household_id: g.household_id.clone(),
            student_id: Some(eli.id.clone()),
        };
        let coteacher = Actor { user_id: "u-co".into(), role: Role::Coteacher, student_id: None, ..g.clone() };
        for actor in [&student, &coteacher] {
            for transport in [Transport::Stdio, Transport::Http] {
                let r = create_at(&pool, actor, new(Scope::Read, transport), false, t0()).await;
                assert!(matches!(r, Err(CoreError::Forbidden(_))), "{:?} {transport:?}", actor.role);
            }
            assert!(matches!(list(&pool, actor).await, Err(CoreError::Forbidden(_))));
            assert!(matches!(revoke_at(&pool, actor, &c.connection.id, t0()).await, Err(CoreError::Forbidden(_))));
        }
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mcp_connection").fetch_one(&pool).await.unwrap();
        assert_eq!(n, 1);
    }

    #[tokio::test]
    async fn stdio_tokens_only_work_on_the_local_socket() {
        let pool = open_in_memory().await.unwrap();
        let g = guardian(&pool, "sam").await;
        let s = create(&pool, &g, Transport::Stdio, t0()).await;
        let f = authenticate_at(&pool, &s.token, Transport::Http, t0()).await.unwrap_err();
        assert_eq!(
            f,
            AuthFailure::WrongTransport { household_id: g.household_id.clone(), id: s.connection.id.clone() }
        );
        crate::mcp::log_denial(&pool, &f).await.unwrap();
        assert_eq!(log_rows(&pool).await[0].4, "denied_transport");
        assert_eq!(authenticate_at(&pool, &s.token, Transport::Stdio, t0()).await.unwrap().transport, Transport::Stdio);
        let h = create(&pool, &g, Transport::Http, t0()).await;
        assert!(matches!(
            authenticate_at(&pool, &h.token, Transport::Stdio, t0()).await,
            Err(AuthFailure::WrongTransport { .. })
        ));
        // The UI never makes an OAuth connection (those come from hosted sign-in).
        let r = create_at(&pool, &g, new(Scope::Read, Transport::Oauth), false, t0()).await;
        assert!(matches!(r, Err(CoreError::Invalid { ref field, .. }) if field == "transport"), "{r:?}");
    }

    #[tokio::test]
    async fn hosted_refuses_static_tokens() {
        let pool = open_in_memory().await.unwrap();
        let g = guardian(&pool, "sam").await;
        for transport in [Transport::Stdio, Transport::Http, Transport::Oauth] {
            let r = create_at(&pool, &g, new(Scope::Read, transport), true, t0()).await;
            assert!(
                matches!(r, Err(CoreError::Invalid { ref message, .. }) if message.contains("sign-in")),
                "{transport:?}: {r:?}"
            );
        }
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mcp_connection").fetch_one(&pool).await.unwrap();
        assert_eq!(n, 0);
    }

    #[tokio::test]
    async fn admin_needs_the_acknowledgment() {
        let pool = open_in_memory().await.unwrap();
        let g = guardian(&pool, "sam").await;
        let r = create_at(&pool, &g, new(Scope::Admin, Transport::Http), false, t0()).await;
        assert!(matches!(r, Err(CoreError::Invalid { ref field, .. }) if field == "acknowledgeAdmin"), "{r:?}");
        let n = NewConnection { acknowledge_admin: true, ..new(Scope::Admin, Transport::Http) };
        let c = create_at(&pool, &g, n, false, t0()).await.unwrap();
        assert_eq!(c.connection.scope, "admin");
        let ack: Option<String> =
            sqlx::query_scalar("SELECT admin_acknowledged_at FROM mcp_connection").fetch_one(&pool).await.unwrap();
        assert_eq!(ack.as_deref(), Some("2026-11-13T15:00:00Z"));
        assert_eq!(authenticate_at(&pool, &c.token, Transport::Http, t0()).await.unwrap().scope, Scope::Admin);
        // The name is required and short.
        for name in ["   ", "x".repeat(81).as_str()] {
            let n = NewConnection { app_name: name.into(), ..new(Scope::Read, Transport::Http) };
            let r = create_at(&pool, &g, n, false, t0()).await;
            assert!(matches!(r, Err(CoreError::Invalid { ref field, .. }) if field == "appName"), "{r:?}");
        }
        let n = NewConnection { app_name: "é".repeat(80), ..new(Scope::Read, Transport::Http) };
        assert!(create_at(&pool, &g, n, false, t0()).await.is_ok(), "80 characters, not bytes");
    }

    #[tokio::test]
    async fn revoking_another_households_connection_is_not_found() {
        let pool = open_in_memory().await.unwrap();
        let a = guardian(&pool, "sam").await;
        let b = guardian(&pool, "kim").await;
        let c = create(&pool, &a, Transport::Http, t0()).await;
        assert!(matches!(revoke_at(&pool, &b, &c.connection.id, t0()).await, Err(CoreError::NotFound(_))));
        assert!(matches!(revoke_at(&pool, &b, "missing", t0()).await, Err(CoreError::NotFound(_))));
        assert!(list(&pool, &b).await.unwrap().is_empty(), "B never sees A's connections");
        let caller = authenticate_at(&pool, &c.token, Transport::Http, t0()).await.unwrap();
        assert_eq!(caller.actor.household_id, a.household_id);
    }

    #[tokio::test]
    async fn last_used_is_touched_at_most_once_a_minute() {
        let pool = open_in_memory().await.unwrap();
        let g = guardian(&pool, "sam").await;
        let c = create(&pool, &g, Transport::Http, t0()).await;
        assert_eq!(c.connection.last_used_at, None);
        let last = || async {
            sqlx::query_scalar::<_, Option<String>>("SELECT last_used_at FROM mcp_connection")
                .fetch_one(&pool)
                .await
                .unwrap()
        };
        authenticate_at(&pool, &c.token, Transport::Http, t0()).await.unwrap();
        authenticate_at(&pool, &c.token, Transport::Http, t0() + Duration::seconds(10)).await.unwrap();
        assert_eq!(last().await.as_deref(), Some("2026-11-13T15:00:00Z"), "one update for two calls 10 s apart");
        authenticate_at(&pool, &c.token, Transport::Http, t0() + Duration::seconds(61)).await.unwrap();
        assert_eq!(last().await.as_deref(), Some("2026-11-13T15:01:01Z"));
        assert_eq!(list(&pool, &g).await.unwrap()[0].last_used_at.as_deref(), Some("2026-11-13T15:01:01Z"));
    }

    /// A draft from a connected app names it in the inbox (S307's `mcpAppName`), and still does
    /// once the connection is revoked.
    #[tokio::test]
    async fn a_draft_names_the_app_that_proposed_it() {
        let pool = open_in_memory().await.unwrap();
        let g = guardian(&pool, "sam").await;
        let c = create(&pool, &g, Transport::Http, t0()).await;
        let id = crate::drafts::create(
            &pool,
            &g.household_id,
            crate::drafts::NewDraft {
                source: crate::drafts::Source::Ai,
                feature_key: "mcp:hearth_draft_message".into(),
                plugin_id: None,
                target_type: "messages".into(),
                target_id: None,
                payload: json!({ "op": "create", "data": { "body": "Hi" } }),
                provenance: None,
                mcp_app_id: Some(c.connection.id.clone()),
            },
        )
        .await
        .unwrap();
        assert_eq!(crate::drafts::get(&pool, &g, &id).await.unwrap().mcp_app_name.as_deref(), Some("Desk app"));
        revoke_at(&pool, &g, &c.connection.id, t0()).await.unwrap();
        assert_eq!(crate::drafts::get(&pool, &g, &id).await.unwrap().mcp_app_name.as_deref(), Some("Desk app"));
    }

    /// The desktop's local endpoint runs only while a live stdio connection exists (S309).
    #[tokio::test]
    async fn stdio_household_is_found_only_for_a_live_stdio_connection() {
        let pool = open_in_memory().await.unwrap();
        let g = guardian(&pool, "sam").await;
        assert_eq!(stdio_household_at(&pool, t0()).await.unwrap(), None);
        create(&pool, &g, Transport::Http, t0()).await;
        assert_eq!(stdio_household_at(&pool, t0()).await.unwrap(), None, "an HTTP connection doesn't count");
        let c = create(&pool, &g, Transport::Stdio, t0()).await;
        assert_eq!(stdio_household_at(&pool, t0()).await.unwrap().as_deref(), Some(g.household_id.as_str()));
        let later = t0() + Duration::days(LIFETIME_DAYS);
        assert_eq!(stdio_household_at(&pool, later).await.unwrap(), None, "expired");
        revoke_at(&pool, &g, &c.connection.id, t0()).await.unwrap();
        assert_eq!(stdio_household_at(&pool, t0()).await.unwrap(), None, "revoked");
    }
}
