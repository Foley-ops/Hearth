//! PostgreSQL schema (S211, reduced): the SQLite migrations translated mechanically to Postgres
//! DDL and kept in `migrations-postgres/` (a test fails if they drift). Applying them to a real
//! Postgres runs in CI behind the `postgres` feature. The repository layer itself still runs on
//! SQLite only; porting the queries is logged in DEFERRED.md.

use regex::Regex;

/// Translate one SQLite migration to Postgres. Sections between `-- sqlite-only:begin` and
/// `-- sqlite-only:end` (data fixes for existing SQLite households) are left out: a new Postgres
/// database has no such data.
pub fn translate(sqlite: &str) -> String {
    let mut kept = String::new();
    let mut skipping = false;
    for line in sqlite.split_inclusive('\n') {
        let t = line.trim();
        if t.starts_with("-- sqlite-only:begin") {
            skipping = true;
        } else if t.starts_with("-- sqlite-only:end") {
            skipping = false;
        } else if !skipping {
            kept.push_str(line);
        }
    }
    let sqlite = kept.as_str();
    let int = Regex::new(r"\bINTEGER\b").unwrap();
    let real = Regex::new(r"\bREAL\b").unwrap();
    let ifnull = Regex::new(r"(?i)\bIFNULL\(").unwrap();
    let s = int.replace_all(sqlite, "BIGINT");
    let s = real.replace_all(&s, "DOUBLE PRECISION");
    ifnull.replace_all(&s, "COALESCE(").to_string()
}

/// (file name, SQLite text) for every migration, in order.
pub fn sqlite_migrations() -> Vec<(String, String)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut v: Vec<_> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "sql")).collect()
        })
        .unwrap_or_default();
    v.sort();
    v.into_iter()
        .map(|p| {
            (p.file_name().unwrap().to_string_lossy().to_string(), std::fs::read_to_string(&p).unwrap_or_default())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pg_dir() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations-postgres")
    }

    /// The Postgres migrations match a fresh translation (`UPDATE_PG_MIGRATIONS=1` regenerates).
    #[test]
    fn postgres_migrations_are_in_sync() {
        let dir = pg_dir();
        for (name, text) in sqlite_migrations() {
            let want = format!(
                "-- Generated from migrations/{name} by db::postgres::translate. Do not edit.\n{}",
                translate(&text)
            );
            let path = dir.join(&name);
            if std::env::var("UPDATE_PG_MIGRATIONS").is_ok() {
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(&path, &want).unwrap();
            }
            let have = std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("missing {}", path.display()));
            assert_eq!(have.replace("\r\n", "\n"), want.replace("\r\n", "\n"), "{name} is out of date");
        }
    }

    #[test]
    fn translation_rules() {
        assert_eq!(translate("a INTEGER NOT NULL, b REAL, c TEXT"), "a BIGINT NOT NULL, b DOUBLE PRECISION, c TEXT");
        assert_eq!(translate("ON t(a, IFNULL(b, ''))"), "ON t(a, COALESCE(b, ''))");
        assert_eq!(
            translate(
                "A;
-- sqlite-only:begin
PRAGMA x;
-- sqlite-only:end
B;
"
            ),
            "A;
B;
"
        );
    }

    /// Runs only with `--features postgres` and `HEARTH_PG_URL` (CI's Postgres service).
    #[cfg(feature = "postgres")]
    #[tokio::test]
    async fn postgres_schema_applies() {
        let Ok(url) = std::env::var("HEARTH_PG_URL") else { return };
        let pool = sqlx::postgres::PgPoolOptions::new().max_connections(1).connect(&url).await.unwrap();
        sqlx::raw_sql(
            "DROP SCHEMA IF EXISTS hearth_test CASCADE; CREATE SCHEMA hearth_test; SET search_path TO hearth_test;",
        )
        .execute(&pool)
        .await
        .unwrap();
        for (name, _) in sqlite_migrations() {
            let sql = std::fs::read_to_string(pg_dir().join(&name)).unwrap();
            sqlx::raw_sql(sqlx::AssertSqlSafe(sql)).execute(&pool).await.unwrap_or_else(|e| panic!("{name}: {e}"));
        }
        let n: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM information_schema.tables WHERE table_schema='hearth_test'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(n >= 30, "{n} tables");
    }
}
