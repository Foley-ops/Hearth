//! SQLite pool and migrations.

pub mod dialect;
pub mod postgres;

use std::path::Path;
use std::str::FromStr;

use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};

use crate::{CoreError, CoreResult};

pub type Pool = SqlitePool;

impl From<sqlx::Error> for CoreError {
    fn from(e: sqlx::Error) -> Self {
        match &e {
            sqlx::Error::RowNotFound => CoreError::NotFound("row".into()),
            sqlx::Error::Database(db) if db.is_unique_violation() => CoreError::Conflict(db.message().to_string()),
            sqlx::Error::Database(db) if db.is_foreign_key_violation() || db.is_check_violation() => {
                CoreError::invalid("record", db.message().to_string())
            }
            _ => CoreError::Internal(e.to_string()),
        }
    }
}

static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

async fn migrate(pool: &Pool) -> CoreResult<()> {
    MIGRATOR.run(pool).await.map_err(|e| CoreError::Internal(format!("migration failed: {e}")))?;
    crate::templates::ensure_builtin(pool).await?;
    crate::compliance::packs::ensure_builtin(pool).await?;
    crate::library::ensure_builtin(pool).await
}

/// Open (creating if needed) `<data_dir>/hearth.db` with WAL and foreign keys, then migrate.
pub async fn open(data_dir: &Path) -> CoreResult<Pool> {
    std::fs::create_dir_all(data_dir).map_err(CoreError::internal)?;
    let opts = SqliteConnectOptions::new()
        .filename(data_dir.join("hearth.db"))
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .foreign_keys(true)
        .busy_timeout(std::time::Duration::from_secs(5));
    let pool = SqlitePoolOptions::new().max_connections(8).connect_with(opts).await?;
    migrate(&pool).await?;
    Ok(pool)
}

/// A migrated in-memory database for tests (single connection so every query sees it).
pub async fn open_in_memory() -> CoreResult<Pool> {
    let opts = SqliteConnectOptions::from_str("sqlite::memory:").map_err(CoreError::internal)?.foreign_keys(true);
    let pool =
        SqlitePoolOptions::new().max_connections(1).idle_timeout(None).max_lifetime(None).connect_with(opts).await?;
    migrate(&pool).await?;
    Ok(pool)
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn in_memory_has_foreign_keys() {
        let pool = super::open_in_memory().await.unwrap();
        let fk: i64 = sqlx::query_scalar("PRAGMA foreign_keys").fetch_one(&pool).await.unwrap();
        assert_eq!(fk, 1);
    }

    #[tokio::test]
    async fn file_db_uses_wal() {
        let dir = std::env::temp_dir().join(format!("hearth-db-{}", crate::ids::new_id()));
        let pool = super::open(&dir).await.unwrap();
        let mode: String = sqlx::query_scalar("PRAGMA journal_mode").fetch_one(&pool).await.unwrap();
        assert_eq!(mode.to_lowercase(), "wal");
        pool.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod migration_tests;

#[cfg(feature = "sqlcipher")]
compile_error!(
    "The `sqlcipher` feature is deferred (docs/DEFERRED.md): SQLCipher needs OpenSSL built for each target, and a \
     database keyed by the guardian password cannot open before sign-in. Build without it."
);
