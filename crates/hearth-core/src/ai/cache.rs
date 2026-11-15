//! Answers by input hash (AI_INTEGRATION §4.4 "Caching"): asking the same thing again costs
//! nothing. The hash covers everything sent, masked, with the feature, prompt version, provider (and
//! its address, ADR-164) and model, so a changed prompt, model or provider address never reuses an
//! old answer. Answers are kept masked and per household (ADR-084); only cacheable features (never
//! D2 or student features) use it, and only after the policy allowed the call, so a feature turned
//! off is never answered from the cache.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::gateway::Provenance;
use crate::db::Pool;
use crate::{CoreError, CoreResult, time};

/// The most answers kept per household; the oldest go first.
pub const MAX_PER_HOUSEHOLD: i64 = 5000;

/// A kept answer, still masked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cached {
    pub masked_output: Value,
    pub provenance: Provenance,
}

pub async fn get(pool: &Pool, household_id: &str, hash: &str) -> CoreResult<Option<Cached>> {
    let row: Option<String> =
        sqlx::query_scalar("SELECT output_json FROM ai_cache WHERE household_id=? AND input_hash=?")
            .bind(household_id)
            .bind(hash)
            .fetch_optional(pool)
            .await?;
    Ok(row.and_then(|r| serde_json::from_str(&r).ok()))
}

pub async fn put(pool: &Pool, household_id: &str, feature_key: &str, hash: &str, c: &Cached) -> CoreResult<()> {
    put_capped(pool, household_id, feature_key, hash, c, MAX_PER_HOUSEHOLD).await
}

/// Forget a kept answer, so asking again makes a real model call (an AI feature does this when
/// the answer could not become drafts, or only came back as plain text).
pub async fn forget(pool: &Pool, household_id: &str, hash: &str) -> CoreResult<()> {
    sqlx::query("DELETE FROM ai_cache WHERE household_id=? AND input_hash=?")
        .bind(household_id)
        .bind(hash)
        .execute(pool)
        .await?;
    Ok(())
}

pub(in crate::ai) async fn put_capped(
    pool: &Pool,
    household_id: &str,
    feature_key: &str,
    hash: &str,
    c: &Cached,
    cap: i64,
) -> CoreResult<()> {
    sqlx::query(
        "INSERT INTO ai_cache (input_hash, household_id, feature_key, output_json, created_at) VALUES (?,?,?,?,?)
         ON CONFLICT (household_id, input_hash) DO UPDATE SET output_json=excluded.output_json, created_at=excluded.created_at",
    )
    .bind(hash)
    .bind(household_id)
    .bind(feature_key)
    .bind(serde_json::to_string(c).map_err(CoreError::internal)?)
    .bind(time::now_iso())
    .execute(pool)
    .await?;
    sqlx::query(
        "DELETE FROM ai_cache WHERE household_id=?1 AND rowid NOT IN
           (SELECT rowid FROM ai_cache WHERE household_id=?1 ORDER BY created_at DESC, rowid DESC LIMIT ?2)",
    )
    .bind(household_id)
    .bind(cap)
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    fn cached(n: i64) -> Cached {
        Cached {
            masked_output: json!({ "n": n }),
            provenance: Provenance {
                provider_id: "p".into(),
                model: "m".into(),
                prompt_version: None,
                input_hash: "h".into(),
                at: "2026-11-13T00:00:00Z".into(),
                warnings: vec![],
            },
        }
    }

    #[tokio::test]
    async fn cache_scoped_to_household_and_pruned_at_cap() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let h = &w.actor.household_id;
        put(&pool, h, "rubric", "abc", &cached(1)).await.unwrap();
        assert_eq!(get(&pool, h, "abc").await.unwrap(), Some(cached(1)));
        assert_eq!(get(&pool, "another-household", "abc").await.unwrap(), None);
        for n in 0..5 {
            put_capped(&pool, h, "rubric", &format!("k{n}"), &cached(n), 3).await.unwrap();
        }
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_cache").fetch_one(&pool).await.unwrap();
        assert_eq!(n, 3);
        assert!(get(&pool, h, "k4").await.unwrap().is_some(), "the newest are kept");
        assert!(get(&pool, h, "abc").await.unwrap().is_none(), "the oldest went first");
    }

    #[tokio::test]
    async fn forget_removes_only_that_households_answer() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let h = &w.actor.household_id;
        put(&pool, h, "rubric", "abc", &cached(1)).await.unwrap();
        put(&pool, h, "rubric", "def", &cached(2)).await.unwrap();
        forget(&pool, "another-household", "abc").await.unwrap();
        assert!(get(&pool, h, "abc").await.unwrap().is_some(), "another household's forget changes nothing");
        forget(&pool, h, "abc").await.unwrap();
        assert!(get(&pool, h, "abc").await.unwrap().is_none());
        assert!(get(&pool, h, "def").await.unwrap().is_some());
    }
}
