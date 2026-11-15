//! Compliance packs (`packs/compliance/<id>/pack.yaml`, PROJECT §8.12): versioned, source-cited
//! jurisdiction rules. Loading validates a pack and upserts `jurisdiction` and `requirement`.
//! Only `verified: true` packs are selectable; others load as hidden drafts.

use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::db::Pool;
use crate::time::parse_date;
use crate::{CoreError, CoreResult};

/// Packs shipped inside the binary.
pub const BUILTIN: &[(&str, &str)] = &[("us-tx", include_str!("../../../../packs/compliance/us-tx/pack.yaml"))];

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Pack {
    pub jurisdiction: String,
    #[serde(default)]
    pub name: Option<String>,
    pub version: String,
    pub last_verified: String,
    #[serde(default)]
    pub verified: bool,
    /// One plain sentence about what the jurisdiction asks of homeschools.
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub sources: Vec<String>,
    #[serde(default)]
    pub requirements: Vec<Requirement>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Requirement {
    pub id: String,
    pub kind: String,
    pub level: String,
    #[serde(default)]
    pub task: Option<String>,
    #[serde(default)]
    pub rule: Option<String>,
    #[serde(default)]
    pub trigger: Option<Value>,
    #[serde(default)]
    pub template: Option<String>,
    #[serde(default)]
    pub evidence: Vec<String>,
    #[serde(default)]
    pub subjects: Vec<String>,
    /// Time-bound windows come only from the program feed: `{ feed: "us-tx/tefa" }`.
    #[serde(default)]
    pub window: Option<Value>,
    /// Requirement-level sources; the pack's sources apply when absent.
    #[serde(default)]
    pub sources: Vec<String>,
}

const KINDS: [&str; 4] = ["one_time", "annual", "periodic", "continuous"];
const LEVELS: [&str; 3] = ["required", "optional", "recommended"];

fn bad(msg: impl Into<String>) -> CoreError {
    CoreError::invalid("pack", msg)
}

pub fn parse(yaml: &str) -> CoreResult<Pack> {
    let pack: Pack = serde_yaml_ng::from_str(yaml).map_err(|e| bad(format!("Not a valid pack: {e}")))?;
    validate(&pack)?;
    Ok(pack)
}

/// A pack must cite its sources, say when it was verified, and never carry literal program dates.
pub fn validate(p: &Pack) -> CoreResult<()> {
    if p.jurisdiction.trim().is_empty() || p.version.trim().is_empty() {
        return Err(bad("jurisdiction and version are required"));
    }
    parse_date(&p.last_verified).map_err(|_| bad("last_verified must be a date (YYYY-MM-DD)"))?;
    // A verified pack must cite its sources; an unverified draft may not have any yet.
    if p.verified && p.sources.is_empty() {
        return Err(bad("A verified pack must list its sources"));
    }
    if let Some(s) = p.sources.iter().find(|s| !s.starts_with("https://")) {
        return Err(bad(format!("Source must be an https link: {s}")));
    }
    let mut seen = HashSet::new();
    for r in &p.requirements {
        if !seen.insert(r.id.as_str()) {
            return Err(bad(format!("Duplicate requirement id {}", r.id)));
        }
        if !KINDS.contains(&r.kind.as_str()) {
            return Err(bad(format!("{}: unknown kind {}", r.id, r.kind)));
        }
        if !LEVELS.contains(&r.level.as_str()) {
            return Err(bad(format!("{}: unknown level {}", r.id, r.level)));
        }
        if r.task.as_deref().or(r.rule.as_deref()).is_none_or(|t| t.trim().is_empty()) {
            return Err(bad(format!("{}: needs a task or a rule", r.id)));
        }
        if let Some(w) = &r.window {
            let feed = w.get("feed").and_then(Value::as_str);
            let only_feed = w.as_object().is_some_and(|o| o.len() == 1);
            if feed.is_none_or(|f| !f.contains('/')) || !only_feed {
                return Err(bad(format!("{}: a window may only name a program feed (window: {{ feed: … }})", r.id)));
            }
        }
        if let Some(s) = r.sources.iter().find(|s| !s.starts_with("https://")) {
            return Err(bad(format!("{}: source must be an https link: {s}", r.id)));
        }
    }
    Ok(())
}

/// Upsert a validated pack. Requirements removed from the pack are removed here too.
pub async fn upsert(pool: &Pool, p: &Pack) -> CoreResult<()> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT INTO jurisdiction (id, name, pack_version, last_verified, verified, summary, sources_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(id) DO UPDATE SET name=?2, pack_version=?3, last_verified=?4, verified=?5, summary=?6, sources_json=?7",
    )
    .bind(&p.jurisdiction)
    .bind(p.name.clone().unwrap_or_else(|| p.jurisdiction.clone()))
    .bind(&p.version)
    .bind(&p.last_verified)
    .bind(p.verified)
    .bind(&p.summary)
    .bind(serde_json::to_string(&p.sources).map_err(CoreError::internal)?)
    .execute(&mut *tx)
    .await?;
    let keys: Vec<&str> = p.requirements.iter().map(|r| r.id.as_str()).collect();
    let existing: Vec<String> = sqlx::query_scalar("SELECT key FROM requirement WHERE jurisdiction_id=?")
        .bind(&p.jurisdiction)
        .fetch_all(&mut *tx)
        .await?;
    for k in existing.iter().filter(|k| !keys.contains(&k.as_str())) {
        sqlx::query("DELETE FROM requirement WHERE jurisdiction_id=? AND key=?")
            .bind(&p.jurisdiction)
            .bind(k)
            .execute(&mut *tx)
            .await?;
    }
    for r in &p.requirements {
        let title = r.task.clone().or_else(|| r.rule.clone()).unwrap_or_default();
        let body = r.rule.clone().or_else(|| r.task.clone()).unwrap_or_default();
        let sources = if r.sources.is_empty() { &p.sources } else { &r.sources };
        sqlx::query(
            "INSERT INTO requirement (id, jurisdiction_id, key, level, kind, title, body, rule_json, sources_json, last_verified)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(jurisdiction_id, key) DO UPDATE SET level=?4, kind=?5, title=?6, body=?7, rule_json=?8,
               sources_json=?9, last_verified=?10",
        )
        .bind(format!("{}:{}", p.jurisdiction, r.id))
        .bind(&p.jurisdiction)
        .bind(&r.id)
        .bind(&r.level)
        .bind(&r.kind)
        .bind(title)
        .bind(body)
        .bind(serde_json::to_string(r).map_err(CoreError::internal)?)
        .bind(serde_json::to_string(sources).map_err(CoreError::internal)?)
        .bind(&p.last_verified)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn load_str(pool: &Pool, yaml: &str) -> CoreResult<Pack> {
    let p = parse(yaml)?;
    upsert(pool, &p).await?;
    Ok(p)
}

/// Load every `*/pack.yaml` under `dir`. Returns the loaded packs and per-file errors.
pub async fn load_dir(pool: &Pool, dir: &Path) -> CoreResult<(Vec<Pack>, Vec<String>)> {
    let (mut ok, mut errs) = (Vec::new(), Vec::new());
    let Ok(rd) = std::fs::read_dir(dir) else { return Ok((ok, errs)) };
    let mut paths: Vec<_> =
        rd.filter_map(|e| e.ok()).map(|e| e.path().join("pack.yaml")).filter(|p| p.exists()).collect();
    paths.sort();
    for path in paths {
        let text = std::fs::read_to_string(&path).map_err(CoreError::internal)?;
        match load_str(pool, &text).await {
            Ok(p) => ok.push(p),
            Err(e) => errs.push(format!("{}: {e}", path.display())),
        }
    }
    Ok((ok, errs))
}

/// Load the packs compiled into the binary (run at database open).
pub async fn ensure_builtin(pool: &Pool) -> CoreResult<()> {
    for (_, yaml) in BUILTIN {
        load_str(pool, yaml).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;

    const VALID: &str = r#"
jurisdiction: US-ZZ
name: Example State
version: 2026.11.0
last_verified: 2026-11-12
verified: false
sources:
  - https://example.org/homeschool
requirements:
  - id: zz-notice
    kind: annual
    level: required
    task: "File a notice of intent"
  - id: zz-program
    kind: annual
    level: optional
    task: "Program application window"
    window: { feed: us-zz/program }
"#;

    #[tokio::test]
    async fn loads_a_valid_pack_as_a_hidden_draft() {
        let pool = open_in_memory().await.unwrap();
        let p = load_str(&pool, VALID).await.unwrap();
        assert_eq!(p.requirements.len(), 2);
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM requirement WHERE jurisdiction_id='US-ZZ'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(n, 2);
        let picker = super::super::selectable_jurisdictions(&pool).await.unwrap();
        assert!(picker.iter().all(|j| j.id != "US-ZZ"), "unverified packs are never selectable");
        // Reloading with a requirement removed removes it.
        let fewer = VALID.split("  - id: zz-program").next().unwrap();
        load_str(&pool, fewer).await.unwrap();
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM requirement WHERE jurisdiction_id='US-ZZ'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(n, 1);
        // Verified → selectable.
        load_str(&pool, &VALID.replace("verified: false", "verified: true")).await.unwrap();
        let picker = super::super::selectable_jurisdictions(&pool).await.unwrap();
        assert!(picker.iter().any(|j| j.id == "US-ZZ" && j.name == "Example State"));
    }

    /// The real shipped Texas pack loads at database open and is the selectable jurisdiction.
    #[tokio::test]
    async fn texas_pack_loads() {
        let pool = open_in_memory().await.unwrap();
        let rows: Vec<(String, String, String)> =
            sqlx::query_as("SELECT key, level, kind FROM requirement WHERE jurisdiction_id='US-TX' ORDER BY key")
                .fetch_all(&pool)
                .await
                .unwrap();
        let keys: Vec<_> = rows.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(
            keys,
            ["rec-attendance-log", "tx-bona-fide-curriculum", "tx-tefa-application", "tx-withdrawal-letter"]
        );
        assert!(rows.contains(&("tx-tefa-application".into(), "optional".into(), "annual".into())));
        let (verified, last): (bool, String) =
            sqlx::query_as("SELECT verified, last_verified FROM jurisdiction WHERE id='US-TX'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(verified);
        assert_eq!(last, "2026-11-12");
        let p = parse(BUILTIN[0].1).unwrap();
        let tefa = p.requirements.iter().find(|r| r.id == "tx-tefa-application").unwrap();
        assert_eq!(tefa.window.as_ref().unwrap()["feed"], "us-tx/tefa");
        let curriculum = p.requirements.iter().find(|r| r.id == "tx-bona-fide-curriculum").unwrap();
        assert_eq!(curriculum.subjects, ["reading", "spelling", "grammar", "mathematics", "good_citizenship"]);
        assert!(p.sources.iter().any(|s| s.contains("tea.texas.gov")));
        let picker = super::super::selectable_jurisdictions(&pool).await.unwrap();
        assert_eq!(picker.iter().map(|j| j.name.as_str()).collect::<Vec<_>>(), ["Texas"]);
    }

    /// S208: the five state drafts load as hidden drafts; only Texas is ever offered. The drafts
    /// now hold researched requirements for a maintainer to check (docs/review/STATE_PACKS_REVIEW.md),
    /// and none may be marked verified here: only a maintainer does that.
    #[tokio::test]
    async fn drafts_never_appear_in_the_picker() {
        let pool = open_in_memory().await.unwrap();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/compliance/_drafts");
        let (loaded, errors) = load_dir(&pool, &dir).await.unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        let ids: Vec<_> = loaded.iter().map(|p| p.jurisdiction.as_str()).collect();
        assert_eq!(ids, ["US-CA", "US-FL", "US-NY", "US-OH", "US-PA"]);
        for p in &loaded {
            assert!(!p.verified, "{} is a draft", p.jurisdiction);
            assert!(p.version.ends_with("-draft"), "{}: a draft's version says so", p.jurisdiction);
            assert!(!p.requirements.is_empty(), "{}", p.jurisdiction);
            // Every requirement cites an official source: its own, or the pack's.
            for r in &p.requirements {
                let cited = if r.sources.is_empty() { &p.sources } else { &r.sources };
                assert!(!cited.is_empty(), "{}: {} cites no source", p.jurisdiction, r.id);
            }
        }
        let verified: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM jurisdiction WHERE verified=1 AND id != 'US-TX'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(verified, 0);
        let picker = super::super::selectable_jurisdictions(&pool).await.unwrap();
        assert_eq!(picker.iter().map(|j| j.id.as_str()).collect::<Vec<_>>(), ["US-TX"]);
    }

    #[test]
    fn rejects_bad_packs() {
        let no_sources = VALID.replace("sources:\n  - https://example.org/homeschool\n", "");
        assert!(parse(&no_sources).is_ok(), "an unverified draft may lack sources");
        let verified_no_sources = no_sources.replace("verified: false", "verified: true");
        assert!(parse(&verified_no_sources).unwrap_err().to_string().contains("sources"));
        assert!(parse(&VALID.replace("https://example.org", "http://example.org")).is_err());
        assert!(
            parse(&VALID.replace("kind: annual\n    level: required", "kind: weekly\n    level: required")).is_err()
        );
        // Literal dates in a window are refused: windows come from the program feed.
        let dated = VALID.replace("window: { feed: us-zz/program }", "window: { opens: 2027-02-04 }");
        assert!(parse(&dated).is_err());
        let both =
            VALID.replace("window: { feed: us-zz/program }", "window: { feed: us-zz/program, closes: 2027-03-31 }");
        assert!(parse(&both).is_err());
        assert!(parse(&VALID.replace("last_verified: 2026-11-12", "last_verified: soon")).is_err());
    }
}
