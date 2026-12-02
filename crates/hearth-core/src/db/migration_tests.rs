//! One test per migration: it applies on a fresh database and its tables exist.

use super::open_in_memory;

async fn assert_tables(names: &[&str]) -> super::Pool {
    let pool = open_in_memory().await.unwrap();
    for name in names {
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?")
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
    let pool =
        assert_tables(&["block_category", "schedule_block", "block_lane", "block_exception", "rhythm", "rhythm_block"])
            .await;
    household(&pool).await;
    sqlx::query("INSERT INTO block_category (id,household_id,key,label,kind,color_bg,color_fg) VALUES ('c','h','together','Together','together','#E9ECF1','#263042')")
        .execute(&pool).await.unwrap();
    let insert = |d: i64| {
        sqlx::query("INSERT INTO schedule_block (id,household_id,title,category_id,start_at,duration_min,timezone,created_at,updated_at) VALUES (?, 'h','T','c',?,?,'America/Chicago',?,?)")
            .bind(format!("b{d}")).bind(NOW).bind(d).bind(NOW).bind(NOW)
    };
    assert!(insert(0).execute(&pool).await.is_err(), "duration_min = 0 must fail");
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
    assert_tables(&["calendar_link", "external_event", "resource", "study", "pack"]).await;
}

/// Sorted dump of the schema after all migrations (excluding sqlx bookkeeping).
async fn schema_dump() -> String {
    let pool = open_in_memory().await.unwrap();
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT type, name, sql FROM sqlite_master WHERE sql IS NOT NULL AND name NOT LIKE '_sqlx%' AND name NOT LIKE 'sqlite_%' ORDER BY type, name",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    rows.into_iter().map(|(_, _, sql)| format!("{sql};\n")).collect()
}

/// Compares the live schema to `fixtures/schema.snapshot.sql`.
/// Regenerate with `UPDATE_SCHEMA_SNAPSHOT=1 cargo test -p hearth-core schema_snapshot`.
#[tokio::test]
async fn schema_snapshot() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/schema.snapshot.sql");
    let dump = schema_dump().await;
    if std::env::var("UPDATE_SCHEMA_SNAPSHOT").is_ok() || !path.exists() {
        std::fs::write(&path, &dump).unwrap();
    }
    let expected = std::fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
    assert_eq!(dump, expected, "schema changed: update fixtures/schema.snapshot.sql");
}

