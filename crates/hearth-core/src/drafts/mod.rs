//! The drafts inbox (AI_INTEGRATION §8, Plugin API v1 §6). AI features and plugins never write:
//! every change they propose is stored here as a draft and applied only when a guardian accepts it.

use serde_json::Value;

use crate::db::Pool;
use crate::{CoreError, CoreResult, ids, time};

pub mod print;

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
    let ids = create_all(pool, household_id, vec![d]).await?;
    ids.into_iter().next().ok_or_else(|| CoreError::Internal("no draft stored".into()))
}

/// Store several pending drafts in one transaction: every size is checked first, then all are
/// stored or none (a set of drafts from one AI answer is never stored in part). Returns their ids,
/// in order.
pub async fn create_all(pool: &Pool, household_id: &str, list: Vec<NewDraft>) -> CoreResult<Vec<String>> {
    let payloads: Vec<String> = list.iter().map(|d| d.payload.to_string()).collect();
    if payloads.iter().any(|p| p.len() > MAX_PAYLOAD) {
        return Err(CoreError::invalid("draft", "The draft is too large"));
    }
    let now = time::now_iso();
    let mut tx = pool.begin().await?;
    let mut out = Vec::with_capacity(list.len());
    for (d, payload) in list.into_iter().zip(payloads) {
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
        .bind(&now)
        .bind(d.source.as_str())
        .bind(&d.plugin_id)
        .bind(d.provenance.as_ref().map(|p| &p.provider_id))
        .bind(d.provenance.as_ref().map(|p| &p.model))
        .bind(d.provenance.as_ref().and_then(|p| p.prompt_version.as_ref()))
        .bind(d.provenance.as_ref().map(|p| &p.input_hash))
        .bind(&d.mcp_app_id)
        .execute(&mut *tx)
        .await?;
        out.push(id);
    }
    tx.commit().await?;
    Ok(out)
}

/// Remove drafts that are still pending, of this household, in one transaction; returns how many
/// went. A plugin run an AI app started that fails takes back the drafts it stored, so the call
/// stores all of its drafts or none (ADR-106, ADR-172). Drafts already decided are kept.
pub async fn withdraw_pending(pool: &Pool, household_id: &str, ids: &[String]) -> CoreResult<u64> {
    if ids.is_empty() {
        return Ok(0);
    }
    let mut tx = pool.begin().await?;
    let mut n = 0;
    for id in ids {
        n += sqlx::query("DELETE FROM ai_draft WHERE id=? AND household_id=? AND status='pending'")
            .bind(id)
            .bind(household_id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
    }
    tx.commit().await?;
    Ok(n)
}

/// A pending draft stored from one AI answer: (id, target type, target id, payload).
pub type StoredDraft = (String, Option<String>, Option<String>, Value);

/// The pending drafts a feature stored from the answer with this input hash, oldest first. AI
/// features use it so a repeated request answered from the cache returns the drafts already
/// waiting instead of storing copies. By household, not actor: co-teachers run adult features.
pub async fn pending_by_hash(
    pool: &Pool,
    household_id: &str,
    feature_key: &str,
    input_hash: &str,
) -> CoreResult<Vec<StoredDraft>> {
    let rows: Vec<(String, Option<String>, Option<String>, String)> = sqlx::query_as(
        "SELECT id, target_type, target_id, payload_json FROM ai_draft
         WHERE household_id=? AND feature_key=? AND input_hash=? AND status='pending' ORDER BY created_at, rowid",
    )
    .bind(household_id)
    .bind(feature_key)
    .bind(input_hash)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|(id, t, tid, p)| (id, t, tid, serde_json::from_str(&p).unwrap_or(Value::Null))).collect())
}

/// The payloads of every draft about one record (`target_type`, `target_id`), whatever its status
/// and whoever proposed it (an AI feature or a connected AI app), oldest first. The overnight term
/// comments use it so a student who already has comments for a term, asked for on demand or
/// drafted before, never gets a second set (ADR-173). By household, not actor.
pub async fn payloads_about(
    pool: &Pool,
    household_id: &str,
    target_type: &str,
    target_id: &str,
) -> CoreResult<Vec<Value>> {
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT payload_json FROM ai_draft WHERE household_id=? AND target_type=? AND target_id=?
         ORDER BY created_at, rowid",
    )
    .bind(household_id)
    .bind(target_type)
    .bind(target_id)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|p| serde_json::from_str(&p).unwrap_or(Value::Null)).collect())
}

