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

impl Resource {
    /// With `[library] link_check` off, a stored result is stale (an install upgraded from a
    /// version that checked on its own keeps whatever the last run found), so the link is reported
    /// as not checked: it reads "Link not checked yet" and can be opened.
    pub fn forget_link_check(&mut self) {
        self.link_status = "unchecked".into();
        self.link_checked_at = None;
    }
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

/// Upsert a resource pack (link status is kept across reloads). `owner` None is a built-in
/// catalog, shared by every household; a plugin's resources go into the installing household's
/// catalog (ADR-177) and never replace another household's rows or a built-in.
pub async fn load_resources(
    pool: &Pool,
    p: &ResourcePack,
    owner: Option<&crate::plugins::Owner<'_>>,
) -> CoreResult<()> {
    // A plugin's resources come as the sub-pack '<plugin id>#resources' and get namespaced ids
    // ('<plugin id>/resource/<key>', Plugin API v1 §4); built-in catalogs keep '<pack>:<key>'.
    let pack_id = owner.map(|o| o.sub_pack("resources")).unwrap_or_else(|| p.id.clone());
    let household = owner.map(|o| o.household);
    let mut tx = pool.begin().await?;
    let n = sqlx::query(
        "INSERT INTO pack (id, kind, version, title, manifest_json, enabled, installed_at, household_id)
         VALUES (?1,'resources',?2,?3,?4,1,?5,?6)
         ON CONFLICT(id) DO UPDATE SET version=?2, title=?3, manifest_json=?4, household_id=?6
         WHERE pack.household_id IS NOT DISTINCT FROM ?6 OR (pack.household_id IS NULL AND instr(pack.id, '#') > 0)",
    )
    .bind(&pack_id)
    .bind(&p.version)
    .bind(&p.title)
    .bind(serde_json::json!({ "format": p.format, "id": pack_id, "count": p.resources.len() }).to_string())
    .bind(crate::time::now_iso())
    .bind(household)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if n == 0 {
        return Err(CoreError::Conflict(format!("{pack_id} is already in use")));
    }
    for r in &p.resources {
        let id = match owner {
            Some(o) => o.id("resource", &r.id),
            None => format!("{}:{}", p.id, r.id),
        };
        let n = sqlx::query(
            "INSERT INTO resource (id, pack_id, name, url, description, cost, grades, subjects_json, formats_json, approaches_json, license, source_pack_id, household_id)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
             ON CONFLICT(id) DO UPDATE SET name=?3, url=?4, description=?5, cost=?6, grades=?7, subjects_json=?8,
               formats_json=?9, approaches_json=?10, license=?11, household_id=?13,
               link_status=CASE WHEN resource.url=?4 THEN resource.link_status ELSE 'unchecked' END
             WHERE resource.household_id IS NOT DISTINCT FROM ?13 OR (resource.household_id IS NULL AND resource.source_pack_id IS NOT NULL)",
        )
        .bind(&id)
        .bind(&pack_id)
        .bind(&r.name)
        .bind(&r.url)
        .bind(&r.description)
        .bind(&r.cost)
        .bind(&r.grades)
        .bind(serde_json::to_string(&r.subjects).map_err(CoreError::internal)?)
        .bind(serde_json::to_string(&r.tags).map_err(CoreError::internal)?)
        .bind(serde_json::to_string(&r.approaches).map_err(CoreError::internal)?)
        .bind(&r.license)
        .bind(owner.map(|o| o.plugin))
        .bind(household)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if n == 0 {
            return Err(CoreError::Conflict(format!("{id} is already in use")));
        }
    }
    tx.commit().await?;
    Ok(())
}

/// The resources a household sees (ADR-177), from enabled packs, in pack order: the shared
/// built-in catalog and its own packs' resources while it has them enabled. Another household's
/// never show.
pub async fn resources(pool: &Pool, household_id: &str) -> CoreResult<Vec<Resource>> {
    Ok(sqlx::query_as(
        "SELECT r.* FROM resource r JOIN pack p ON p.id = r.pack_id WHERE p.enabled = 1
         AND (r.household_id IS NULL OR r.household_id = ?1)
         AND (r.source_pack_id IS NULL OR r.source_pack_id IN (SELECT plugin_id FROM active_install WHERE household_id = ?1))
         ORDER BY r.rowid",
    )
    .bind(household_id)
    .fetch_all(pool)
    .await?)
}

/// Is this resource one the household sees?
async fn visible(pool: &Pool, household_id: &str, resource_id: &str) -> CoreResult<bool> {
    Ok(resources(pool, household_id).await?.iter().any(|r| r.id == resource_id))
}

pub async fn ensure_builtin(pool: &Pool) -> CoreResult<()> {
    load_resources(pool, &parse_resources(BUILTIN_RESOURCES)?, None).await?;
    research::ensure_builtin(pool).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;

    #[tokio::test]
    async fn core_pack_has_the_eight_library_entries() {
        let pool = open_in_memory().await.unwrap();
        let list = resources(&pool, "h").await.unwrap();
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
        assert_eq!(map.link_status, "unchecked", "a new link starts unchecked");
        let mut stale = map.clone();
        (stale.link_status, stale.link_checked_at) = ("unreachable".into(), Some("2025-11-01T00:00:00Z".into()));
        stale.forget_link_check();
        assert_eq!((stale.link_status.as_str(), stale.link_checked_at), ("unchecked", None));
        assert!(
            parse_resources(&BUILTIN_RESOURCES.replace("https://www.readworks.org", "http://www.readworks.org"))
                .is_err()
        );
    }
}

/// A resource with the household's courses that use it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ResourceView {
    #[serde(flatten)]
    pub resource: Resource,
    pub subjects: Vec<String>,
    pub tags: Vec<String>,
    pub courses: Vec<String>,
}