/// S240: a v0.5 database with packs installed by the v0.5 installer (fixtures/db/v0.5-packs.sqlite)
/// gets namespaced, source-tagged pack rows; built-in and household rows are untouched.
#[tokio::test]
async fn m0021_plugin_namespacing_on_a_v05_database() {
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
    let dir = std::env::temp_dir().join(format!("hearth-m21-{}", crate::ids::new_id()));
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("hearth.db");
    std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/db/v0.5-packs.sqlite"), &db).unwrap();
    let opts = SqliteConnectOptions::new().filename(&db).foreign_keys(true);
    let pool = SqlitePoolOptions::new().max_connections(1).connect_with(opts).await.unwrap();
    let applied: i64 = sqlx::query_scalar("SELECT MAX(version) FROM _sqlx_migrations").fetch_one(&pool).await.unwrap();
    assert_eq!(applied, 20, "the fixture is a v0.5 database");
    // Rows the v0.5 installer could have written for a pack that provided templates and resources
    // (the fixture's packs provide courses, an overlay and an assessment).
    let course: String = sqlx::query_scalar("SELECT id FROM course WHERE title='Faith Studies (example)'")
        .fetch_one(&pool)
        .await
        .unwrap();
    for sql in [
        "INSERT INTO assignment_template (id,key,name,definition_json,source_pack_id) VALUES ('t1','aops-section-alt','Alt','{}','org.hearth.example.faith-studies')",
        "INSERT INTO pack (id,kind,version,title,manifest_json,enabled,installed_at) VALUES ('org.hearth.example.faith-studies#resources','resources','1','R','{}',1,'2026-11-01T00:00:00Z')",
        "INSERT INTO resource (id,pack_id,name,url,description,cost,grades,subjects_json,formats_json,approaches_json,license) VALUES ('org.hearth.example.faith-studies#resources:bible-project','org.hearth.example.faith-studies#resources','BibleProject','https://bibleproject.com','Videos','Free','K-12','[]','[]','[]',NULL)",
    ] {
        sqlx::query(sql).execute(&pool).await.unwrap();
    }
    sqlx::query("INSERT INTO course_resource (course_id, resource_id, added_at) VALUES (?, 'org.hearth.example.faith-studies#resources:bible-project', '2026-11-01T00:00:00Z')")
        .bind(&course)
        .execute(&pool)
        .await
        .unwrap();
    let builtins_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM assignment_template WHERE source_pack_id IS NULL")
            .fetch_one(&pool)
            .await
            .unwrap();

    super::migrate(&pool).await.unwrap();

    let (src, key): (Option<String>, Option<String>) =
        sqlx::query_as("SELECT source_pack_id, pack_key FROM course WHERE id=?")
            .bind(&course)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(src.as_deref(), Some("org.hearth.example.faith-studies"));
    assert_eq!(key.as_deref(), Some("org.hearth.example.faith-studies/course/faith-studies-example"));
    let overlay: Vec<(String, Option<String>)> =
        sqlx::query_as("SELECT external_event_id, source_pack_id FROM schedule_block WHERE external_event_id IS NOT NULL ORDER BY start_at")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert!(!overlay.is_empty());
    for (ext, src) in &overlay {
        assert!(ext.starts_with("org.hearth.example.faith-studies/overlay/"), "{ext}");
        assert_eq!(src.as_deref(), Some("org.hearth.example.faith-studies"));
    }
    let t: String =
        sqlx::query_scalar("SELECT key FROM assignment_template WHERE id='t1'").fetch_one(&pool).await.unwrap();
    assert_eq!(t, "org.hearth.example.faith-studies/template/aops-section-alt");
    let builtins: Vec<String> = sqlx::query_scalar("SELECT key FROM assignment_template WHERE source_pack_id IS NULL")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(builtins.len() as i64, builtins_before);
    assert!(builtins.iter().all(|k| !k.contains('/')), "built-in templates keep their keys");
    let (rid, rsrc): (String, Option<String>) =
        sqlx::query_as("SELECT id, source_pack_id FROM resource WHERE name='BibleProject'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(rid, "org.hearth.example.faith-studies/resource/bible-project");
    assert_eq!(rsrc.as_deref(), Some("org.hearth.example.faith-studies"));
    let linked: String = sqlx::query_scalar("SELECT resource_id FROM course_resource WHERE course_id=?")
        .bind(&course)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(linked, rid, "the course still links the resource");
    let core: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM resource WHERE source_pack_id IS NULL AND id LIKE 'core-resources:%'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(core > 0, "built-in resources keep their ids");
    let demo: Option<String> =
        sqlx::query_scalar("SELECT source_pack_id FROM assessment").fetch_one(&pool).await.unwrap();
    assert_eq!(demo.as_deref(), Some("org.hearth.demo.math-check"));
    // 0022: the v0.5 content packs became install records; their dates are no longer program dates.
    let installs: Vec<(String, String, bool)> =
        sqlx::query_as("SELECT plugin_id, api, enabled FROM plugin_install ORDER BY plugin_id")
            .fetch_all(&pool)
            .await
            .unwrap();
    let ids: Vec<&str> = installs.iter().map(|i| i.0.as_str()).collect();
    assert_eq!(ids, ["org.hearth.demo.math-check", "org.hearth.example.faith-studies"]);
    assert!(installs.iter().all(|i| i.1 == "0" && i.2));
    let legacy: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM pack WHERE kind='content-pack'").fetch_one(&pool).await.unwrap();
    assert_eq!(legacy, 0);
    let program: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM schedule_block WHERE source_pack_id IS NOT NULL AND source='program'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(program, 0, "pack dates are an overlay, not program-feed dates");
    // 0046: the pack's catalog rows belong to the one household that has the pack; built-ins stay
    // shared (ADR-177).
    let home: String = sqlx::query_scalar("SELECT id FROM household").fetch_one(&pool).await.unwrap();
    for sql in [
        "SELECT household_id FROM assignment_template WHERE id='t1'",
        "SELECT household_id FROM resource WHERE name='BibleProject'",
        "SELECT household_id FROM pack WHERE id='org.hearth.example.faith-studies#resources'",
    ] {
        let h: Option<String> = sqlx::query_scalar(sql).fetch_one(&pool).await.unwrap();
        assert_eq!(h.as_deref(), Some(home.as_str()), "{sql}");
    }
    let shared: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM assignment_template WHERE source_pack_id IS NULL AND household_id IS NOT NULL",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(shared, 0, "built-in templates stay shared");
    let core_pack: Option<String> =
        sqlx::query_scalar("SELECT household_id FROM pack WHERE id='core-resources'").fetch_one(&pool).await.unwrap();
    assert_eq!(core_pack, None);
    let blob: String = sqlx::query_scalar(
        "SELECT package_blob FROM plugin_install WHERE plugin_id='org.hearth.example.faith-studies'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(blob.len(), 64, "the package file is still known");
    let fk: Vec<(String, i64, String, i64)> =
        sqlx::query_as("PRAGMA foreign_key_check").fetch_all(&pool).await.unwrap();
    assert!(fk.is_empty(), "foreign keys still hold: {fk:?}");
    pool.close().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// S286: the model gateway tables. Keys are references, never values; settings are off by default;
/// the cache is per household; a provider's models go with it.
#[tokio::test]
async fn m0035_ai_gateway() {
    let pool = assert_tables(&[
        "ai_provider",
        "ai_model",
        "ai_feature_setting",
        "ai_student_setting",
        "ai_draft",
        "ai_call_log",
        "ai_cache",
        "mcp_connection",
        "tutor_session",
    ])
    .await;
    household(&pool).await;
    let cols: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_table_info('ai_provider')").fetch_all(&pool).await.unwrap();
    assert!(cols.contains(&"secret_ref".to_string()) && !cols.iter().any(|c| c.contains("key") && c != "secret_ref"));
    let bad = sqlx::query("INSERT INTO ai_provider (id,household_id,kind,label,base_url,is_local,created_at) VALUES ('p','h','gemini','x','http://x',0,?)")
        .bind(NOW).execute(&pool).await;
    assert!(bad.is_err(), "only the two adapter kinds");
    sqlx::query("INSERT INTO ai_provider (id,household_id,kind,label,base_url,is_local,created_at) VALUES ('p','h','openai_compat','Ollama','http://localhost:11434/v1',1,?)")
        .bind(NOW).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO ai_model (id,provider_id,name,caps_json) VALUES ('m','p','llama3.1:8b','{}')")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO ai_feature_setting (feature_key,household_id) VALUES ('draft_feedback','h')")
        .execute(&pool)
        .await
        .unwrap();
    let on: i64 = sqlx::query_scalar("SELECT enabled FROM ai_feature_setting").fetch_one(&pool).await.unwrap();
    assert_eq!(on, 0, "every AI feature is off until a guardian turns it on");
    sqlx::query("DELETE FROM ai_provider WHERE id='p'").execute(&pool).await.unwrap();
    let models: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_model").fetch_one(&pool).await.unwrap();
    assert_eq!(models, 0);
    let pk: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info('ai_cache') WHERE pk > 0 ORDER BY pk")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(pk, ["household_id", "input_hash"]);
}

/// S298: prices, budgets and exact costs.
#[tokio::test]
async fn m0036_ai_cost() {
    let pool = assert_tables(&["ai_provider", "ai_model", "ai_call_log"]).await;
    for (table, col) in [
        ("ai_provider", "monthly_budget_cents"),
        ("ai_model", "price_in_cents_per_mtok"),
        ("ai_model", "price_out_cents_per_mtok"),
        ("ai_call_log", "cost_microcents"),
    ] {
        let n: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT COUNT(*) FROM pragma_table_info('{table}') WHERE name='{col}'"
        )))
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(n, 1, "{table}.{col}");
    }
}

