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

/// The most a signed-in (OAuth) app is given, whatever its token says (D16): the admin tool needs
/// the guardian's "I understand" in Hearth, which sign-in at an authorization server can't give.
pub const OAUTH_MAX_SCOPE: Scope = Scope::Draft;

/// How far ahead of Hearth's clock the authorization server's may run when a revocation is
/// checked: a token whose `iat` is up to this long after the revocation still counts as issued
/// before it. The same 30 s that JWT time claims are allowed.
pub const REVOCATION_LEEWAY_SECS: i64 = 30;

/// A signed-in app's access, as the authorization server vouched for it by introspection (S311,
/// ADR-110). Only Hearth-side checks remain.
#[derive(Debug, Clone)]
pub struct OAuthGrant {
    /// The Hearth login the token was issued to.
    pub login: String,
    /// The app's OAuth client id.
    pub client_id: String,
    /// What the connected-apps screen calls the app.
    pub app_name: String,
    /// The highest `hearth:*` scope the token carries.
    pub scope: Scope,
    /// When the token was issued (`iat`), if the authorization server said.
    pub issued_at: Option<UtcTime>,
}

/// Why a signed-in app with a valid token is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OAuthRefusal {
    /// The login is not a guardian: a student, a co-teacher, or no Hearth user at all. `user` is
    /// `(household id, user id)` when the login is a Hearth user, so the refusal can be logged for
    /// that household's guardians to see.
    NotGuardian { user: Option<(String, String)> },
    /// The guardian revoked this app, and the token was issued no later than that, allowing
    /// [`REVOCATION_LEEWAY_SECS`] of clock difference (or doesn't say when it was issued). `id` is the revoked connection, so the refusal can be logged.
    Revoked { household_id: String, id: String },
    /// The database could not be read.
    Internal(String),
}