pub async fn resource_views(pool: &Pool, household_id: &str) -> CoreResult<Vec<ResourceView>> {
    let mut out = Vec::new();
    for r in resources(pool, household_id).await? {
        let courses: Vec<String> = sqlx::query_scalar(
            "SELECT c.title FROM course_resource cr JOIN course c ON c.id = cr.course_id
             WHERE cr.resource_id = ? AND c.household_id = ? ORDER BY c.title",
        )
        .bind(&r.id)
        .bind(household_id)
        .fetch_all(pool)
        .await?;
        out.push(ResourceView {
            subjects: serde_json::from_str(&r.subjects_json).unwrap_or_default(),
            tags: serde_json::from_str(&r.formats_json).unwrap_or_default(),
            courses,
            resource: r,
        });
    }
    Ok(out)
}

/// Portable SQL (ADR-178): runs unchanged on SQLite and, with `$n` placeholders, on Postgres.
pub(crate) const ADD_TO_COURSE_SQL: &str =
    "INSERT INTO course_resource (course_id, resource_id, added_at) VALUES (?,?,?) ON CONFLICT DO NOTHING";

pub async fn add_to_course(
    pool: &Pool,
    actor: &crate::auth::Actor,
    resource_id: &str,
    course_id: &str,
) -> CoreResult<()> {
    actor.require_guardian()?;
    crate::courses::find(pool, &actor.household_id, course_id).await?;
    // Another household's resource is "not found", as one that does not exist.
    if !visible(pool, &actor.household_id, resource_id).await? {
        return Err(CoreError::not_found("resource"));
    }
    sqlx::query(ADD_TO_COURSE_SQL)
        .bind(course_id)
        .bind(resource_id)
        .bind(crate::time::now_iso())
        .execute(pool)
        .await
        .map_err(|_| CoreError::not_found("resource"))?;
    Ok(())
}

#[cfg(test)]
mod course_tests {
    use super::*;
    use crate::courses::{self, CourseInput};
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    #[tokio::test]
    async fn add_a_resource_to_a_course() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let c = courses::create(
            &pool,
            &w.actor,
            CourseInput { title: "Math 5".into(), grading_scheme: "points".into(), ..Default::default() },
        )
        .await
        .unwrap();
        add_to_course(&pool, &w.actor, "core-resources:khan-academy", &c.row.id).await.unwrap();
        add_to_course(&pool, &w.actor, "core-resources:khan-academy", &c.row.id).await.unwrap();
        let v = resource_views(&pool, &w.actor.household_id).await.unwrap();
        let khan = v.iter().find(|r| r.resource.name == "Khan Academy").unwrap();
        assert_eq!(khan.courses, ["Math 5"]);
        assert_eq!(khan.subjects, ["Math", "Reading"]);
        assert!(add_to_course(&pool, &w.actor, "nope", &c.row.id).await.is_err());
    }
}
