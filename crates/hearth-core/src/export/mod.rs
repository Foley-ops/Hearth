//! Export and import in open formats (PROJECT §B, export): `hearth-export-<date>.zip` holds
//! `export.json` (`hearth-export/1`: every table keyed by name, plus the schema version) and
//! `blobs/<hash>` for every attachment. CSV export writes one file per table.

pub mod scope;

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use zip::write::SimpleFileOptions;

use crate::auth::Actor;
use crate::blobs::BlobStore;
use crate::db::Pool;
use crate::{CoreError, CoreResult, audit};

pub mod csv;

pub const FORMAT: &str = "hearth-export/1";

/// A blob in an export: (sha256 hash, bytes).
type Blob = (String, Vec<u8>);

/// Tables never exported: migration bookkeeping and sign-in sessions.
const SKIP: [&str; 2] = ["_sqlx_migrations", "session"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Export {
    pub format: String,
    pub schema_version: i64,
    pub exported_at: String,
    pub tables: BTreeMap<String, Vec<Value>>,
}

async fn tables(pool: &Pool) -> CoreResult<Vec<String>> {
    let all: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )
    .fetch_all(pool)
    .await?;
    Ok(all.into_iter().filter(|t| !SKIP.contains(&t.as_str())).collect())
}

async fn columns(pool: &Pool, table: &str) -> CoreResult<Vec<String>> {
    let sql = format!("SELECT name FROM pragma_table_info('{table}') ORDER BY cid");
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(sql)).fetch_all(pool).await?)
}

fn ident(name: &str) -> CoreResult<&str> {
    if name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !name.is_empty() {
        Ok(name)
    } else {
        Err(CoreError::invalid("table", format!("Unexpected name {name}")))
    }
}

pub async fn schema_version(pool: &Pool) -> CoreResult<i64> {
    Ok(sqlx::query_scalar("SELECT COALESCE(MAX(version), 0) FROM _sqlx_migrations").fetch_one(pool).await?)
}

/// Every row of every table (the whole database), as JSON produced by SQLite itself.
pub async fn snapshot(pool: &Pool) -> CoreResult<Export> {
    snapshot_scoped(pool, None).await
}

/// One household's rows (plus the shared catalogs): what that household may export.
pub async fn snapshot_household(pool: &Pool, household_id: &str) -> CoreResult<Export> {
    snapshot_scoped(pool, Some(household_id)).await
}

async fn snapshot_scoped(pool: &Pool, household: Option<&str>) -> CoreResult<Export> {
    let households: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM household").fetch_one(pool).await?;
    let mut out = BTreeMap::new();
    for t in tables(pool).await? {
        let t = ident(&t)?.to_string();
        let cols = columns(pool, &t).await?;
        // A desktop Hearth has one household: its global settings are its own.
        let scope = match household {
            Some(_) if t == "setting" && households <= 1 => None,
            Some(_) => scope::rule(&t, cols.iter().any(|c| c == "household_id")).map_err(CoreError::Internal)?,
            None => None,
        };
        let pairs: Vec<String> = cols.iter().map(|c| format!("'{c}', \"{c}\"")).collect();
        let order = if cols.iter().any(|c| c == "id") { "ORDER BY id" } else { "ORDER BY rowid" };
        // Calendar and community sign-in tokens and app passwords stay on this machine.
        let mut wheres: Vec<String> = Vec::new();
        if t == "setting" {
            wheres.push(
                "key NOT LIKE 'calendar_account:%' AND key NOT LIKE 'community_session:%' AND key NOT LIKE 'community_first_seen:%'".into(),
            );
        }
        wheres.extend(scope);
        let only = if wheres.is_empty() { String::new() } else { format!("WHERE {}", wheres.join(" AND ")) };
        let sql = format!(
            "SELECT COALESCE(json_group_array(json(o)), '[]') FROM (SELECT json_object({}) AS o FROM \"{t}\" {only} {order})",
            pairs.join(", ")
        );
        let json: String =
            sqlx::query_scalar(sqlx::AssertSqlSafe(sql)).bind(household.unwrap_or("")).fetch_one(pool).await?;
        out.insert(t, serde_json::from_str(&json).map_err(CoreError::internal)?);
    }
    Ok(Export {
        format: FORMAT.into(),
        schema_version: schema_version(pool).await?,
        exported_at: crate::time::now_iso(),
        tables: out,
    })
}