#[tokio::test]
async fn m0038_mcp_drafts() {
    let pool = assert_tables(&["ai_draft", "mcp_connection"]).await;
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM pragma_table_info('ai_draft') WHERE name='mcp_app_id'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 1, "ai_draft.mcp_app_id");
}

/// S308: connected AI apps. The scope and transport are checked, admin needs the acknowledgment,
/// and only OAuth rows (hosted sign-in) have no token hash.
#[tokio::test]
async fn m0039_mcp_connection() {
    let pool = assert_tables(&["mcp_connection"]).await;
    household(&pool).await;
    sqlx::query("INSERT INTO app_user (id,household_id,role,display_name,created_at,updated_at) VALUES ('u','h','guardian','X',?,?)")
        .bind(NOW).bind(NOW).execute(&pool).await.unwrap();
    let insert = |id: &'static str,
                  scope: &'static str,
                  transport: &'static str,
                  hash: Option<&'static str>,
                  ack: Option<&'static str>| {
        sqlx::query("INSERT INTO mcp_connection (id,household_id,created_by,app_name,scope,transport,token_hash,admin_acknowledged_at,created_at,expires_at) VALUES (?,'h','u','App',?,?,?,?,?,?)")
            .bind(id).bind(scope).bind(transport).bind(hash).bind(ack).bind(NOW).bind(NOW)
    };
    assert!(insert("a", "owner", "http", Some("h1"), None).execute(&pool).await.is_err(), "unknown scope");
    assert!(
        insert("b", "admin", "http", Some("h2"), None).execute(&pool).await.is_err(),
        "admin needs the acknowledgment"
    );
    assert!(insert("c", "read", "stdio", None, None).execute(&pool).await.is_err(), "a stdio row needs a token hash");
    assert!(insert("d", "read", "oauth", Some("h3"), None).execute(&pool).await.is_err(), "an oauth row has no token");
    assert!(insert("e", "read", "ws", Some("h4"), None).execute(&pool).await.is_err(), "unknown transport");
    insert("f", "admin", "http", Some("h5"), Some(NOW)).execute(&pool).await.unwrap();
    insert("g", "draft", "oauth", None, None).execute(&pool).await.unwrap();
    insert("i", "read", "oauth", None, None).execute(&pool).await.unwrap();
    assert!(insert("j", "read", "stdio", Some("h5"), None).execute(&pool).await.is_err(), "token hashes are unique");
    let cols: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_table_info('mcp_connection')").fetch_all(&pool).await.unwrap();
    assert!(!cols.iter().any(|c| c == "revoked"), "revoked_at replaces the flag");
}

/// S330: reusable rubrics. The table exists, and an assignment's `rubric_id` is NULL until a
/// rubric is attached (old rows keep working).
#[tokio::test]
async fn m0040_rubric() {
    let pool = assert_tables(&["rubric"]).await;
    household(&pool).await;
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM pragma_table_info('assignment') WHERE name='rubric_id'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 1, "assignment.rubric_id");
    sqlx::query("INSERT INTO course (id,household_id,title,grading_scheme,created_at,updated_at) VALUES ('c','h','C','points',?,?)")
        .bind(NOW).bind(NOW).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO student (id,household_id,display_name,birthdate,color,created_at,updated_at) VALUES ('s','h','S','2016-01-01','blue',?,?)")
        .bind(NOW).bind(NOW).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO assignment (id,course_id,student_id,title,steps_json,answer_mode,grading_mode,created_at,updated_at) VALUES ('a','c','s','A','[]','none','parent',?,?)")
        .bind(NOW).bind(NOW).execute(&pool).await.unwrap();
    let r: Option<String> =
        sqlx::query_scalar("SELECT rubric_id FROM assignment WHERE id='a'").fetch_one(&pool).await.unwrap();
    assert_eq!(r, None);
    sqlx::query("INSERT INTO rubric (id,household_id,title,criteria_json,created_at,updated_at) VALUES ('r','h','Essay','[]',?,?)")
        .bind(NOW).bind(NOW).execute(&pool).await.unwrap();
    sqlx::query("UPDATE assignment SET rubric_id='r' WHERE id='a'").execute(&pool).await.unwrap();
}

