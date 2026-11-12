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
const NOW: &str = "2026-11-12T00:00:00Z";

async fn household(pool: &super::Pool) {
    sqlx::query("INSERT INTO household (id,name,jurisdiction_id,timezone,created_at,updated_at) VALUES ('h','H','US-TX','America/Chicago',?,?)")
        .bind(NOW).bind(NOW).execute(pool).await.unwrap();
}

#[tokio::test]
async fn m0002_people() {
    let pool = assert_tables(&["student", "app_user", "session", "term", "term_break"]).await;
    household(&pool).await;
    let bad = sqlx::query("INSERT INTO app_user (id,household_id,role,display_name,created_at,updated_at) VALUES ('u','h','wizard','X',?,?)")
        .bind(NOW).bind(NOW).execute(&pool).await;
    assert!(bad.is_err(), "unknown role must be rejected");
    sqlx::query("INSERT INTO app_user (id,household_id,role,display_name,created_at,updated_at) VALUES ('u','h','guardian','X',?,?)")
        .bind(NOW).bind(NOW).execute(&pool).await.unwrap();
}

#[tokio::test]
async fn m0003_courses() {
    assert_tables(&["subject", "course", "enrollment", "unit", "lesson"]).await;
}