/// One decided draft of an AI feature's earlier run: (input hash, status, `payload.meta`).
pub type DecidedRun = (String, String, Value);

/// The decided (accepted, edited or discarded) drafts a feature stored about one record
/// (`target_id`), oldest first, with the input hash of the run each came from. Materials features
/// count the runs a guardian discarded, so asking again after a discard gets new material instead
/// of the cached answer. By household, not actor: co-teachers run adult features. Any filtering on
/// `meta` happens in Rust, so the SQL stays portable.
pub async fn decided_runs(
    pool: &Pool,
    household_id: &str,
    feature_key: &str,
    target_id: &str,
) -> CoreResult<Vec<DecidedRun>> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT input_hash, status, payload_json FROM ai_draft
         WHERE household_id=? AND feature_key=? AND target_id=? AND status<>'pending' AND input_hash IS NOT NULL
         ORDER BY created_at, rowid",
    )
    .bind(household_id)
    .bind(feature_key)
    .bind(target_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(hash, status, p)| {
            let meta = serde_json::from_str::<Value>(&p).ok().map(|v| v["meta"].clone()).unwrap_or(Value::Null);
            (hash, status, meta)
        })
        .collect())
}

/// Keep the guardian's edit of a draft they accepted edited: `payload.data` becomes `data`, so an
/// edited document's text is what stays (and is exported). Only for a draft already marked
/// `edited`; the rest of the payload is unchanged.
pub async fn keep_edit(pool: &Pool, actor: &crate::auth::Actor, id: &str, data: &Value) -> CoreResult<()> {
    let d = get(pool, actor, id).await?;
    let mut payload = d.payload;
    match payload.as_object_mut() {
        Some(m) => {
            m.insert("data".into(), data.clone());
        }
        None => payload = serde_json::json!({ "data": data }),
    }
    let text = payload.to_string();
    if text.len() > MAX_PAYLOAD {
        return Err(CoreError::invalid("draft", "The draft is too large"));
    }
    sqlx::query("UPDATE ai_draft SET payload_json=? WHERE household_id=? AND id=? AND status='edited'")
        .bind(&text)
        .bind(&actor.household_id)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::ai::gateway::Provenance;

    fn draft(target: &str, hash: &str, meta: Value) -> NewDraft {
        NewDraft {
            source: Source::Ai,
            feature_key: "practice_set".into(),
            plugin_id: None,
            target_type: "documents".into(),
            target_id: Some(target.into()),
            payload: json!({ "op": "create", "data": {}, "meta": meta }),
            provenance: Some(Provenance {
                provider_id: "p".into(),
                model: "m".into(),
                prompt_version: Some("practice_set@1".into()),
                input_hash: hash.into(),
                at: "2026-11-13T00:00:00Z".into(),
                warnings: vec![],
            }),
            mcp_app_id: None,
        }
    }

    /// Only decided drafts about that record, of that feature and household, with their run's hash
    /// and meta; pending ones are left out.
    #[tokio::test]
    async fn decided_runs_lists_only_decided_drafts_about_the_record() {
        let pool = crate::db::open_in_memory().await.unwrap();
        let (h, actor) = crate::testutil::guardian(&pool).await;
        let (other, _) = crate::testutil::guardian(&pool).await;
        let ids = create_all(
            &pool,
            &h.id,
            vec![
                draft("n1", "h1", json!({ "chapter": "1" })),
                draft("n1", "h2", json!({})),
                draft("n1", "h3", json!({})),
                draft("n2", "h4", json!({})),
            ],
        )
        .await
        .unwrap();
        create(&pool, &other.id, draft("n1", "h5", json!({}))).await.unwrap();
        discard(&pool, &actor, &ids[0]).await.unwrap();
        claim(&pool, &actor, &ids[1], false).await.unwrap();
        discard(&pool, &actor, &ids[3]).await.unwrap();

        let runs = decided_runs(&pool, &h.id, "practice_set", "n1").await.unwrap();
        assert_eq!(
            runs,
            vec![
                ("h1".to_string(), "discarded".to_string(), json!({ "chapter": "1" })),
                ("h2".to_string(), "accepted".to_string(), json!({})),
            ]
        );
        assert!(decided_runs(&pool, &h.id, "spaced_review", "n1").await.unwrap().is_empty());
        assert!(decided_runs(&pool, &other.id, "practice_set", "n1").await.unwrap().is_empty());
    }
}
