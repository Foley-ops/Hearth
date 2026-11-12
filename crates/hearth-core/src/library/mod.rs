//! Library (v0.2): curated resource and research packs, with a link checker so a dead link is
//! never shown as live.

pub mod linkcheck;
pub mod research;

use serde::{Deserialize, Serialize};

use crate::db::Pool;
use crate::{CoreError, CoreResult};

pub const RESOURCES_FORMAT: &str = "hearth-resources/1";
pub const BUILTIN_RESOURCES: &str = include_str!("../../../../packs/resources/core.json");

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ResourcePack {
    pub format: String,
    pub id: String,
    pub version: String,
    pub title: String,
    pub resources: Vec<ResourceInput>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ResourceInput {
    pub id: String,
    pub name: String,
    pub url: String,
    pub cost: String,
    #[serde(default)]
    pub grades: Option<String>,
    #[serde(default)]
    pub subjects: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub approaches: Vec<String>,
    #[serde(default)]
    pub license: Option<String>,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Resource {
    pub id: String,
    pub pack_id: String,
    pub name: String,
    pub url: String,
    pub description: String,
    pub cost: String,
    pub grades: Option<String>,
    pub subjects_json: String,
    pub formats_json: String,
    pub approaches_json: String,
    pub license: Option<String>,
    pub link_status: String,
    pub link_checked_at: Option<String>,
}

pub fn parse_resources(json: &str) -> CoreResult<ResourcePack> {
    let p: ResourcePack =
        serde_json::from_str(json).map_err(|e| CoreError::invalid("pack", format!("Not a resource pack: {e}")))?;
    if p.format != RESOURCES_FORMAT {
        return Err(CoreError::invalid("pack", format!("Unknown format {}", p.format)));
    }
    for r in &p.resources {
        if !r.url.starts_with("https://") {
            return Err(CoreError::invalid("pack", format!("{}: links must be https", r.name)));
        }
        if r.name.trim().is_empty() || r.description.trim().is_empty() {
            return Err(CoreError::invalid("pack", format!("{}: name and description are required", r.id)));
        }
    }
    Ok(p)
}

/// Upsert a resource pack (link status is kept across reloads).
pub async fn load_resources(pool: &Pool, p: &ResourcePack) -> CoreResult<()> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT INTO pack (id, kind, version, title, manifest_json, enabled, installed_at) VALUES (?1,'resources',?2,?3,?4,1,?5)
         ON CONFLICT(id) DO UPDATE SET version=?2, title=?3, manifest_json=?4",
    )
    .bind(&p.id)
    .bind(&p.version)
    .bind(&p.title)
    .bind(serde_json::json!({ "format": p.format, "id": p.id, "count": p.resources.len() }).to_string())
    .bind(crate::time::now_iso())
    .execute(&mut *tx)
    .await?;
    for r in &p.resources {
        let id = format!("{}:{}", p.id, r.id);
        sqlx::query(
            "INSERT INTO resource (id, pack_id, name, url, description, cost, grades, subjects_json, formats_json, approaches_json, license)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
             ON CONFLICT(id) DO UPDATE SET name=?3, url=?4, description=?5, cost=?6, grades=?7, subjects_json=?8,
               formats_json=?9, approaches_json=?10, license=?11,
               link_status=CASE WHEN resource.url=?4 THEN resource.link_status ELSE 'unchecked' END",
        )
        .bind(&id)
        .bind(&p.id)
        .bind(&r.name)
        .bind(&r.url)
        .bind(&r.description)
        .bind(&r.cost)
        .bind(&r.grades)
        .bind(serde_json::to_string(&r.subjects).map_err(CoreError::internal)?)
        .bind(serde_json::to_string(&r.tags).map_err(CoreError::internal)?)
        .bind(serde_json::to_string(&r.approaches).map_err(CoreError::internal)?)
        .bind(&r.license)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Resources from enabled packs, in pack order.
pub async fn resources(pool: &Pool) -> CoreResult<Vec<Resource>> {
    Ok(sqlx::query_as(
        "SELECT r.* FROM resource r JOIN pack p ON p.id = r.pack_id WHERE p.enabled = 1 ORDER BY r.rowid",
    )
    .fetch_all(pool)
    .await?)
}

pub async fn ensure_builtin(pool: &Pool) -> CoreResult<()> {
    load_resources(pool, &parse_resources(BUILTIN_RESOURCES)?).await?;
    research::ensure_builtin(pool).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;

    #[tokio::test]
    async fn core_pack_has_the_eight_library_entries() {
        let pool = open_in_memory().await.unwrap();
        let list = resources(&pool).await.unwrap();
        let names: Vec<_> = list.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Khan Academy",
                "Easy Peasy All-in-One Homeschool",
                "Singapore Math placement tests",
                "ReadWorks",
                "Project Gutenberg",
                "Open Library",
                "MAP Growth via Homeschool Boss",
                "Let’s Go Learn"
            ]
        );
        let map = list.iter().find(|r| r.name.starts_with("MAP")).unwrap();
        assert_eq!(map.cost, "$60 / season");
        assert_eq!(map.url, "https://homeschoolboss.com/map-growth/");
        assert_eq!(map.link_status, "unchecked", "never shown as live until checked");
        assert!(
            parse_resources(&BUILTIN_RESOURCES.replace("https://www.readworks.org", "http://www.readworks.org"))
                .is_err()
        );
    }
}
