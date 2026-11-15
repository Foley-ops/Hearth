//! Automatic backups (PROJECT §9): a daily snapshot of the SQLite file (`VACUUM INTO`) plus a
//! manifest, with attachment blobs copied into a shared, content-addressed `blobs/` folder.
//! Restore previews the difference, takes a safety backup, then copies every table back.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use crate::blobs::BlobStore;
use crate::db::Pool;
use crate::{CoreError, CoreResult};

/// Tables restore leaves alone: migration bookkeeping, who is signed in right now, and connected
/// AI apps (a restore must never bring back a token revoked after the backup; ADR-107).
const KEEP: [&str; 3] = ["_sqlx_migrations", "session", "mcp_connection"];
/// Tables the preview counts.
const COUNTED: [&str; 8] =
    ["student", "schedule_block", "assignment", "submission", "grade", "reading_entry", "attachment", "portfolio_item"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub id: String,
    pub created_at: String,
    pub reason: String,
    pub schema_version: i64,
    pub bytes: u64,
    pub counts: BTreeMap<String, i64>,
    pub blobs: Vec<String>,
}

fn io(e: std::io::Error) -> CoreError {
    CoreError::internal(e)
}

async fn counts(pool: &Pool) -> CoreResult<BTreeMap<String, i64>> {
    let mut out = BTreeMap::new();
    for t in COUNTED {
        // Deleted blocks kept only for their history (ADR-170) are not on the schedule.
        let live = if t == "schedule_block" { " WHERE deleted_at IS NULL" } else { "" };
        let n: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM \"{t}\"{live}")))
            .fetch_one(pool)
            .await?;
        out.insert(t.to_string(), n);
    }
    Ok(out)
}

/// Snapshot the database and blobs into `dir/<id>/`.
pub async fn now(pool: &Pool, blobs: &BlobStore, dir: &Path, reason: &str, at: DateTime<Utc>) -> CoreResult<Info> {
    let id = at.format("%Y%m%dT%H%M%S%.3fZ").to_string().replace('.', "");
    let folder = dir.join(&id);
    std::fs::create_dir_all(&folder).map_err(io)?;
    let db = folder.join("hearth.db");
    sqlx::query("VACUUM INTO ?").bind(db.to_string_lossy().to_string()).execute(pool).await?;
    let hashes: Vec<String> =
        sqlx::query_scalar("SELECT DISTINCT blob_hash FROM attachment ORDER BY blob_hash").fetch_all(pool).await?;
    let shared = dir.join("blobs");
    std::fs::create_dir_all(&shared).map_err(io)?;
    for h in &hashes {
        let target = shared.join(h);
        if !target.exists()
            && let Ok(bytes) = blobs.get(h)
        {
            std::fs::write(&target, bytes).map_err(io)?;
        }
    }
    let info = Info {
        id: id.clone(),
        created_at: at.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        reason: reason.to_string(),
        schema_version: crate::export::schema_version(pool).await?,
        bytes: std::fs::metadata(&db).map_err(io)?.len(),
        counts: counts(pool).await?,
        blobs: hashes,
    };
    std::fs::write(folder.join("manifest.json"), serde_json::to_vec_pretty(&info).map_err(CoreError::internal)?)
        .map_err(io)?;
    Ok(info)
}

/// Backups in `dir`, newest first.
pub fn list(dir: &Path) -> CoreResult<Vec<Info>> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Ok(vec![]) };
    let mut out: Vec<Info> = rd
        .filter_map(|e| e.ok())
        .filter_map(|e| std::fs::read(e.path().join("manifest.json")).ok())
        .filter_map(|b| serde_json::from_slice(&b).ok())
        .collect();
    out.sort_by(|a, b| b.id.cmp(&a.id));
    Ok(out)
}