/// S349: helper sessions. One open session per student, work, helper and day (portal-level ones,
/// with no assignment, too); ended ones don't count. A hint outlives an edited assignment's item.
#[tokio::test]
async fn m0042_tutor() {
    let pool = assert_tables(&["tutor_hint", "tutor_off"]).await;
    household(&pool).await;
    sqlx::query("INSERT INTO course (id,household_id,title,grading_scheme,created_at,updated_at) VALUES ('c','h','C','points',?,?)")
        .bind(NOW).bind(NOW).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO student (id,household_id,display_name,birthdate,color,created_at,updated_at) VALUES ('s','h','S','2016-01-01','blue',?,?)")
        .bind(NOW).bind(NOW).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO assignment (id,course_id,student_id,title,steps_json,answer_mode,grading_mode,created_at,updated_at) VALUES ('a','c','s','A','[]','answer','parent',?,?)")
        .bind(NOW).bind(NOW).execute(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO assignment_item (id,assignment_id,position,label,answer_mode) VALUES ('i','a',1,'1.1','answer')",
    )
    .execute(&pool)
    .await
    .unwrap();
    let open = |id: &'static str, assignment: Option<&'static str>, ended: Option<&'static str>| {
        let pool = pool.clone();
        async move {
            sqlx::query("INSERT INTO tutor_session (id,student_id,assignment_id,feature_key,started_at,on_date,ended_at) VALUES (?,'s',?,'hint_tutor',?,'2026-11-12',?)")
                .bind(id).bind(assignment).bind(NOW).bind(ended).execute(&pool).await
        }
    };
    open("t1", Some("a"), None).await.unwrap();
    assert!(open("t2", Some("a"), None).await.is_err(), "one open session a day");
    open("t3", Some("a"), Some(NOW)).await.unwrap();
    open("w1", None, None).await.unwrap();
    assert!(open("w2", None, None).await.is_err(), "the portal-level session too");
    let (blocked, held, active): (i64, String, i64) =
        sqlx::query_as("SELECT blocked, withheld_json, active_seconds FROM tutor_session WHERE id='t1'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((blocked, held.as_str(), active), (0, "[]", 0));
    sqlx::query("INSERT INTO tutor_hint (id,session_id,student_id,assignment_id,problem_label,assignment_item_id,at) VALUES ('h1','t1','s','a','1.1','i',?)")
        .bind(NOW).execute(&pool).await.unwrap();
    sqlx::query("DELETE FROM assignment_item WHERE id='i'").execute(&pool).await.unwrap();
    let item: Option<String> =
        sqlx::query_scalar("SELECT assignment_item_id FROM tutor_hint WHERE id='h1'").fetch_one(&pool).await.unwrap();
    assert_eq!(item, None, "the hint stays, counted by its label");
    let bad =
        sqlx::query("INSERT INTO tutor_off (household_id,target_type,target_id,created_at) VALUES ('h','unit','u',?)")
            .bind(NOW)
            .execute(&pool)
            .await;
    assert!(bad.is_err(), "a course or an assignment");
    let hints: Option<i64> =
        sqlx::query_scalar("SELECT hints_per_problem FROM ai_student_setting").fetch_optional(&pool).await.unwrap();
    assert_eq!(hints, None);
}

/// ADR-170: a deleted schedule block with history is kept as a tombstone; a block is live by default.
#[tokio::test]
async fn m0043_block_tombstone() {
    let pool = assert_tables(&["schedule_block"]).await;
    household(&pool).await;
    sqlx::query("INSERT INTO block_category (id,household_id,key,label,kind,color_bg,color_fg) VALUES ('c','h','together','Together','together','#E9ECF1','#263042')")
        .execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO schedule_block (id,household_id,title,category_id,start_at,duration_min,timezone,created_at,updated_at) VALUES ('b','h','T','c',?,30,'America/Chicago',?,?)")
        .bind(NOW).bind(NOW).bind(NOW).execute(&pool).await.unwrap();
    let deleted: Option<String> =
        sqlx::query_scalar("SELECT deleted_at FROM schedule_block WHERE id='b'").fetch_one(&pool).await.unwrap();
    assert_eq!(deleted, None);
}