/// Authorize a signed-in app at `now`, on every request (nothing here is cached): the login must
/// be a guardian's, the guardian must not have revoked this app since the token was issued, and the
/// app gets one connection row per `(household, guardian, client id)`, created on first use, so it
/// shows in the connected-apps screen and the AI log like any other. The scope is the token's,
/// capped at [`OAUTH_MAX_SCOPE`]. A token broader than the row raises the row to match (audited
/// `mcp.connection.scope`): it is the guardian's newer consent at the authorization server, such as
/// a step-up after a 403 `insufficient_scope` (ADR-163).
pub async fn authorize_oauth_at(pool: &Pool, g: &OAuthGrant, now: UtcTime) -> Result<Caller, OAuthRefusal> {
    let internal = |e: CoreError| OAuthRefusal::Internal(e.to_string());
    let login = g.login.trim().to_lowercase();
    if login.is_empty() {
        return Err(OAuthRefusal::NotGuardian { user: None });
    }
    let user: Option<users::User> = sqlx::query_as("SELECT * FROM app_user WHERE login=? AND role='guardian'")
        .bind(&login)
        .fetch_optional(pool)
        .await
        .map_err(|e| internal(e.into()))?;
    let Some(actor) = user.and_then(|u| u.actor().ok()).filter(|a| a.role == Role::Guardian) else {
        // A student's or co-teacher's sign-in: name them so the guardians see the attempt.
        let other: Option<(String, String)> = sqlx::query_as("SELECT household_id, id FROM app_user WHERE login=?")
            .bind(&login)
            .fetch_optional(pool)
            .await
            .map_err(|e| internal(e.into()))?;
        return Err(OAuthRefusal::NotGuardian { user: other });
    };

    // The latest revocation of this app by this guardian blocks every token issued up to then, and
    // in the [`REVOCATION_LEEWAY_SECS`] after it, so an authorization server whose clock runs ahead
    // can't date a token issued before the revocation as after it (fail closed).
    let revoked: Option<(String, String)> = sqlx::query_as(
        "SELECT id, revoked_at FROM mcp_connection
         WHERE household_id=? AND created_by=? AND oauth_client_id=? AND transport='oauth' AND revoked_at IS NOT NULL
         ORDER BY revoked_at DESC, id DESC LIMIT 1",
    )
    .bind(&actor.household_id)
    .bind(&actor.user_id)
    .bind(&g.client_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| internal(e.into()))?;
    if let Some((id, at)) = revoked {
        // No `iat`, or an unreadable revocation time: fail closed (Critique C10).
        let blocked = match (g.issued_at, parse_iso(&at)) {
            (Some(iat), Ok(at)) => iat <= at + Duration::seconds(REVOCATION_LEEWAY_SECS),
            _ => true,
        };
        if blocked {
            return Err(OAuthRefusal::Revoked { household_id: actor.household_id, id });
        }
    }

    let granted = g.scope.min(OAUTH_MAX_SCOPE);
    let mut usable = usable_oauth_row(pool, &actor, &g.client_id, now).await.map_err(internal)?;
    if usable.is_none() {
        let id = ids::new_id();
        let app_name: String = match g.app_name.trim() {
            "" => g.client_id.trim().chars().take(MAX_APP_NAME).collect(),
            name => name.chars().take(MAX_APP_NAME).collect(),
        };
        let at = format_iso(now);
        // One statement, so two first requests at the same moment still make one row.
        let made = sqlx::query(
            "INSERT INTO mcp_connection (id, household_id, created_by, app_name, scope, transport, token_hash,
               oauth_client_id, created_at, expires_at, last_used_at)
             SELECT ?1, ?2, ?3, ?4, ?5, 'oauth', NULL, ?6, ?7, ?8, ?7
             WHERE NOT EXISTS (SELECT 1 FROM mcp_connection
               WHERE household_id=?2 AND created_by=?3 AND oauth_client_id=?6 AND transport='oauth'
                 AND revoked_at IS NULL AND expires_at > ?7)",
        )
        .bind(&id)
        .bind(&actor.household_id)
        .bind(&actor.user_id)
        .bind(&app_name)
        .bind(granted.as_str())
        .bind(&g.client_id)
        .bind(&at)
        .bind(format_iso(now + Duration::days(LIFETIME_DAYS)))
        .execute(pool)
        .await
        .map_err(|e| internal(e.into()))?
        .rows_affected();
        if made == 1 {
            audit::record(
                pool,
                Some(&actor),
                "mcp.connection.create",
                &id,
                json!({ "appName": app_name, "scope": granted.as_str(), "transport": "oauth" }),
            )
            .await
            .map_err(internal)?;
            return Ok(Caller { connection_id: id, app_name, scope: granted, transport: Transport::Oauth, actor });
        }
        // Another request made the row in the meantime: use it.
        usable = usable_oauth_row(pool, &actor, &g.client_id, now).await.map_err(internal)?;
    }
    let Some((id, app_name, scope)) = usable else {
        return Err(OAuthRefusal::Internal("the sign-in connection could not be made".into()));
    };
    let mut row_scope = Scope::parse(&scope).ok_or_else(|| OAuthRefusal::Internal(format!("bad scope {scope}")))?;
    if granted > row_scope {
        // Only the request that changes the row writes the audit entry.
        let raised = sqlx::query("UPDATE mcp_connection SET scope=?1 WHERE id=?2 AND scope=?3")
            .bind(granted.as_str())
            .bind(&id)
            .bind(row_scope.as_str())
            .execute(pool)
            .await
            .map_err(|e| internal(e.into()))?
            .rows_affected();
        if raised == 1 {
            let detail = json!({ "from": row_scope.as_str(), "to": granted.as_str(), "transport": "oauth" });
            audit::record(pool, Some(&actor), "mcp.connection.scope", &id, detail).await.map_err(internal)?;
        }
        row_scope = granted;
    }
    sqlx::query(
        "UPDATE mcp_connection SET last_used_at=?1 WHERE id=?2 AND (last_used_at IS NULL OR last_used_at < ?3)",
    )
    .bind(format_iso(now))
    .bind(&id)
    .bind(format_iso(now - Duration::seconds(TOUCH_EVERY_SECS)))
    .execute(pool)
    .await
    .map_err(|e| internal(e.into()))?;
    Ok(Caller { connection_id: id, app_name, scope: granted.min(row_scope), transport: Transport::Oauth, actor })
}