/// The export zip: `export.json` and `blobs/<hash>`.
pub async fn export_zip(pool: &Pool, blobs: &BlobStore, actor: &Actor) -> CoreResult<Vec<u8>> {
    actor.require_guardian()?;
    let snap = snapshot_household(pool, &actor.household_id).await?;
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let z = |e: zip::result::ZipError| CoreError::internal(e);
    zip.start_file("export.json", opts).map_err(z)?;
    zip.write_all(&serde_json::to_vec_pretty(&snap).map_err(CoreError::internal)?).map_err(CoreError::internal)?;
    let mut hashes: Vec<&str> = snap
        .tables
        .get("attachment")
        .into_iter()
        .flatten()
        .filter_map(|r| r.get("blob_hash").and_then(Value::as_str))
        .collect();
    hashes.sort();
    hashes.dedup();
    for h in hashes {
        if let Ok(bytes) = blobs.get(h) {
            zip.start_file(format!("blobs/{h}"), opts).map_err(z)?;
            zip.write_all(&bytes).map_err(CoreError::internal)?;
        }
    }
    let bytes = zip.finish().map_err(z)?.into_inner();
    audit::record(pool, Some(actor), "export.json", "household", serde_json::json!({ "bytes": bytes.len() })).await?;
    Ok(bytes)
}

fn read_zip(bytes: &[u8]) -> CoreResult<(Export, Vec<Blob>)> {
    let bad = |m: String| CoreError::invalid("file", m);
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| bad(format!("Not a Hearth export: {e}")))?;
    let mut json = Vec::new();
    zip.by_name("export.json")
        .map_err(|_| bad("export.json is missing".into()))?
        .read_to_end(&mut json)
        .map_err(CoreError::internal)?;
    let export: Export = serde_json::from_slice(&json).map_err(|e| bad(format!("export.json is not valid: {e}")))?;
    if export.format != FORMAT {
        return Err(bad(format!("Unknown export format {}", export.format)));
    }
    let mut blobs = Vec::new();
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).map_err(CoreError::internal)?;
        let name = f.name().map(|n| n.to_string()).unwrap_or_default();
        if let Some(h) = name.strip_prefix("blobs/").map(str::to_string) {
            let mut b = Vec::new();
            f.read_to_end(&mut b).map_err(CoreError::internal)?;
            blobs.push((h, b));
        }
    }
    Ok((export, blobs))
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub format: String,
    pub schema_version: i64,
    pub exported_at: String,
    pub counts: BTreeMap<String, usize>,
    pub blobs: usize,
    /// Reasons the import cannot go ahead, or rows that already exist and will be kept as they are.
    pub conflicts: Vec<String>,
    pub can_apply: bool,
}

async fn household_count(pool: &Pool) -> CoreResult<i64> {
    Ok(sqlx::query_scalar("SELECT COUNT(*) FROM household").fetch_one(pool).await?)
}

pub async fn preview(pool: &Pool, bytes: &[u8]) -> CoreResult<Preview> {
    let (export, blobs) = read_zip(bytes)?;
    let mut conflicts = Vec::new();
    let here = schema_version(pool).await?;
    if export.schema_version > here {
        conflicts.push(format!(
            "The export is from a newer Hearth (schema {}; this one is {here}). Update Hearth first.",
            export.schema_version
        ));
    }
    if household_count(pool).await? > 0 {
        conflicts.push("This install already has a household. Import into a fresh install.".into());
    }
    let known = tables(pool).await?;
    for t in export.tables.keys().filter(|t| !known.contains(t)) {
        conflicts.push(format!("Unknown table {t} will be skipped"));
    }
    let can_apply = export.schema_version <= here && household_count(pool).await? == 0;
    Ok(Preview {
        format: export.format,
        schema_version: export.schema_version,
        exported_at: export.exported_at,
        counts: export.tables.iter().map(|(k, v)| (k.clone(), v.len())).collect(),
        blobs: blobs.len(),
        conflicts,
        can_apply,
    })
}

