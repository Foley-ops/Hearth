//! Privacy controls: consent records and deleting a whole household (every row and every file).
//! Exporting a household is `export::export_zip`, scoped by the same rules as deletion.

use std::collections::HashSet;

use serde::Serialize;
use serde_json::{Value, json};

use crate::auth::Actor;
use crate::blobs::BlobStore;
use crate::db::Pool;
use crate::export::scope;
use crate::ids::new_id;
use crate::time::now_iso;
use crate::{CoreError, CoreResult};

/// Version of the privacy notice a guardian accepts when creating a household.
pub const PRIVACY_VERSION: &str = "2026-11";

#[derive(Debug, Clone, Serialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Consent {
    pub id: String,
    pub kind: String,
    pub version: String,
    pub subject_id: Option<String>,
    pub granted_by: Option<String>,
    pub granted_at: String,
    pub detail_json: String,
}

/// Record a consent the guardian gave (creating the household, a student account, joining the
/// community, granting a plugin capabilities).
pub async fn record(
    pool: &Pool,
    actor: &Actor,
    kind: &str,
    version: &str,
    subject_id: Option<&str>,
    detail: Value,
) -> CoreResult<()> {
    sqlx::query(
        "INSERT INTO consent (id, household_id, kind, version, subject_id, granted_by, granted_at, detail_json)
         VALUES (?,?,?,?,?,?,?,?)",
    )
    .bind(new_id())
    .bind(&actor.household_id)
    .bind(kind)
    .bind(version)
    .bind(subject_id)
    .bind(&actor.user_id)
    .bind(now_iso())
    .bind(detail.to_string())
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn consents(pool: &Pool, actor: &Actor) -> CoreResult<Vec<Consent>> {
    actor.require_guardian()?;
    Ok(sqlx::query_as(
        "SELECT id, kind, version, subject_id, granted_by, granted_at, detail_json FROM consent
         WHERE household_id=? ORDER BY granted_at DESC, id",
    )
    .bind(&actor.household_id)
    .fetch_all(pool)
    .await?)
}

/// How deep a scope rule's subqueries go: deeper tables are deleted first, so a rule never
/// looks up parents that are already gone.
fn depth(rule: &str) -> usize {
    rule.matches("(SELECT").count()
}

/// Delete everything that belongs to the household: every row any scope rule selects (plus its
/// sessions), then its files. `confirm` must be the household's name.
pub async fn delete_household(
    pool: &Pool,
    blobs: &BlobStore,
    actor: &Actor,
    confirm: &str,
    hosted: bool,
) -> CoreResult<Value> {
    actor.require_guardian()?;
    let h = crate::household::get(pool, &actor.household_id).await?;
    if confirm.trim() != h.name.trim() {
        return Err(CoreError::invalid("confirm", "Type the household's name to confirm"));
    }
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE '_sqlx%'",
    )
    .fetch_all(pool)
    .await?;
    let mut plan: Vec<(usize, String, String)> = Vec::new();
    for t in &tables {
        let cols: Vec<String> =
            sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT name FROM pragma_table_info('{t}')")))
                .fetch_all(pool)
                .await?;
        let rule = if t == "session" {
            Some("user_id IN (SELECT id FROM app_user WHERE household_id=?1)".to_string())
        } else if t == "setting" {
            // Household-keyed settings only (a desktop Hearth's global settings stay).
            Some("instr(key, ?1) > 0".to_string())
        } else {
            scope::delete_rule(t, cols.iter().any(|c| c == "household_id")).map_err(CoreError::Internal)?
        };
        if let Some(r) = rule {
            // The household row itself goes last.
            let d = if t == "household" { 0 } else { depth(&r) + 1 };
            plan.push((d, t.clone(), r));
        }
    }
    plan.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut tx = pool.begin().await?;
    sqlx::query("PRAGMA defer_foreign_keys=ON").execute(&mut *tx).await?;
    let mut removed = serde_json::Map::new();
    for (_, t, r) in &plan {
        let n = sqlx::query(sqlx::AssertSqlSafe(format!("DELETE FROM \"{t}\" WHERE {r}")))
            .bind(&actor.household_id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        if n > 0 {
            removed.insert(t.clone(), json!(n));
        }
    }
    tx.commit().await?;
    // Files: a hosted household's folder goes entirely; on a desktop, any file no longer referenced.
    let files = if hosted {
        let dir = blobs.root().to_path_buf();
        let n = blobs.all()?.len();
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(CoreError::internal)?;
        }
        n
    } else {
        let mut keep: HashSet<String> = sqlx::query_scalar::<_, String>("SELECT blob_hash FROM attachment")
            .fetch_all(pool)
            .await?
            .into_iter()
            .collect();
        keep.extend(sqlx::query_scalar::<_, String>("SELECT wasm_blob FROM code_plugin").fetch_all(pool).await?);
        for m in sqlx::query_scalar::<_, String>("SELECT manifest_json FROM pack").fetch_all(pool).await? {
            if let Some(b) = serde_json::from_str::<Value>(&m).ok().and_then(|v| v["blob"].as_str().map(str::to_string))
            {
                keep.insert(b);
            }
        }
        blobs.gc(&keep)?
    };
    tracing_free_log(&h.id, &removed, files);
    Ok(json!({ "rows": removed, "files": files }))
}

