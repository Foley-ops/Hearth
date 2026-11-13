//! The drafts inbox (AI_INTEGRATION §8, Plugin API v1 §6). AI features and plugins never write:
//! every change they propose is stored here as a draft and applied only when a guardian accepts it.

use serde_json::Value;

use crate::db::Pool;
use crate::{CoreError, CoreResult, ids, time};

/// The largest draft payload a plugin or feature may store.
pub const MAX_PAYLOAD: usize = 256 * 1024;

/// Where a draft came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Plugin,
    Ai,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Plugin => "plugin",
            Source::Ai => "ai",
        }
    }
}

/// A proposed change, before it is stored.
#[derive(Debug, Clone)]
pub struct NewDraft {
    pub source: Source,
    /// The AI feature key, or the plugin id for plugin drafts.
    pub feature_key: String,
    pub plugin_id: Option<String>,
    pub target_type: String,
    pub target_id: Option<String>,
    pub payload: Value,
    /// Where an AI answer came from (provider, model, prompt version, input hash).
    pub provenance: Option<crate::ai::gateway::Provenance>,
    /// The connected AI app (`mcp_connection.id`) that proposed it, for MCP draft tools.
    pub mcp_app_id: Option<String>,
}

/// Store a pending draft; returns its id.
pub async fn create(pool: &Pool, household_id: &str, d: NewDraft) -> CoreResult<String> {
    let payload = d.payload.to_string();
    if payload.len() > MAX_PAYLOAD {
        return Err(CoreError::invalid("draft", "The draft is too large"));
    }
    let id = ids::new_id();
    sqlx::query(
        "INSERT INTO ai_draft (id, household_id, feature_key, target_type, target_id, payload_json, status, created_at, source, plugin_id,
           provider_id, model, prompt_version, input_hash, mcp_app_id)
         VALUES (?, ?, ?, ?, ?, ?, 'pending', ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(household_id)
    .bind(&d.feature_key)
    .bind(&d.target_type)
    .bind(&d.target_id)
    .bind(&payload)
    .bind(time::now_iso())
    .bind(d.source.as_str())
    .bind(&d.plugin_id)
    .bind(d.provenance.as_ref().map(|p| &p.provider_id))
    .bind(d.provenance.as_ref().map(|p| &p.model))
    .bind(d.provenance.as_ref().and_then(|p| p.prompt_version.as_ref()))
    .bind(d.provenance.as_ref().map(|p| &p.input_hash))
    .bind(&d.mcp_app_id)
    .execute(pool)
    .await?;
    Ok(id)
}

/// A draft as the inbox shows it.
#[derive(Debug, Clone, serde::Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub id: String,
    pub source: String,
    pub feature_key: String,
    pub plugin_id: Option<String>,
    pub target_type: Option<String>,
    pub target_id: Option<String>,
    #[sqlx(rename = "payload_json")]
    #[serde(skip)]
    pub payload_json: String,
    #[sqlx(skip)]
    pub payload: Value,
    pub status: String,
    pub provider_id: Option<String>,
    pub model: Option<String>,
    pub prompt_version: Option<String>,
    pub created_at: String,
    pub decided_at: Option<String>,
    pub decided_by: Option<String>,
    /// The connected AI app that proposed it, and its name (none once the app is removed).
    pub mcp_app_id: Option<String>,
    #[sqlx(default)]
    pub mcp_app_name: Option<String>,
}

const COLUMNS: &str =
    "id, source, feature_key, plugin_id, target_type, target_id, payload_json, status, provider_id, model,
     prompt_version, created_at, decided_at, decided_by, mcp_app_id,
     (SELECT app_name FROM mcp_connection c
      WHERE c.id = ai_draft.mcp_app_id AND c.household_id = ai_draft.household_id) AS mcp_app_name";

fn fill(mut d: Draft) -> Draft {
    d.payload = serde_json::from_str(&d.payload_json).unwrap_or(Value::Null);
    d
}

/// The household's drafts, newest first; `status` narrows (`pending` for the inbox).
pub async fn list(pool: &Pool, actor: &crate::auth::Actor, status: Option<&str>) -> CoreResult<Vec<Draft>> {
    actor.require_guardian()?;
    let sql = format!(
        "SELECT {COLUMNS} FROM ai_draft WHERE household_id=? AND (?2 IS NULL OR status=?2) ORDER BY created_at DESC, id LIMIT 500"
    );
    let rows: Vec<Draft> =
        sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(&actor.household_id).bind(status).fetch_all(pool).await?;
    Ok(rows.into_iter().map(fill).collect())
}

pub async fn get(pool: &Pool, actor: &crate::auth::Actor, id: &str) -> CoreResult<Draft> {
    actor.require_guardian()?;
    let sql = format!("SELECT {COLUMNS} FROM ai_draft WHERE household_id=? AND id=?");
    let d: Option<Draft> =
        sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(&actor.household_id).bind(id).fetch_optional(pool).await?;
    d.map(fill).ok_or_else(|| CoreError::not_found("draft"))
}

/// Take a pending draft for applying, so two accepts never apply it twice. `edited` marks a draft
/// the guardian changed before accepting. Returns the draft as it was.
pub async fn claim(pool: &Pool, actor: &crate::auth::Actor, id: &str, edited: bool) -> CoreResult<Draft> {
    let d = get(pool, actor, id).await?;
    let status = if edited { "edited" } else { "accepted" };
    let n = sqlx::query(
        "UPDATE ai_draft SET status=?, decided_at=?, decided_by=? WHERE household_id=? AND id=? AND status='pending'",
    )
    .bind(status)
    .bind(time::now_iso())
    .bind(&actor.user_id)
    .bind(&actor.household_id)
    .bind(id)
    .execute(pool)
    .await?
    .rows_affected();
    if n == 0 {
        return Err(CoreError::Conflict("This draft was already decided".into()));
    }
    Ok(d)
}

/// Put a claimed draft back in the inbox (applying it failed).
pub async fn release(pool: &Pool, actor: &crate::auth::Actor, id: &str) -> CoreResult<()> {
    sqlx::query("UPDATE ai_draft SET status='pending', decided_at=NULL, decided_by=NULL WHERE household_id=? AND id=?")
        .bind(&actor.household_id)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Discard a pending draft. Nothing is applied; the row stays for the AI log.
pub async fn discard(pool: &Pool, actor: &crate::auth::Actor, id: &str) -> CoreResult<Draft> {
    actor.require_guardian()?;
    let n = sqlx::query(
        "UPDATE ai_draft SET status='discarded', decided_at=?, decided_by=? WHERE household_id=? AND id=? AND status='pending'",
    )
    .bind(time::now_iso())
    .bind(&actor.user_id)
    .bind(&actor.household_id)
    .bind(id)
    .execute(pool)
    .await?
    .rows_affected();
    if n == 0 {
        get(pool, actor, id).await?;
        return Err(CoreError::Conflict("This draft was already decided".into()));
    }
    crate::audit::record(pool, Some(actor), "draft.discard", id, serde_json::json!({})).await?;
    get(pool, actor, id).await
}
