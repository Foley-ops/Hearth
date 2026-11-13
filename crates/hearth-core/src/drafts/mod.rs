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
}

/// Store a pending draft; returns its id.
pub async fn create(pool: &Pool, household_id: &str, d: NewDraft) -> CoreResult<String> {
    let payload = d.payload.to_string();
    if payload.len() > MAX_PAYLOAD {
        return Err(CoreError::invalid("draft", "The draft is too large"));
    }
    let id = ids::new_id();
    sqlx::query(
        "INSERT INTO ai_draft (id, household_id, feature_key, target_type, target_id, payload_json, status, created_at, source, plugin_id)
         VALUES (?, ?, ?, ?, ?, ?, 'pending', ?, ?, ?)",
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
    .execute(pool)
    .await?;
    Ok(id)
}