/// ADR-171: a plugin's saved settings start empty (the plugin gets its schema's defaults).
#[tokio::test]
async fn m0044_plugin_config() {
    let pool = assert_tables(&["plugin_install"]).await;
    household(&pool).await;
    sqlx::query("INSERT INTO plugin_install (household_id,plugin_id,api,kind,version,name,manifest_json,package_blob,installed_at,updated_at) VALUES ('h','org.example.p','1','code','1.0.0','P','{}','b',?,?)")
        .bind(NOW).bind(NOW).execute(&pool).await.unwrap();
    let config: String = sqlx::query_scalar("SELECT config_json FROM plugin_install WHERE plugin_id='org.example.p'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(config, "{}");
}

/// ADR-177: calendar accounts are per household (no secrets in the table); the packs a household
/// shows come from its own switches only.
#[tokio::test]
async fn m0046_household_catalogs() {
    let pool = assert_tables(&["calendar_account"]).await;
    household(&pool).await;
    sqlx::query("INSERT INTO household (id,name,jurisdiction_id,timezone,created_at,updated_at) VALUES ('h2','H2','US-TX','America/Chicago',?,?)")
        .bind(NOW).bind(NOW).execute(&pool).await.unwrap();
    let account = |h: &'static str, p: &'static str| {
        sqlx::query("INSERT INTO calendar_account (household_id,provider,caldav_url,connected_at) VALUES (?,?,'https://dav.example/',?)")
            .bind(h)
            .bind(p)
            .bind(NOW)
    };
    account("h", "caldav").execute(&pool).await.unwrap();
    account("h2", "caldav").execute(&pool).await.unwrap();
    assert!(account("h", "caldav").execute(&pool).await.is_err(), "one account per provider and household");
    assert!(account("h", "icloud").execute(&pool).await.is_err(), "unknown provider");
    for (h, enabled) in [("h", 1), ("h2", 0)] {
        sqlx::query("INSERT INTO plugin_install (household_id,plugin_id,api,kind,version,name,manifest_json,package_blob,enabled,installed_at,updated_at) VALUES (?,'org.example.p','1','content','1.0.0','P','{}','b',?,?,?)")
            .bind(h).bind(enabled).bind(NOW).bind(NOW).execute(&pool).await.unwrap();
    }
    let active: Vec<(String, String)> =
        sqlx::query_as("SELECT household_id, plugin_id FROM active_install").fetch_all(&pool).await.unwrap();
    assert_eq!(active, [("h".to_string(), "org.example.p".to_string())]);
    let qualified: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM plugin_install WHERE qualified_ids != 0")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(qualified, 0, "an install made before keeps its plain ids");
    let old: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sqlite_master WHERE name='active_plugin'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(old, 0, "the view that mixed households is gone");
    let shared: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM resource WHERE household_id IS NOT NULL")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(shared, 0, "built-in resources are shared");
}

/// ADR-172: a plugin's "Allow in AI apps" switch starts off.
#[tokio::test]
async fn m0045_plugin_mcp() {
    let pool = assert_tables(&["plugin_install"]).await;
    household(&pool).await;
    sqlx::query("INSERT INTO plugin_install (household_id,plugin_id,api,kind,version,name,manifest_json,package_blob,installed_at,updated_at) VALUES ('h','org.example.p','1','code','1.0.0','P','{}','b',?,?)")
        .bind(NOW).bind(NOW).execute(&pool).await.unwrap();
    let allowed: bool = sqlx::query_scalar("SELECT mcp_allowed FROM plugin_install WHERE plugin_id='org.example.p'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(!allowed);
}

/// An empty in-memory database with no migrations applied.
async fn unmigrated() -> super::Pool {
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
    use std::str::FromStr;
    let opts = SqliteConnectOptions::from_str("sqlite::memory:").unwrap().foreign_keys(true);
    SqlitePoolOptions::new().max_connections(1).idle_timeout(None).max_lifetime(None).connect_with(opts).await.unwrap()
}

/// Runs the migrations up to and including version `n` (COLLEGE_PREP §6), so a test can write rows
/// the way an older Hearth did before running the full `MIGRATOR` over them with `super::migrate`.
async fn migrate_to(pool: &super::Pool, n: i64) {
    let older: Vec<_> = super::MIGRATOR.iter().filter(|m| m.version <= n).cloned().collect();
    assert_eq!(older.last().map(|m| m.version), Some(n), "migration {n} exists");
    sqlx::migrate::Migrator::with_migrations(older).run(pool).await.unwrap();
}

/// S364: subjects written before 0047 have no area afterwards (Hearth never guesses one), and the
/// column takes only the ten area keys.
#[tokio::test]
async fn m0047_subject_area() {
    let pool = unmigrated().await;
    migrate_to(&pool, 46).await;
    let applied: i64 = sqlx::query_scalar("SELECT MAX(version) FROM _sqlx_migrations").fetch_one(&pool).await.unwrap();
    assert_eq!(applied, 46);
    let before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM pragma_table_info('subject') WHERE name='area'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(before, 0, "no area column before 0047");
    household(&pool).await;
    sqlx::query("INSERT INTO subject (id,household_id,name,compliance_subjects_json) VALUES ('s','h','Mathematics','[\"mathematics\"]')")
        .execute(&pool)
        .await
        .unwrap();

    super::migrate(&pool).await.unwrap();

    let (name, compliance, area): (String, String, Option<String>) =
        sqlx::query_as("SELECT name, compliance_subjects_json, area FROM subject WHERE id='s'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(name, "Mathematics");
    assert_eq!(compliance, "[\"mathematics\"]");
    assert_eq!(area, None, "an existing subject gets no area, even one mapped to mathematics");
    let set = |a: &'static str| sqlx::query("UPDATE subject SET area=$1 WHERE id='s'").bind(a);
    for (key, _) in crate::courses::areas::AREAS {
        set(key).execute(&pool).await.unwrap();
    }
    for bad in ["math", "Math", "history", ""] {
        assert!(set(bad).execute(&pool).await.is_err(), "{bad} refused");
    }
    sqlx::query("UPDATE subject SET area=NULL WHERE id='s'").execute(&pool).await.unwrap();
}

/// S368: a transcript line written before 0048 is completed, doesn't count for high school and has
/// no area, level, place or texts afterwards; a course has no tag, level or texts. Nothing is
/// guessed from the old rows. `transcript_meta` exists and is empty.
#[tokio::test]
async fn m0048_hs_record() {
    let pool = unmigrated().await;
    migrate_to(&pool, 47).await;
    let cols = |t: &'static str| {
        sqlx::query_scalar::<_, String>("SELECT name FROM pragma_table_info($1)").bind(t).fetch_all(&pool)
    };
    assert!(!cols("transcript_entry").await.unwrap().iter().any(|c| c == "completed"), "before 0048");
    household(&pool).await;
    for sql in [
        "INSERT INTO student (id,household_id,display_name,birthdate,grade_label,color,created_at,updated_at) VALUES ('s','h','Eli','2010-01-01','9th grade','blue',$1,$1)",
        "INSERT INTO subject (id,household_id,name,compliance_subjects_json,area) VALUES ('sub','h','Science','[]','science')",
        "INSERT INTO course (id,household_id,subject_id,title,grading_scheme,created_at,updated_at) VALUES ('c','h','sub','AP Biology (Honors)','points',$1,$1)",
        "INSERT INTO transcript_entry (id,household_id,student_id,course_id,school_year,grade_label,title,final_grade,credits,notes,created_at)
         VALUES ('t','h','s','c','2025–26','9th grade','AP Biology (Honors)','A',1.5,'lab included',$1)",
    ] {
        sqlx::query(sql).bind(NOW).execute(&pool).await.unwrap();
    }

    super::migrate(&pool).await.unwrap();

    type Line = (String, f64, String, Option<String>, Option<String>, Option<String>, String);
    let (grade, credits, notes, area, level, where_taken, provider): Line = sqlx::query_as(
        "SELECT final_grade, credits, notes, area, level, where_taken, provider FROM transcript_entry WHERE id='t'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((grade.as_str(), credits, notes.as_str()), ("A", 1.5, "lab included"), "old fields kept");
    assert_eq!((area, level, where_taken), (None, None, None), "no area or level guessed from the title or course");
    assert_eq!(provider, "");
    let flags: (i64, i64, i64, i64) =
        sqlx::query_as("SELECT completed, counts_for_hs, college_prep, is_lab FROM transcript_entry WHERE id='t'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(flags, (1, 0, 0, 0), "completed; not high school until ticked, even in 9th grade");
    let texts: (String, String, String) =
        sqlx::query_as("SELECT description, syllabus, materials FROM transcript_entry WHERE id='t'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(texts, (String::new(), String::new(), String::new()));
    let course: (i64, Option<String>, String, String, String) =
        sqlx::query_as("SELECT college_prep, level, description, syllabus, materials FROM course WHERE id='c'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(course, (0, None, String::new(), String::new(), String::new()));

    // transcript_meta: one row per student, with a household.
    assert_eq!(
        cols("transcript_meta").await.unwrap(),
        ["student_id", "household_id", "gpa", "gpa_scale", "grading_scale", "updated_at"]
    );
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM transcript_meta").fetch_one(&pool).await.unwrap();
    assert_eq!(n, 0, "no GPA is made up");
    let meta = "INSERT INTO transcript_meta (student_id,household_id,updated_at) VALUES ('s','h',$1)";
    sqlx::query(meta).bind(NOW).execute(&pool).await.unwrap();
    assert!(sqlx::query(meta).bind(NOW).execute(&pool).await.is_err(), "one row per student");
    let (gpa, scale, grading): (String, String, String) =
        sqlx::query_as("SELECT gpa, gpa_scale, grading_scale FROM transcript_meta").fetch_one(&pool).await.unwrap();
    assert_eq!((gpa, scale, grading), (String::new(), String::new(), String::new()));

    // The vocabularies and flags hold in the database.
    for (sql, ok, bad) in [
        ("UPDATE transcript_entry SET area=$1 WHERE id='t'", "mathematics", "math"),
        ("UPDATE transcript_entry SET level=$1 WHERE id='t'", "ib", "AP"),
        ("UPDATE transcript_entry SET where_taken=$1 WHERE id='t'", "dual_enrollment", "co-op"),
        ("UPDATE course SET level=$1 WHERE id='c'", "honors", "Honors"),
    ] {
        sqlx::query(sql).bind(ok).execute(&pool).await.unwrap();
        assert!(sqlx::query(sql).bind(bad).execute(&pool).await.is_err(), "{sql} {bad}");
    }
    for col in ["completed", "counts_for_hs", "college_prep", "is_lab"] {
        let sql = format!("UPDATE transcript_entry SET {col}=2 WHERE id='t'");
        assert!(sqlx::query(sqlx::AssertSqlSafe(sql)).execute(&pool).await.is_err(), "{col}");
    }
    assert!(sqlx::query("UPDATE course SET college_prep=2 WHERE id='c'").execute(&pool).await.is_err());
}

/// S376: the college target tables (COLLEGE_PREP §6). A target needs a source address; an area
/// row needs an area of the vocabulary; units stay within 0–8 (0–40 on the total row, ADR-191);
/// kinds and policies are fixed; a
/// link names exactly one course, line or result, once per requirement and kind; deleting a target
/// takes its rows and links, and deleting a line, course or result takes the links to it.
#[tokio::test]
async fn m0049_college_target() {
    let pool = unmigrated().await;
    migrate_to(&pool, 48).await;
    let tables = |p: &'static str| {
        sqlx::query_scalar::<_, String>(
            "SELECT name FROM sqlite_master WHERE type='table' AND name LIKE $1 ORDER BY name",
        )
        .bind(p)
        .fetch_all(&pool)
    };
    assert!(tables("college%").await.unwrap().is_empty(), "before 0049");
    household(&pool).await;
    for sql in [
        "INSERT INTO student (id,household_id,display_name,birthdate,grade_label,color,created_at,updated_at) VALUES ('s','h','Eli','2010-01-01','9th grade','blue',$1,$1)",
        "INSERT INTO course (id,household_id,title,grading_scheme,created_at,updated_at) VALUES ('c','h','Algebra II','points',$1,$1)",
        "INSERT INTO transcript_entry (id,household_id,student_id,course_id,school_year,title,final_grade,credits,notes,created_at,counts_for_hs)
         VALUES ('t','h','s','c','2026–27','Algebra II','',1,'',$1,1)",
        "INSERT INTO external_result (id,household_id,student_id,test_name,taken_on,scale_score,created_at) VALUES ('r','h','s','SAT','2026-10-03',1400,$1)",
    ] {
        sqlx::query(sql).bind(NOW).execute(&pool).await.unwrap();
    }

    super::migrate(&pool).await.unwrap();

    assert_eq!(tables("college%").await.unwrap(), ["college_link", "college_requirement", "college_target"]);
    let cols = |t: &'static str| {
        sqlx::query_scalar::<_, String>("SELECT name FROM pragma_table_info($1)").bind(t).fetch_all(&pool)
    };
    for t in ["college_target", "college_requirement", "college_link"] {
        assert!(cols(t).await.unwrap().iter().any(|c| c == "household_id"), "{t} has household_id (export scope)");
    }
    assert!(!cols("college_requirement").await.unwrap().iter().any(|c| c.contains("score")), "no score field");
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM college_target").fetch_one(&pool).await.unwrap();
    assert_eq!(n, 0, "no target is made up for an existing student");

    // A target needs a source address.
    let target =
        "INSERT INTO college_target (id,household_id,student_id,name,source_url,checked_on,created_at,updated_at)
                  VALUES ($1,'h','s','Sample State University',$2,'2026-11-30',$3,$3)";
    assert!(sqlx::query(target).bind("x").bind("").bind(NOW).execute(&pool).await.is_err(), "empty source refused");
    sqlx::query(target).bind("tg").bind("https://admissions.example.edu").bind(NOW).execute(&pool).await.unwrap();
    let (term, cds, notes, pos): (String, String, String, i64) =
        sqlx::query_as("SELECT entry_term, cds_year, notes, position FROM college_target WHERE id='tg'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((term.as_str(), cds.as_str(), notes.as_str(), pos), ("", "", "", 0));

    // Requirement rows: the area CHECK, units 0–8 (0–40 on the total row), the kinds and policies.
    let row = |id: &'static str,
               kind: &'static str,
               area: Option<&'static str>,
               req: Option<f64>,
               policy: Option<&'static str>| {
        sqlx::query(
            "INSERT INTO college_requirement (id,household_id,target_id,kind,area,required_units,policy) VALUES ($1,'h','tg',$2,$3,$4,$5)",
        )
        .bind(id)
        .bind(kind)
        .bind(area)
        .bind(req)
        .bind(policy)
    };
    row("ra", "area", Some("english"), Some(4.0), None).execute(&pool).await.unwrap();
    row("rc", "course", None, None, Some("required")).execute(&pool).await.unwrap();
    row("rt", "test", None, None, Some("not_considered")).execute(&pool).await.unwrap();
    row("rd", "document", None, None, None).execute(&pool).await.unwrap();
    row("r8", "total", None, Some(40.0), None).execute(&pool).await.unwrap();
    for (what, bad) in [
        ("an area row with no area", row("b1", "area", None, Some(1.0), None)),
        ("an unknown area", row("b2", "area", Some("history"), Some(1.0), None)),
        ("units above 8", row("b3", "area", Some("arts"), Some(8.5), None)),
        ("negative units", row("b4", "area", Some("arts"), Some(-0.5), None)),
        ("a total above 40", row("b7", "total", None, Some(40.5), None)),
        ("an area row at 16", row("b8", "area", Some("science"), Some(16.0), None)),
        ("an unknown kind", row("b5", "essay", None, None, None)),
        ("an unknown policy", row("b6", "test", None, None, Some("preferred"))),
    ] {
        assert!(bad.execute(&pool).await.is_err(), "{what}");
    }
    let (lab, ready, label, note): (i64, i64, String, String) =
        sqlx::query_as("SELECT lab, ready, label, note FROM college_requirement WHERE id='rd'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((lab, ready, label.as_str(), note.as_str()), (0, 0, "", ""));
    // Recommended units: 0–40 on the total row, 0–8 on an area row.
    let rec = |v: f64, id: &'static str| {
        sqlx::query("UPDATE college_requirement SET recommended_units=$1 WHERE id=$2").bind(v).bind(id)
    };
    rec(40.0, "r8").execute(&pool).await.expect("a recommended total of 40");
    assert!(rec(40.5, "r8").execute(&pool).await.is_err(), "a recommended total above 40");
    rec(8.0, "ra").execute(&pool).await.expect("a recommended area of 8");
    assert!(rec(8.5, "ra").execute(&pool).await.is_err(), "a recommended area above 8");
    assert!(sqlx::query("UPDATE college_requirement SET lab=2 WHERE id='ra'").execute(&pool).await.is_err());
    assert!(sqlx::query("UPDATE college_requirement SET ready=2 WHERE id='rd'").execute(&pool).await.is_err());

    // Links: exactly one id, one link per requirement and course, line or result.
    let link = |id: &'static str,
                req: &'static str,
                c: Option<&'static str>,
                t: Option<&'static str>,
                r: Option<&'static str>| {
        sqlx::query(
            "INSERT INTO college_link (id,household_id,requirement_id,course_id,transcript_entry_id,external_result_id)
             VALUES ($1,'h',$2,$3,$4,$5)",
        )
        .bind(id)
        .bind(req)
        .bind(c)
        .bind(t)
        .bind(r)
    };
    assert!(link("n0", "ra", None, None, None).execute(&pool).await.is_err(), "no id");
    assert!(link("n2", "ra", Some("c"), Some("t"), None).execute(&pool).await.is_err(), "two ids");
    assert!(link("n3", "ra", Some("c"), Some("t"), Some("r")).execute(&pool).await.is_err(), "three ids");
    link("lc", "rc", Some("c"), None, None).execute(&pool).await.unwrap();
    link("lt", "ra", None, Some("t"), None).execute(&pool).await.unwrap();
    link("lr", "rt", None, None, Some("r")).execute(&pool).await.unwrap();
    link("lc2", "ra", Some("c"), None, None).execute(&pool).await.unwrap(); // the course on another row
    for (what, dup) in [
        ("course", link("d1", "rc", Some("c"), None, None)),
        ("line", link("d2", "ra", None, Some("t"), None)),
        ("result", link("d3", "rt", None, None, Some("r"))),
    ] {
        assert!(dup.execute(&pool).await.is_err(), "a second {what} link");
    }
    let ignored = sqlx::query(
        "INSERT INTO college_link (id,household_id,requirement_id,course_id) VALUES ('d4','h','rc','c') ON CONFLICT DO NOTHING",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(ignored.rows_affected(), 0, "ON CONFLICT DO NOTHING finds the partial index");
    let links = || sqlx::query_scalar::<_, String>("SELECT id FROM college_link ORDER BY id").fetch_all(&pool);
    assert_eq!(links().await.unwrap(), ["lc", "lc2", "lr", "lt"]);

    // Deleting the line, the result or the course takes the links to it.
    sqlx::query("DELETE FROM transcript_entry WHERE id='t'").execute(&pool).await.unwrap();
    assert_eq!(links().await.unwrap(), ["lc", "lc2", "lr"]);
    sqlx::query("DELETE FROM external_result WHERE id='r'").execute(&pool).await.unwrap();
    assert_eq!(links().await.unwrap(), ["lc", "lc2"]);
    sqlx::query("DELETE FROM course WHERE id='c'").execute(&pool).await.unwrap();
    assert!(links().await.unwrap().is_empty());
    let rows = || sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM college_requirement").fetch_one(&pool);
    assert_eq!(rows().await.unwrap(), 5, "the rows stay without their links");
    // Deleting the target takes its rows, and with them any links.
    link("l2", "rd", Some("c2"), None, None).execute(&pool).await.unwrap_err(); // no such course
    sqlx::query("INSERT INTO course (id,household_id,title,grading_scheme,created_at,updated_at) VALUES ('c2','h','Chemistry','points',$1,$1)")
        .bind(NOW)
        .execute(&pool)
        .await
        .unwrap();
    link("l2", "rd", Some("c2"), None, None).execute(&pool).await.unwrap();
    sqlx::query("DELETE FROM college_target WHERE id='tg'").execute(&pool).await.unwrap();
    assert_eq!(rows().await.unwrap(), 0);
    assert!(links().await.unwrap().is_empty());
    let course: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM course").fetch_one(&pool).await.unwrap();
    assert_eq!(course, 1, "the course itself stays");
}

/// S383: a child's own goals (COLLEGE_PREP §5, §6). No goal is made up for an existing student;
/// one row per student with a household, both texts empty by default; the student and household
/// must exist; a second row for the same child is refused and the upsert replaces the texts.
#[tokio::test]
async fn m0050_student_goal() {
    let pool = unmigrated().await;
    migrate_to(&pool, 49).await;
    let tables = || {
        sqlx::query_scalar::<_, String>("SELECT name FROM sqlite_master WHERE type='table' AND name=$1")
            .bind("student_goal")
            .fetch_all(&pool)
    };
    assert!(tables().await.unwrap().is_empty(), "before 0050");
    household(&pool).await;
    sqlx::query(
        "INSERT INTO student (id,household_id,display_name,birthdate,grade_label,color,created_at,updated_at) VALUES ('s','h','Eli','2015-09-01','5th grade','blue',$1,$1)",
    )
    .bind(NOW)
    .execute(&pool)
    .await
    .unwrap();

    super::migrate(&pool).await.unwrap();

    assert_eq!(tables().await.unwrap(), ["student_goal"]);
    let cols: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info($1)")
        .bind("student_goal")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(cols, ["student_id", "household_id", "colleges", "after_school", "updated_at"]);
    let count = || sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM student_goal").fetch_one(&pool);
    assert_eq!(count().await.unwrap(), 0, "no goal is made up for an existing student");

    let insert = |student: &'static str, household: &'static str| {
        sqlx::query("INSERT INTO student_goal (student_id,household_id,updated_at) VALUES ($1,$2,$3)")
            .bind(student)
            .bind(household)
            .bind(NOW)
    };
    assert!(insert("nobody", "h").execute(&pool).await.is_err(), "the student must exist");
    assert!(insert("s", "nowhere").execute(&pool).await.is_err(), "the household must exist");
    insert("s", "h").execute(&pool).await.unwrap();
    let texts: (String, String) =
        sqlx::query_as("SELECT colleges, after_school FROM student_goal WHERE student_id='s'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(texts, (String::new(), String::new()), "both texts empty by default");
    assert!(insert("s", "h").execute(&pool).await.is_err(), "one row per student");
    assert!(
        sqlx::query("INSERT INTO student_goal (student_id,household_id) VALUES ('s','h')")
            .execute(&pool)
            .await
            .is_err(),
        "updated_at is required"
    );

    // The module's upsert replaces the row.
    for text in ["Somewhere with a robotics team", "Not sure yet"] {
        sqlx::query(crate::goals::SET_SQL)
            .bind("s")
            .bind("h")
            .bind(text)
            .bind("A trade")
            .bind(NOW)
            .execute(&pool)
            .await
            .unwrap();
    }
    assert_eq!(count().await.unwrap(), 1);
    let colleges: String =
        sqlx::query_scalar("SELECT colleges FROM student_goal WHERE student_id='s'").fetch_one(&pool).await.unwrap();
    assert_eq!(colleges, "Not sure yet");
}