/// Restore an export into an install with no household yet. Rows that already exist (built-in
/// templates and packs) are kept.
pub async fn apply(pool: &Pool, blobs: &BlobStore, bytes: &[u8]) -> CoreResult<BTreeMap<String, u64>> {
    let p = preview(pool, bytes).await?;
    if !p.can_apply {
        return Err(CoreError::invalid("file", p.conflicts.join(" ")));
    }
    let (export, files) = read_zip(bytes)?;
    for (hash, data) in &files {
        let got = blobs.put(data)?;
        if &got != hash {
            return Err(CoreError::invalid("file", format!("blob {hash} does not match its contents")));
        }
    }
    let known = tables(pool).await?;
    // Work out every statement first: the connection below is the pool's only one in tests.
    let mut plan = Vec::new();
    for (t, rows) in &export.tables {
        if !known.contains(t) || rows.is_empty() {
            continue;
        }
        let t = ident(t)?.to_string();
        let cols = columns(pool, &t).await?;
        plan.push((t, cols, rows));
    }
    let mut conn = pool.acquire().await?;
    sqlx::query("PRAGMA foreign_keys = OFF").execute(&mut *conn).await?;
    let result: CoreResult<BTreeMap<String, u64>> = async {
        sqlx::query("BEGIN").execute(&mut *conn).await?;
        let mut inserted = BTreeMap::new();
        for (t, cols, rows) in &plan {
            let extract: Vec<String> = cols.iter().map(|c| format!("json_extract(value, '$.\"{c}\"')")).collect();
            let quoted: Vec<String> = cols.iter().map(|c| format!("\"{c}\"")).collect();
            let sql = format!(
                "INSERT OR IGNORE INTO \"{t}\" ({}) SELECT {} FROM json_each(?)",
                quoted.join(", "),
                extract.join(", ")
            );
            let n = sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(serde_json::to_string(rows).map_err(CoreError::internal)?)
                .execute(&mut *conn)
                .await?
                .rows_affected();
            inserted.insert(t.clone(), n);
        }
        // Connected AI apps come across for the AI log (their names), but their tokens never come
        // alive on another machine: every imported connection is revoked (ADR-107).
        sqlx::query("UPDATE mcp_connection SET revoked_at=? WHERE revoked_at IS NULL")
            .bind(crate::time::now_iso())
            .execute(&mut *conn)
            .await?;
        let problems: Vec<(String, i64, String, i64)> =
            sqlx::query_as("PRAGMA foreign_key_check").fetch_all(&mut *conn).await.unwrap_or_default();
        if !problems.is_empty() {
            return Err(CoreError::invalid("file", format!("{} rows refer to missing records", problems.len())));
        }
        sqlx::query("COMMIT").execute(&mut *conn).await?;
        Ok(inserted)
    }
    .await;
    if result.is_err() {
        let _ = sqlx::query("ROLLBACK").execute(&mut *conn).await;
    }
    sqlx::query("PRAGMA foreign_keys = ON").execute(&mut *conn).await?;
    result
}

#[cfg(test)]
mod scope_tests {
    use super::*;