/// Keep the newest backup of each of the last `keep_daily` days that have one; delete the rest.
/// Blobs no remaining backup refers to are removed too.
pub fn prune(dir: &Path, keep_daily: u32) -> CoreResult<Vec<String>> {
    let all = list(dir)?;
    let mut days: Vec<String> = Vec::new();
    let mut removed = Vec::new();
    for b in &all {
        let day = b.created_at[..10].to_string();
        if days.contains(&day) || days.len() >= keep_daily.max(1) as usize {
            std::fs::remove_dir_all(dir.join(&b.id)).map_err(io)?;
            removed.push(b.id.clone());
        } else {
            days.push(day);
        }
    }
    let live: std::collections::HashSet<String> = list(dir)?.into_iter().flat_map(|b| b.blobs).collect();
    if let Ok(rd) = std::fs::read_dir(dir.join("blobs")) {
        for e in rd.filter_map(|e| e.ok()) {
            if !live.contains(&e.file_name().to_string_lossy().to_string()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    Ok(removed)
}

/// Make today's backup if there isn't one yet, then prune.
pub async fn daily(
    pool: &Pool,
    blobs: &BlobStore,
    dir: &Path,
    keep_daily: u32,
    at: DateTime<Utc>,
) -> CoreResult<Option<Info>> {
    let today: NaiveDate = at.date_naive();
    if list(dir)?.iter().any(|b| b.created_at.starts_with(&today.to_string()) && b.reason == "daily") {
        return Ok(None);
    }
    let info = now(pool, blobs, dir, "daily", at).await?;
    prune(dir, keep_daily)?;
    Ok(Some(info))
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub backup: Info,
    /// table → (now, in the backup)
    pub changes: BTreeMap<String, (i64, i64)>,
    pub can_restore: bool,
    pub problem: Option<String>,
}

fn find(dir: &Path, id: &str) -> CoreResult<Info> {
    list(dir)?.into_iter().find(|b| b.id == id).ok_or_else(|| CoreError::not_found("backup"))
}

pub async fn restore_preview(pool: &Pool, dir: &Path, id: &str) -> CoreResult<Preview> {
    let b = find(dir, id)?;
    let current = counts(pool).await?;
    let here = crate::export::schema_version(pool).await?;
    let problem = (b.schema_version > here)
        .then(|| format!("This backup is from a newer Hearth (schema {}; this one is {here}).", b.schema_version));
    let changes = COUNTED
        .iter()
        .map(|t| (t.to_string(), (current.get(*t).copied().unwrap_or(0), b.counts.get(*t).copied().unwrap_or(0))))
        .collect();
    Ok(Preview { backup: b, changes, can_restore: problem.is_none(), problem })
}

/// Restore backup `id` over the live database. A safety backup is taken first.
pub async fn restore(pool: &Pool, blobs: &BlobStore, dir: &Path, id: &str, at: DateTime<Utc>) -> CoreResult<Info> {
    let p = restore_preview(pool, dir, id).await?;
    if let Some(problem) = p.problem {
        return Err(CoreError::invalid("backup", problem));
    }
    let safety = now(pool, blobs, dir, "before-restore", at).await?;
    let file: PathBuf = dir.join(id).join("hearth.db");
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )
    .fetch_all(pool)
    .await?;
    let mut conn = pool.acquire().await?;
    sqlx::query("PRAGMA foreign_keys = OFF").execute(&mut *conn).await?;
    sqlx::query("ATTACH DATABASE ? AS bk").bind(file.to_string_lossy().to_string()).execute(&mut *conn).await?;
    let result: CoreResult<()> = async {
        sqlx::query("BEGIN").execute(&mut *conn).await?;
        for t in tables.iter().filter(|t| !KEEP.contains(&t.as_str())) {
            let main_cols: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT name FROM pragma_table_info('{t}', 'main') ORDER BY cid"
            )))
            .fetch_all(&mut *conn)
            .await?;
            let bk_cols: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT name FROM pragma_table_info('{t}', 'bk') ORDER BY cid"
            )))
            .fetch_all(&mut *conn)
            .await?;
            sqlx::query(sqlx::AssertSqlSafe(format!("DELETE FROM main.\"{t}\""))).execute(&mut *conn).await?;
            let cols: Vec<String> =
                main_cols.iter().filter(|c| bk_cols.contains(c)).map(|c| format!("\"{c}\"")).collect();
            if cols.is_empty() {
                continue;
            }
            let list = cols.join(", ");
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "INSERT INTO main.\"{t}\" ({list}) SELECT {list} FROM bk.\"{t}\""
            )))
            .execute(&mut *conn)
            .await?;
        }
        // Kept connections whose creator (or household) is not in the backup can never run again
        // (ADR-107) and would leave rows pointing at missing records, which a later export could
        // not import. Remove them.
        sqlx::query(
            "DELETE FROM main.mcp_connection WHERE created_by NOT IN (SELECT id FROM main.app_user)
               OR household_id NOT IN (SELECT id FROM main.household)",
        )
        .execute(&mut *conn)
        .await?;
        sqlx::query("COMMIT").execute(&mut *conn).await?;
        Ok(())
    }
    .await;
    if result.is_err() {
        let _ = sqlx::query("ROLLBACK").execute(&mut *conn).await;
    }
    let _ = sqlx::query("DETACH DATABASE bk").execute(&mut *conn).await;
    sqlx::query("PRAGMA foreign_keys = ON").execute(&mut *conn).await?;
    result?;
    // Bring back any file the restored rows refer to.
    let shared = dir.join("blobs");
    for h in &p.backup.blobs {
        if blobs.get(h).is_err()
            && let Ok(bytes) = std::fs::read(shared.join(h))
        {
            blobs.put(&bytes)?;
        }
    }
    Ok(safety)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scheduler::testkit::week;
    use crate::students::NewStudent;

    fn without_volatile(mut e: crate::export::Export) -> crate::export::Export {
        e.exported_at = String::new();
        e.tables.remove("audit_log");
        e
    }

    #[tokio::test]
    async fn restore_returns_data_to_the_snapshot() {
        // A real database file: VACUUM INTO from an in-memory database stays in memory.
        let root = std::env::temp_dir().join(format!("hearth-backup-{}", crate::ids::new_id()));
        let pool = crate::db::open(&root.join("db")).await.unwrap();
        let w = week(&pool).await;
        std::fs::create_dir_all(root.join("data")).unwrap();
        let blobs = BlobStore::new(&root.join("data"));
        let dir = root.join("backups");
        let png = include_bytes!("../../../../fixtures/uploads/tiny.png");
        let note = crate::notes::create(
            &pool,
            &w.actor,
            crate::notes::NewNote { student_id: w.eli.clone(), body: "Map".into(), ..Default::default() },
            NaiveDate::from_ymd_opt(2026, 11, 12).unwrap(),
        )
        .await
        .unwrap();
        crate::attachments::create(&pool, &blobs, &w.actor, "note", &note.id, png, Some("image/png"), Some("m.png"))
            .await
            .unwrap();
        let t0: DateTime<Utc> = "2026-11-12T06:00:00Z".parse().unwrap();
        let b = daily(&pool, &blobs, &dir, 14, t0).await.unwrap().expect("first daily backup");
        assert!(daily(&pool, &blobs, &dir, 14, t0 + chrono::Duration::hours(3)).await.unwrap().is_none(), "one a day");
        let before = without_volatile(crate::export::snapshot(&pool).await.unwrap());

        // Change things after the backup.
        crate::students::create(
            &pool,
            &w.actor,
            NewStudent { display_name: "Sam".into(), birthdate: "2018-01-01".into(), ..Default::default() },
        )
        .await
        .unwrap();
        sqlx::query("DELETE FROM term_break").execute(&pool).await.unwrap();
        // And lose the blob file.
        let _ = std::fs::remove_dir_all(root.join("data"));
        std::fs::create_dir_all(root.join("data")).unwrap();

        let p = restore_preview(&pool, &dir, &b.id).await.unwrap();
        assert_eq!(p.changes["student"], (3, 2));
        assert!(p.can_restore);
        let safety = restore(&pool, &blobs, &dir, &b.id, t0 + chrono::Duration::hours(5)).await.unwrap();
        assert_eq!(safety.reason, "before-restore");
        let after = without_volatile(crate::export::snapshot(&pool).await.unwrap());
        assert_eq!(before, after);
        assert_eq!(blobs.get(&BlobStore::hash_of(png)).unwrap(), png);
        assert_eq!(list(&dir).unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(root);
    }

    /// S308 (Critique A4): restoring a backup taken before a connection was revoked does not bring
    /// its token back.
    #[tokio::test]
    async fn restore_never_brings_back_a_revoked_connection() {
        use crate::mcp::Transport;
        use crate::mcp::connections::{self, AuthFailure, NewConnection};
        let root = std::env::temp_dir().join(format!("hearth-backup-{}", crate::ids::new_id()));
        let pool = crate::db::open(&root.join("db")).await.unwrap();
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
        std::fs::create_dir_all(root.join("data")).unwrap();
        let blobs = BlobStore::new(&root.join("data"));
        let dir = root.join("backups");
        let t0: DateTime<Utc> = "2026-11-12T06:00:00Z".parse().unwrap();
        let n = |name: &str| NewConnection {
            app_name: name.into(),
            scope: crate::mcp::Scope::Read,
            transport: Transport::Http,
            acknowledge_admin: false,
        };
        let c = connections::create_at(&pool, &actor, n("Desk app"), false, t0).await.unwrap();
        let b = now(&pool, &blobs, &dir, "manual", t0).await.unwrap();
        connections::revoke_at(&pool, &actor, &c.connection.id, t0 + chrono::Duration::hours(1)).await.unwrap();
        let later = connections::create_at(&pool, &actor, n("Later app"), false, t0 + chrono::Duration::hours(2))
            .await
            .unwrap();
        // A second guardian added after the backup makes a connection; the backup has no such user.
        sqlx::query(
            "INSERT INTO app_user (id,household_id,role,display_name,created_at,updated_at)
             VALUES ('u-kim',?,'guardian','Kim',?,?)",
        )
        .bind(&actor.household_id)
        .bind("2026-11-12T08:00:00Z")
        .bind("2026-11-12T08:00:00Z")
        .execute(&pool)
        .await
        .unwrap();
        let kim = crate::auth::Actor { user_id: "u-kim".into(), ..actor.clone() };
        let orphan =
            connections::create_at(&pool, &kim, n("Kim's app"), false, t0 + chrono::Duration::hours(2)).await.unwrap();
        restore(&pool, &blobs, &dir, &b.id, t0 + chrono::Duration::hours(3)).await.unwrap();
        let at = t0 + chrono::Duration::hours(4);
        let r = connections::authenticate_at(&pool, &c.token, Transport::Http, at).await;
        assert!(matches!(r, Err(AuthFailure::Revoked { .. })), "{r:?}");
        // The live table is kept as it is, so a connection made after the backup still works.
        assert!(connections::authenticate_at(&pool, &later.token, Transport::Http, at).await.is_ok());
        // A connection whose creator the backup doesn't have is gone, and no row points nowhere.
        let r = connections::authenticate_at(&pool, &orphan.token, Transport::Http, at).await;
        assert_eq!(r, Err(AuthFailure::Unknown));
        let dangling: Vec<(String, i64, String, i64)> =
            sqlx::query_as("PRAGMA foreign_key_check").fetch_all(&pool).await.unwrap();
        assert!(dangling.is_empty(), "{dangling:?}");
        pool.close().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn prune_keeps_the_newest_per_day() {
        let dir = std::env::temp_dir().join(format!("hearth-prune-{}", crate::ids::new_id()));
        for (id, at) in [
            ("20261110T060000000Z", "2026-11-10T06:00:00Z"),
            ("20261111T060000000Z", "2026-11-11T06:00:00Z"),
            ("20261111T180000000Z", "2026-11-11T18:00:00Z"),
            ("20261112T060000000Z", "2026-11-12T06:00:00Z"),
        ] {
            std::fs::create_dir_all(dir.join(id)).unwrap();
            let info = Info {
                id: id.into(),
                created_at: at.into(),
                reason: "daily".into(),
                schema_version: 12,
                bytes: 1,
                counts: BTreeMap::new(),
                blobs: vec![],
            };
            std::fs::write(dir.join(id).join("manifest.json"), serde_json::to_vec(&info).unwrap()).unwrap();
        }
        let removed = prune(&dir, 2).unwrap();
        assert_eq!(removed, ["20261111T060000000Z", "20261110T060000000Z"]);
        let left: Vec<_> = list(&dir).unwrap().into_iter().map(|b| b.id).collect();
        assert_eq!(left, ["20261112T060000000Z", "20261111T180000000Z"]);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Where and how many: the guardian's choice (settings) over the config file.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub dir: String,
    pub keep_daily: u32,
}

const SETTINGS_KEY: &str = "backup";

pub async fn settings(pool: &Pool, config: &crate::config::Config) -> CoreResult<Settings> {
    let saved: Option<Settings> = crate::settings::get(pool, SETTINGS_KEY).await?;
    let default_dir = if config.backup.dir.trim().is_empty() {
        config.data_dir().join("backups").display().to_string()
    } else {
        config.backup.dir.clone()
    };
    Ok(match saved {
        Some(s) => {
            Settings { dir: if s.dir.trim().is_empty() { default_dir } else { s.dir }, keep_daily: s.keep_daily.max(1) }
        }
        None => Settings { dir: default_dir, keep_daily: config.backup.keep_daily.max(1) },
    })
}

/// Change the destination (an absolute folder Hearth can write to) and/or retention.
pub async fn configure(
    pool: &Pool,
    actor: &crate::auth::Actor,
    dir: Option<String>,
    keep_daily: Option<u32>,
    config: &crate::config::Config,
) -> CoreResult<Settings> {
    actor.require_guardian()?;
    let mut s = settings(pool, config).await?;
    if let Some(d) = dir {
        let p = PathBuf::from(d.trim());
        if !p.is_absolute() {
            return Err(CoreError::invalid("dir", "Choose a full folder path, like D:/Hearth backups"));
        }
        std::fs::create_dir_all(&p).map_err(|e| CoreError::invalid("dir", format!("Hearth can't write there: {e}")))?;
        s.dir = p.display().to_string();
    }
    if let Some(k) = keep_daily {
        if !(1..=365).contains(&k) {
            return Err(CoreError::invalid("keepDaily", "Keep between 1 and 365 daily backups"));
        }
        s.keep_daily = k;
    }
    crate::settings::set(pool, SETTINGS_KEY, &s).await?;
    crate::audit::record(
        pool,
        Some(actor),
        "backup.configure",
        "backup",
        serde_json::json!({ "keepDaily": s.keep_daily }),
    )
    .await?;
    Ok(s)
}

#[cfg(test)]
mod settings_tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    #[tokio::test]
    async fn settings_override_the_config() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let mut config = crate::config::Config::default();
        config.storage.data_dir = std::env::temp_dir().join("hearth-cfg").display().to_string();
        let s = settings(&pool, &config).await.unwrap();
        assert!(s.dir.ends_with("backups"));
        assert_eq!(s.keep_daily, 14);
        let target = std::env::temp_dir().join(format!("hearth-dest-{}", crate::ids::new_id()));
        let s = configure(&pool, &w.actor, Some(target.display().to_string()), Some(30), &config).await.unwrap();
        assert_eq!((s.dir.clone(), s.keep_daily), (target.display().to_string(), 30));
        assert_eq!(settings(&pool, &config).await.unwrap(), s);
        assert!(configure(&pool, &w.actor, Some("relative/path".into()), None, &config).await.is_err());
        assert!(configure(&pool, &w.actor, None, Some(0), &config).await.is_err());
        let _ = std::fs::remove_dir_all(target);
    }
}