/// Deletion leaves no audit row behind (the household is gone); note it on stderr for operators.
fn tracing_free_log(household: &str, removed: &serde_json::Map<String, Value>, files: usize) {
    let rows: u64 = removed.values().filter_map(Value::as_u64).sum();
    eprintln!("hearth: household {household} deleted ({rows} rows, {files} files)");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    async fn count_rows_mentioning(pool: &Pool, needle: &str) -> Vec<String> {
        let tables: Vec<String> = sqlx::query_scalar(
            "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE '_sqlx%'",
        )
        .fetch_all(pool)
        .await
        .unwrap();
        let mut out = Vec::new();
        for t in tables {
            let cols: Vec<String> =
                sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT name FROM pragma_table_info('{t}')")))
                    .fetch_all(pool)
                    .await
                    .unwrap();
            let pairs: Vec<String> = cols.iter().map(|c| format!("'{c}', \"{c}\"")).collect();
            let rows: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT json_object({}) FROM \"{t}\"",
                pairs.join(", ")
            )))
            .fetch_all(pool)
            .await
            .unwrap();
            out.extend(rows.into_iter().filter(|r| r.contains(needle)).map(|r| format!("{t}: {r}")));
        }
        out
    }

    /// The S229 check: deletion removes all rows and blobs.
    #[tokio::test]
    async fn deleting_a_household_removes_every_row_and_file() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let dir = std::env::temp_dir().join(format!("hearth-del-{}", new_id()));
        let blobs = BlobStore::new(&dir);
        // A spread of data: a note with a photo, a course with a lesson, a reading session,
        // an assessment attempt, a transcript line, consents.
        let note = crate::notes::create(
            &pool,
            &w.actor,
            crate::notes::NewNote { student_id: w.eli.clone(), body: "Bird feeder".into(), ..Default::default() },
            chrono::NaiveDate::from_ymd_opt(2026, 11, 12).unwrap(),
        )
        .await
        .unwrap();
        let png = include_bytes!("../../../fixtures/uploads/tiny.png");
        crate::attachments::create(&pool, &blobs, &w.actor, "note", &note.id, png, Some("image/png"), None)
            .await
            .unwrap();
        let course = crate::courses::create(
            &pool,
            &w.actor,
            crate::courses::CourseInput {
                title: "Math 5".into(),
                grading_scheme: "points".into(),
                student_ids: vec![w.eli.clone()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let _ = course;
        let aid = crate::assessment::engine::tests::installed_fixture(&pool, &w.actor).await;
        crate::assessment::engine::assign(&pool, &w.actor, &aid, &w.eli).await.unwrap();
        record(&pool, &w.actor, "student_account", PRIVACY_VERSION, Some(&w.eli), json!({})).await.unwrap();
        assert_eq!(consents(&pool, &w.actor).await.unwrap().iter().filter(|c| c.kind == "student_account").count(), 3);
        assert_eq!(blobs.all().unwrap().len(), 1);

        assert!(delete_household(&pool, &blobs, &w.actor, "Wrong name", false).await.is_err());
        let name = crate::household::get(&pool, &w.actor.household_id).await.unwrap().name;
        let student = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(delete_household(&pool, &blobs, &student, &name, false).await.is_err());
        let out = delete_household(&pool, &blobs, &w.actor, &name, false).await.unwrap();
        assert!(out["rows"]["student"].as_u64() == Some(2), "{out}");
        for needle in [&w.actor.household_id, &w.eli, &w.june, &note.id] {
            let left = count_rows_mentioning(&pool, needle).await;
            assert!(left.is_empty(), "rows still mention {needle}: {left:?}");
        }
        assert!(blobs.all().unwrap().is_empty(), "files are gone too");
        let _ = std::fs::remove_dir_all(dir);
    }
}