/// The guardian's unrevoked, unexpired sign-in connection for `client_id` at `now`, newest first:
/// `(id, app_name, scope)`.
async fn usable_oauth_row(
    pool: &Pool,
    actor: &Actor,
    client_id: &str,
    now: UtcTime,
) -> CoreResult<Option<(String, String, String)>> {
    Ok(sqlx::query_as(
        "SELECT id, app_name, scope FROM mcp_connection
         WHERE household_id=? AND created_by=? AND oauth_client_id=? AND transport='oauth'
           AND revoked_at IS NULL AND expires_at > ?
         ORDER BY created_at DESC, id DESC LIMIT 1",
    )
    .bind(&actor.household_id)
    .bind(&actor.user_id)
    .bind(client_id)
    .bind(format_iso(now))
    .fetch_optional(pool)
    .await?)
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

    fn grant(login: &str, scope: Scope, issued_at: Option<UtcTime>) -> OAuthGrant {
        OAuthGrant {
            login: login.into(),
            client_id: "https://claude.example/app".into(),
            app_name: "claude.example".into(),
            scope,
            issued_at,
        }
    }

    async fn oauth_rows(pool: &Pool) -> Vec<(String, String, Option<String>, Option<String>, Option<String>)> {
        sqlx::query_as(
            "SELECT id, scope, token_hash, oauth_client_id, revoked_at FROM mcp_connection
             WHERE transport='oauth' ORDER BY created_at, id",
        )
        .fetch_all(pool)
        .await
        .unwrap()
    }

    /// A broader token raises the app's row (a step-up consent, ADR-163), once and audited; a
    /// narrower one leaves the row as it is and the request gets only the token's scope.
    #[tokio::test]
    async fn oauth_a_broader_token_raises_the_row() {
        let pool = open_in_memory().await.unwrap();
        guardian(&pool, "sam").await;
        let c = authorize_oauth_at(&pool, &grant("sam", Scope::Read, Some(t0())), t0()).await.unwrap();
        assert_eq!(c.scope, Scope::Read);
        assert_eq!(oauth_rows(&pool).await[0].1, "read");
        let up = authorize_oauth_at(&pool, &grant("sam", Scope::Admin, Some(t0())), t0()).await.unwrap();
        assert_eq!((up.connection_id.as_str(), up.scope), (c.connection_id.as_str(), Scope::Draft), "capped at draft");
        assert_eq!(oauth_rows(&pool).await[0].1, "draft");
        let down = authorize_oauth_at(&pool, &grant("sam", Scope::Read, Some(t0())), t0()).await.unwrap();
        assert_eq!(down.scope, Scope::Read, "never more than the token says");
        authorize_oauth_at(&pool, &grant("sam", Scope::Draft, Some(t0())), t0()).await.unwrap();
        assert_eq!(oauth_rows(&pool).await.len(), 1);
        let audit: Vec<(String, String)> =
            sqlx::query_as("SELECT target, detail_json FROM audit_log WHERE action='mcp.connection.scope'")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(audit.len(), 1, "{audit:?}");
        assert_eq!(audit[0].0, c.connection_id);
        let detail: serde_json::Value = serde_json::from_str(&audit[0].1).unwrap();
        assert_eq!(detail, json!({ "from": "read", "to": "draft", "transport": "oauth" }));
    }

    /// A signed-in guardian's app gets one connection row, reused on every request; the scope is
    /// capped at draft.
    #[tokio::test]
    async fn oauth_creates_one_connection_per_guardian_and_app() {
        let pool = open_in_memory().await.unwrap();
        let g = guardian(&pool, "sam").await;
        let c = authorize_oauth_at(&pool, &grant(" Sam ", Scope::Admin, Some(t0())), t0()).await.unwrap();
        assert_eq!(c.actor, g, "the app acts as the signed-in guardian (logins are matched like sign-in)");
        assert_eq!((c.transport, c.scope, c.app_name.as_str()), (Transport::Oauth, Scope::Draft, "claude.example"));
        let rows = oauth_rows(&pool).await;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].1, "draft", "admin is capped at draft");
        assert_eq!((rows[0].2.as_deref(), rows[0].3.as_deref()), (None, Some("https://claude.example/app")));
        let again = authorize_oauth_at(&pool, &grant("sam", Scope::Read, Some(t0())), t0()).await.unwrap();
        assert_eq!(again.connection_id, c.connection_id, "the same row");
        assert_eq!(again.scope, Scope::Read, "never more than the token says");
        assert_eq!(oauth_rows(&pool).await.len(), 1);
        // It is listed and revocable like any other connection.
        let listed = list(&pool, &g).await.unwrap();
        assert_eq!(
            (listed[0].transport.as_str(), listed[0].last_used_at.as_deref()),
            ("oauth", Some("2026-11-13T15:00:00Z"))
        );
        // Another app of the same guardian is another row; an expired row is replaced.
        let other =
            OAuthGrant { client_id: "other-app".into(), app_name: String::new(), ..grant("sam", Scope::Read, None) };
        let o = authorize_oauth_at(&pool, &other, t0()).await.unwrap();
        assert_eq!(o.app_name, "other-app", "the client id names an app with no name");
        let later = t0() + Duration::days(LIFETIME_DAYS);
        let renewed = authorize_oauth_at(&pool, &grant("sam", Scope::Draft, Some(later)), later).await.unwrap();
        assert_ne!(renewed.connection_id, c.connection_id);
        assert_eq!(oauth_rows(&pool).await.len(), 3);
    }

    /// First requests that arrive together still make one row (and one audit entry).
    #[tokio::test]
    async fn oauth_first_requests_at_once_make_one_connection() {
        let pool = open_in_memory().await.unwrap();
        guardian(&pool, "sam").await;
        let gr = grant("sam", Scope::Draft, Some(t0()));
        let (a, b, c) = tokio::join!(
            authorize_oauth_at(&pool, &gr, t0()),
            authorize_oauth_at(&pool, &gr, t0()),
            authorize_oauth_at(&pool, &gr, t0())
        );
        let ids = [a.unwrap().connection_id, b.unwrap().connection_id, c.unwrap().connection_id];
        assert!(ids.iter().all(|id| *id == ids[0]), "{ids:?}");
        assert_eq!(oauth_rows(&pool).await.len(), 1);
        let audit: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM audit_log WHERE action='mcp.connection.create'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(audit, 1);
    }

    #[tokio::test]
    async fn oauth_needs_a_guardian_login() {
        let pool = open_in_memory().await.unwrap();
        let g = guardian(&pool, "sam").await;
        let eli = students::create(
            &pool,
            &g,
            NewStudent { display_name: "Eli".into(), birthdate: "2015-09-01".into(), ..Default::default() },
        )
        .await
        .unwrap();
        users::set_student_pin(&pool, &g, &eli.id, "1234").await.unwrap();
        let student = users::student_user(&pool, &eli.id).await.unwrap().unwrap();
        sqlx::query("UPDATE app_user SET login='eli' WHERE id=?").bind(&student.id).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO app_user (id,household_id,role,display_name,login,created_at,updated_at) VALUES ('co',?,'coteacher','Co','co','x','x')")
            .bind(&g.household_id)
            .execute(&pool)
            .await
            .unwrap();
        let h = &g.household_id;
        for (login, user) in [
            ("eli", Some((h.clone(), student.id.clone()))),
            ("co", Some((h.clone(), "co".to_string()))),
            ("nobody", None),
            ("", None),
            ("  ", None),
        ] {
            let r = authorize_oauth_at(&pool, &grant(login, Scope::Read, Some(t0())), t0()).await;
            assert_eq!(r.unwrap_err(), OAuthRefusal::NotGuardian { user }, "{login:?}");
        }
        assert!(oauth_rows(&pool).await.is_empty(), "no row for a refused login");
    }

    /// Revoking blocks every token issued up to the revocation, or up to 30 s after it by the
    /// token's own clock (an authorization server's clock may run ahead of Hearth's), and any token
    /// that doesn't say when it was issued; a token issued later is a new consent and gets a new
    /// row.
    #[tokio::test]
    async fn oauth_revocation_sticks_until_a_newer_token() {
        let pool = open_in_memory().await.unwrap();
        let g = guardian(&pool, "sam").await;
        let c = authorize_oauth_at(&pool, &grant("sam", Scope::Draft, Some(t0())), t0()).await.unwrap();
        let revoked_at = t0() + Duration::minutes(5);
        revoke_at(&pool, &g, &c.connection_id, revoked_at).await.unwrap();
        let blocked = OAuthRefusal::Revoked { household_id: g.household_id.clone(), id: c.connection_id.clone() };
        let skewed = revoked_at + Duration::seconds(REVOCATION_LEEWAY_SECS);
        for iat in [Some(t0()), Some(revoked_at), Some(revoked_at + Duration::seconds(20)), Some(skewed), None] {
            let r =
                authorize_oauth_at(&pool, &grant("sam", Scope::Draft, iat), revoked_at + Duration::minutes(1)).await;
            assert_eq!(r.unwrap_err(), blocked, "{iat:?}");
        }
        let fresh = Some(skewed + Duration::seconds(1));
        let n = authorize_oauth_at(&pool, &grant("sam", Scope::Draft, fresh), revoked_at + Duration::minutes(1))
            .await
            .unwrap();
        assert_ne!(n.connection_id, c.connection_id);
        // The old token stays blocked even now that a newer row exists.
        let r =
            authorize_oauth_at(&pool, &grant("sam", Scope::Draft, Some(t0())), revoked_at + Duration::minutes(2)).await;
        assert_eq!(r.unwrap_err(), blocked);
        assert_eq!(oauth_rows(&pool).await.len(), 2);
        let audit: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM audit_log WHERE action='mcp.connection.create'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(audit, 2, "each sign-in connection is in the audit log");
    }
}
