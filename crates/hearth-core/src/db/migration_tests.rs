//! One test per migration: it applies on a fresh database and its tables exist.

use super::open_in_memory;

async fn assert_tables(names: &[&str]) -> super::Pool {
    let pool = open_in_memory().await.unwrap();
    for name in names {
        let n: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?")
                .bind(name)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(n, 1, "table {name} missing");
    }
    pool
}

#[tokio::test]
async fn m0001_core() {
    assert_tables(&["household", "setting", "audit_log"]).await;
}