    /// Every table has a household scope rule (or is a shared catalog), so none can leak.
    #[tokio::test]
    async fn every_table_has_a_scope_rule() {
        let pool = crate::db::open_in_memory().await.unwrap();
        for t in tables(&pool).await.unwrap() {
            let cols = columns(&pool, &t).await.unwrap();
            scope::rule(&t, cols.iter().any(|c| c == "household_id")).unwrap();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    fn strip_volatile(mut e: Export) -> Export {
        e.exported_at = String::new();
        // Audit entries record the export itself.
        e.tables.remove("audit_log");
        // Built-in packs record when this install loaded them.
        for row in e.tables.get_mut("pack").into_iter().flatten() {
            row["installed_at"] = Value::Null;
        }
        e
    }

    #[tokio::test]
    async fn round_trip_is_identical_except_timestamps() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let dir = std::env::temp_dir().join(format!("hearth-export-{}", crate::ids::new_id()));
        let blobs = BlobStore::new(&dir.join("a"));
        let png = include_bytes!("../../../../fixtures/uploads/tiny.png");
        let book = crate::books::create(
            &pool,
            &w.actor,
            crate::books::BookInput { title: "Heidi".into(), kind: "reading".into(), ..Default::default() },
        )
        .await
        .unwrap();
        let entry = crate::books::reading::start(
            &pool,
            &w.actor,
            crate::books::reading::StartInput {
                student_id: w.eli.clone(),
                book_id: book.id,
                started_on: "2026-11-02".into(),
                read_together: false,
            },
        )
        .await
        .unwrap();
        crate::attachments::create(
            &pool,
            &blobs,
            &w.actor,
            "reading_entry",
            &entry.id,
            png,
            Some("image/png"),
            Some("p.png"),
        )
        .await
        .unwrap();
        let zip = export_zip(&pool, &blobs, &w.actor).await.unwrap();
        let first = snapshot(&pool).await.unwrap();
        assert!(first.tables["student"].len() == 2 && first.tables["attachment"].len() == 1);
        assert!(!first.tables.contains_key("session"));

        // A fresh install: preview, then apply.
        let fresh = open_in_memory().await.unwrap();
        let blobs2 = BlobStore::new(&dir.join("b"));
        let p = preview(&fresh, &zip).await.unwrap();
        assert!(p.can_apply, "{:?}", p.conflicts);
        assert_eq!(p.counts["student"], 2);
        assert_eq!(p.blobs, 1);
        apply(&fresh, &blobs2, &zip).await.unwrap();
        let second = snapshot(&fresh).await.unwrap();
        assert_eq!(strip_volatile(first), strip_volatile(second));
        assert_eq!(blobs2.get(&BlobStore::hash_of(png)).unwrap(), png);

        // A second import into the now-populated install is refused.
        let p = preview(&fresh, &zip).await.unwrap();
        assert!(!p.can_apply);
        assert!(apply(&fresh, &blobs2, &zip).await.is_err());
        // Students cannot export.
        let eli = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(export_zip(&pool, &blobs, &eli).await.is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// COLLEGE_PREP §6: the Addendum 2 tables (so far `transcript_meta`, a transcript line with a
    /// file, and a college target with a requirement row and a link) are in the household's export
    /// and only there, survive a round trip into a fresh install, and go with the household when it
    /// is deleted. S383 adds the goal rows.
    #[tokio::test]
    async fn addendum_2_tables_export_and_scope() {
        use crate::grading::transcript;
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let (_, b) = crate::testutil::guardian(&pool).await;
        let b_kid = crate::students::create(
            &pool,
            &b,
            crate::students::NewStudent {
                display_name: "Wren".into(),
                birthdate: "2012-04-01".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .id;
        let dir = std::env::temp_dir().join(format!("hearth-export-a2-{}", crate::ids::new_id()));
        let blobs = BlobStore::new(&dir.join("a"));
        let pdf = include_bytes!("../../../../fixtures/uploads/tiny.pdf");
        let png = include_bytes!("../../../../fixtures/uploads/tiny.png");
        // Each household: a transcript_meta row, a high-school line and a file on it, and a college
        // target with an area row that the line counts toward.
        let mut seeded = vec![];
        let mut college = vec![];
        for (actor, student, gpa, bytes, mime) in
            [(&w.actor, &w.eli, "3.71", &pdf[..], "application/pdf"), (&b, &b_kid, "3.20", &png[..], "image/png")]
        {
            sqlx::query(
                "INSERT INTO transcript_meta (student_id, household_id, gpa, gpa_scale, grading_scale, updated_at)
                 VALUES ($1, $2, $3, 'unweighted, 4.0 scale', 'A 90–100 · B 80–89', $4)",
            )
            .bind(student)
            .bind(&actor.household_id)
            .bind(gpa)
            .bind(crate::time::now_iso())
            .execute(&pool)
            .await
            .unwrap();
            let line = transcript::upsert(
                &pool,
                actor,
                transcript::EntryInput {
                    student_id: student.clone(),
                    school_year: "2025–26".into(),
                    title: "Algebra I".into(),
                    counts_for_hs: Some(true),
                    syllabus: Some(format!("Syllabus of {gpa}")),
                    ..Default::default()
                },
            )
            .await
            .unwrap()
            .id;
            let file = crate::attachments::create(
                &pool,
                &blobs,
                actor,
                "transcript_entry",
                &line,
                bytes,
                Some(mime),
                Some("syllabus"),
            )
            .await
            .unwrap()
            .id;
            let target = crate::college::save(
                &pool,
                actor,
                crate::college::SaveInput {
                    target: crate::college::TargetInput {
                        student_id: student.clone(),
                        name: format!("Target of {gpa}"),
                        source_url: "https://admissions.example.edu".into(),
                        checked_on: "2026-11-30".into(),
                        ..Default::default()
                    },
                    requirements: vec![crate::college::RequirementInput {
                        kind: "area".into(),
                        area: Some("mathematics".into()),
                        required_units: Some(4.0),
                        ..Default::default()
                    }],
                },
                chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
            )
            .await
            .unwrap();
            let req = target.requirements[0].id.clone();
            let link = crate::college::link(
                &pool,
                actor,
                crate::college::LinkInput {
                    requirement_id: req.clone(),
                    transcript_entry_id: Some(line.clone()),
                    ..Default::default()
                },
            )
            .await
            .unwrap()
            .id;
            college.push((target.target.id, req, link));
            // The child's own goals, saved by the child (S383).
            let kid = crate::auth::Actor {
                role: crate::auth::Role::Student,
                student_id: Some(student.clone()),
                ..actor.clone()
            };
            crate::goals::set_mine(
                &pool,
                &kid,
                crate::goals::GoalInput { colleges: format!("Goal college of {gpa}"), after_school: "A trade".into() },
            )
            .await
            .unwrap();
            seeded.push((line, file));
        }
        let ((a_target, a_req, a_link), (b_target, b_req, b_link)) = (college[0].clone(), college[1].clone());
        let ((a_line, a_file), (b_line, b_file)) = (seeded[0].clone(), seeded[1].clone());
        let ids = |rows: &Vec<Value>, key: &str| -> Vec<String> {
            let mut v: Vec<String> = rows.iter().map(|r| r[key].as_str().unwrap_or_default().to_string()).collect();
            v.sort();
            v
        };

        // A's export holds exactly A's rows (and A's file, not B's).
        let zip = export_zip(&pool, &blobs, &w.actor).await.unwrap();
        let (export, files) = read_zip(&zip).unwrap();
        let t = &export.tables;
        assert_eq!(ids(&t["transcript_meta"], "student_id"), std::slice::from_ref(&w.eli));
        assert_eq!(t["transcript_meta"][0]["gpa"], "3.71");
        assert_eq!(ids(&t["transcript_entry"], "id"), std::slice::from_ref(&a_line));
        assert_eq!(t["transcript_entry"][0]["syllabus"], "Syllabus of 3.71");
        let line_files: Vec<Value> =
            t["attachment"].iter().filter(|r| r["owner_type"] == "transcript_entry").cloned().collect();
        assert_eq!(ids(&line_files, "id"), std::slice::from_ref(&a_file));
        assert_eq!(line_files[0]["owner_id"], a_line.as_str());
        assert_eq!(ids(&t["college_target"], "id"), std::slice::from_ref(&a_target));
        assert_eq!(t["college_target"][0]["name"], "Target of 3.71");
        assert_eq!(ids(&t["college_requirement"], "id"), std::slice::from_ref(&a_req));
        assert_eq!(ids(&t["college_link"], "id"), std::slice::from_ref(&a_link));
        assert_eq!(t["college_link"][0]["transcript_entry_id"], a_line.as_str());
        assert_eq!(ids(&t["student_goal"], "student_id"), std::slice::from_ref(&w.eli));
        assert_eq!(t["student_goal"][0]["colleges"], "Goal college of 3.71");
        assert_eq!(t["student_goal"][0]["household_id"], w.actor.household_id.as_str());
        let text = serde_json::to_string(&export).unwrap();
        for b_mark in [&b_line, &b_file, &b_kid, &b.household_id, &b_target, &b_req, &b_link] {
            assert!(!text.contains(b_mark.as_str()), "A's export holds B's {b_mark}");
        }
        assert!(!text.contains("3.20"));
        let names: Vec<&str> = files.iter().map(|(h, _)| h.as_str()).collect();
        assert!(names.contains(&BlobStore::hash_of(pdf).as_str()));
        assert!(!names.contains(&BlobStore::hash_of(png).as_str()), "B's file is not in A's export");

        // A round trip into a fresh install keeps them.
        let fresh = open_in_memory().await.unwrap();
        let blobs2 = BlobStore::new(&dir.join("b"));
        apply(&fresh, &blobs2, &zip).await.unwrap();
        let back = snapshot(&fresh).await.unwrap();
        for table in [
            "transcript_meta",
            "transcript_entry",
            "attachment",
            "college_target",
            "college_requirement",
            "college_link",
            "student_goal",
        ] {
            assert_eq!(back.tables[table], export.tables[table], "{table} after the round trip");
        }
        assert_eq!(blobs2.get(&BlobStore::hash_of(pdf)).unwrap(), pdf);

        // Deleting household A removes its rows; B's stay.
        let name = crate::household::get(&pool, &w.actor.household_id).await.unwrap().name;
        crate::privacy::delete_household(&pool, &blobs, &w.actor, &name, false).await.unwrap();
        let left = snapshot(&pool).await.unwrap();
        assert_eq!(ids(&left.tables["transcript_meta"], "student_id"), std::slice::from_ref(&b_kid));
        assert_eq!(ids(&left.tables["transcript_entry"], "id"), std::slice::from_ref(&b_line));
        assert_eq!(ids(&left.tables["attachment"], "id"), std::slice::from_ref(&b_file));
        assert_eq!(ids(&left.tables["college_target"], "id"), std::slice::from_ref(&b_target));
        assert_eq!(ids(&left.tables["college_requirement"], "id"), std::slice::from_ref(&b_req));
        assert_eq!(ids(&left.tables["college_link"], "id"), std::slice::from_ref(&b_link));
        assert_eq!(ids(&left.tables["student_goal"], "student_id"), std::slice::from_ref(&b_kid));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// S308: an imported connection keeps its name but its token is revoked.
    #[tokio::test]
    async fn imported_connections_are_revoked() {
        use crate::mcp::Transport;
        use crate::mcp::connections::{self, AuthFailure, NewConnection};
        let pool = open_in_memory().await.unwrap();
        let (_, user) = crate::auth::users::setup_guardian(
            &pool,
            crate::auth::users::SetupGuardian {
                guardian_name: "Sam".into(),
                login: "sam".into(),
                password: "correct horse battery".into(),
                household_name: "Home".into(),
                jurisdiction_id: "US-TX".into(),
                timezone: "America/Chicago".into(),
            },
        )
        .await
        .unwrap();
        let actor = user.actor().unwrap();
        let n = NewConnection {
            app_name: "Desk app".into(),
            scope: crate::mcp::Scope::Read,
            transport: Transport::Http,
            acknowledge_admin: false,
        };
        let c = connections::create_at(&pool, &actor, n, false, crate::time::now_utc()).await.unwrap();
        let dir = std::env::temp_dir().join(format!("hearth-export-{}", crate::ids::new_id()));
        let zip = export_zip(&pool, &BlobStore::new(&dir.join("a")), &actor).await.unwrap();
        let fresh = open_in_memory().await.unwrap();
        apply(&fresh, &BlobStore::new(&dir.join("b")), &zip).await.unwrap();
        let name: String = sqlx::query_scalar("SELECT app_name FROM mcp_connection").fetch_one(&fresh).await.unwrap();
        assert_eq!(name, "Desk app");
        let r = connections::authenticate_at(&fresh, &c.token, Transport::Http, crate::time::now_utc()).await;
        assert!(matches!(r, Err(AuthFailure::Revoked { .. })), "{r:?}");
        assert!(connections::list(&fresh, &actor).await.unwrap().is_empty());
        // The original install is untouched.
        assert!(connections::authenticate_at(&pool, &c.token, Transport::Http, crate::time::now_utc()).await.is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }
}
