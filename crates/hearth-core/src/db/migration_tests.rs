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

#[tokio::test]
async fn m0004_schedule() {
    let pool = assert_tables(&[
        "block_category",
        "schedule_block",
        "block_lane",
        "block_exception",
        "rhythm",
        "rhythm_block",
    ])
    .await;
    household(&pool).await;
    sqlx::query("INSERT INTO block_category (id,household_id,key,label,kind,color_bg,color_fg) VALUES ('c','h','together','Together','together','#E9ECF1','#263042')")
        .execute(&pool).await.unwrap();
    let insert = |d: i64| {
        sqlx::query("INSERT INTO schedule_block (id,household_id,title,category_id,start_at,duration_min,timezone,created_at,updated_at) VALUES (?, 'h','T','c',?,?,'America/Chicago',?,?)")
            .bind(format!("b{d}")).bind(NOW).bind(d).bind(NOW).bind(NOW)
    };
    assert!(
        insert(0).execute(&pool).await.is_err(),
        "duration_min = 0 must fail"
    );
    insert(30).execute(&pool).await.unwrap();
}

#[tokio::test]
async fn m0005_work() {
    assert_tables(&[
        "assignment",
        "assignment_item",
        "answer_key",
        "submission",
        "submission_answer",
        "attachment",
        "grade",
        "comment",
    ])
    .await;
}

#[tokio::test]
async fn m0006_books() {
    assert_tables(&[
        "book",
        "reading_entry",
        "reading_session",
        "comprehension_check",
        "textbook",
        "structure_node",
        "assignment_template",
    ])
    .await;
}

#[tokio::test]
async fn m0007_compliance() {
    assert_tables(&[
        "portfolio_item",
        "jurisdiction",
        "requirement",
        "compliance_task",
        "program_window",
        "program_window_source",
        "program_window_history",
        "program_window_follow",
    ])
    .await;
}

#[tokio::test]
async fn m0008_integrations() {
    assert_tables(&[
        "calendar_link",
        "external_event",
        "resource",
        "study",
        "pack",
    ])
    .await;
}
