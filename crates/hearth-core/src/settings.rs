//! Key/value settings stored in the household database (JSON values).

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::db::Pool;
use crate::{CoreError, CoreResult};

pub async fn get_value(pool: &Pool, key: &str) -> CoreResult<Option<Value>> {
    let raw: Option<String> =
        sqlx::query_scalar("SELECT value FROM setting WHERE key=?").bind(key).fetch_optional(pool).await?;
    raw.map(|r| serde_json::from_str(&r).map_err(CoreError::internal)).transpose()
}

pub async fn get<T: DeserializeOwned>(pool: &Pool, key: &str) -> CoreResult<Option<T>> {
    get_value(pool, key).await?.map(|v| serde_json::from_value(v).map_err(CoreError::internal)).transpose()
}

pub async fn set<T: Serialize>(pool: &Pool, key: &str, value: &T) -> CoreResult<()> {
    let text = serde_json::to_string(value).map_err(CoreError::internal)?;
    sqlx::query("INSERT INTO setting (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value=excluded.value")
        .bind(key)
        .bind(text)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn all(pool: &Pool) -> CoreResult<serde_json::Map<String, Value>> {
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT key, value FROM setting ORDER BY key").fetch_all(pool).await?;
    Ok(rows.into_iter().filter_map(|(k, v)| serde_json::from_str(&v).ok().map(|v| (k, v))).collect())
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn set_get_overwrite() {
        let pool = crate::db::open_in_memory().await.unwrap();
        assert_eq!(super::get::<u16>(&pool, "port").await.unwrap(), None);
        super::set(&pool, "port", &8737u16).await.unwrap();
        super::set(&pool, "port", &9000u16).await.unwrap();
        assert_eq!(super::get::<u16>(&pool, "port").await.unwrap(), Some(9000));
        assert_eq!(super::all(&pool).await.unwrap().len(), 1);
    }
}
