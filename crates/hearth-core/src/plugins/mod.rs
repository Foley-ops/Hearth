//! Content-pack plugins (`.hpack`, PROJECT §B8): data only, no code. A pack can provide courses,
//! assignment templates, library resources and studies, a calendar overlay, a compliance pack
//! (always installed as an unverified, hidden draft) and textbook structures.
//!
//! The pack file is kept in the blob store so it can be re-applied when enabled again. Disabling
//! takes back what it added (templates, resources, studies, overlay dates); courses it created are
//! the household's own once made and are only removed on uninstall if nothing uses them.

pub mod content;

/// The id a pack-provided definition gets (Plugin API v1 §4): `<plugin id>/<kind>/<key>`, e.g.
/// `org.example.faith/course/catechism-6-12`. Two packs can never collide with each other or
/// with Hearth's own rows, which never contain `/`.
pub fn namespaced(plugin_id: &str, kind: &str, key: &str) -> String {
    format!("{plugin_id}/{kind}/{key}")
}

/// A key from a title: lowercase letters, digits and dashes.
pub fn slug(title: &str) -> String {
    let s: String = title.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-")
}
pub mod manifest;
pub mod package;

use std::io::{Cursor, Read};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::auth::Actor;
use crate::blobs::BlobStore;
use crate::db::Pool;
use crate::time::now_iso;
use crate::{CoreError, CoreResult, audit, courses, lessons, library, templates};

pub const PROVIDES: [&str; 8] =
    ["courses", "templates", "resources", "studies", "calendar-overlay", "compliance", "structure", "assessment"];
const MAX_PACK_BYTES: usize = 25 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Manifest {
    pub id: String,
    pub version: String,
    pub kind: String,
    pub title: String,
    pub provides: Vec<String>,
    #[serde(default)]
    pub min_hearth: Option<String>,
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub files: std::collections::BTreeMap<String, String>,
}

/// What we keep in `pack.manifest_json` for an installed content pack.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    pub manifest: Option<Manifest>,
    pub blob: String,
    #[serde(default)]
    pub created_courses: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PackView {
    pub id: String,
    pub title: String,
    pub version: String,
    pub enabled: bool,
    pub provides: Vec<String>,
    pub license: Option<String>,
    pub installed_at: String,
}

fn bad(m: impl Into<String>) -> CoreError {
    CoreError::invalid("pack", m)
}

fn version_tuple(v: &str) -> (u64, u64, u64) {
    let mut it = v.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0), it.next().unwrap_or(0))
}

struct Pack {
    manifest: Manifest,
    files: std::collections::BTreeMap<String, String>,
}

fn open(bytes: &[u8]) -> CoreResult<Pack> {
    if bytes.len() > MAX_PACK_BYTES {
        return Err(bad("That pack is too large"));
    }
    let mut zip =
        zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| bad("Not a Hearth pack (.hpack is a zip file)"))?;
    let names: Vec<String> = zip.file_names().filter_map(|n| n.ok().map(|n| n.to_string())).collect();
    let mut read = |name: &str| -> CoreResult<String> {
        let mut f = zip.by_name(name).map_err(|_| bad(format!("{name} is missing from the pack")))?;
        let mut s = String::new();
        f.read_to_string(&mut s).map_err(|_| bad(format!("{name} is not text")))?;
        Ok(s)
    };
    let manifest: Manifest =
        serde_json::from_str(&read("manifest.json")?).map_err(|e| bad(format!("manifest.json is not valid: {e}")))?;
    if manifest.kind != "content-pack" {
        return Err(bad("Only content packs can be installed"));
    }
    let id_ok = manifest.id.split('.').count() >= 2
        && manifest.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-');
    if !id_ok {
        return Err(bad("Pack ids look like org.example.name"));
    }
    if let Some(p) = manifest.provides.iter().find(|p| !PROVIDES.contains(&p.as_str())) {
        return Err(bad(format!("Unknown kind of content: {p}")));
    }
    if let Some(min) = &manifest.min_hearth
        && version_tuple(min) > version_tuple(env!("CARGO_PKG_VERSION"))
    {
        return Err(bad(format!("This pack needs Hearth {min} or newer")));
    }
    let mut files = std::collections::BTreeMap::new();
    for (what, name) in &manifest.files {
        if !manifest.provides.contains(what) {
            return Err(bad(format!("{name} is listed for {what}, which the pack does not provide")));
        }
        if name.contains("..") || name.starts_with('/') {
            return Err(bad(format!("Bad file name {name}")));
        }
        if let Some(prefix) = name.strip_suffix('/') {
            // A folder (an assessment pack): its files as JSON {relative path: text}.
            let mut dir = std::collections::BTreeMap::new();
            for n in names.iter().filter(|n| n.starts_with(&format!("{prefix}/")) && !n.ends_with('/')) {
                dir.insert(n[prefix.len() + 1..].to_string(), read(n)?);
            }
            if dir.is_empty() {
                return Err(bad(format!("{name} is missing from the pack")));
            }
            files.insert(what.clone(), serde_json::to_string(&dir).map_err(CoreError::internal)?);
            continue;
        }
        files.insert(what.clone(), read(name)?);
    }
    if let Some(p) = manifest.provides.iter().find(|p| !files.contains_key(*p)) {
        return Err(bad(format!("The pack says it provides {p} but has no file for it")));
    }
    Ok(Pack { manifest, files })
}

/// Lines of an ICS overlay as (uid, title, start date) for all-day or timed events.
fn overlay_events(ics: &str) -> Vec<(String, String, String, i64)> {
    let mut out = Vec::new();
    for block in ics.split("BEGIN:VEVENT").skip(1) {
        let body = block.split("END:VEVENT").next().unwrap_or("");
        if let Some((uid, title, start, _end, _)) =
            crate::calendar::caldav::parse_vevent(&format!("BEGIN:VEVENT{body}END:VEVENT"))
        {
            out.push((uid, title, start, 60));
        }
    }
    out
}

async fn apply(pool: &Pool, actor: &Actor, p: &Pack, first_install: bool) -> CoreResult<Vec<String>> {
    let id = &p.manifest.id;
    let mut created = Vec::new();
    for (what, text) in &p.files {
        match what.as_str() {
            "templates" => {
                let list: Vec<Value> = serde_json::from_str(text).map_err(|e| bad(format!("templates: {e}")))?;
                for t in list {
                    let mut t = templates::parse(&t.to_string())?;
                    t.key = namespaced(id, "template", &t.key);
                    templates::upsert(pool, &t, Some(id)).await?;
                }
            }
            "resources" => {
                let mut r = library::parse_resources(text)?;
                r.id = format!("{id}#resources");
                library::load_resources(pool, &r).await?;
            }
            "studies" => {
                let mut r = library::research::parse(text)?;
                r.id = format!("{id}#research");
                library::research::load(pool, &r).await?;
            }
            "assessment" => {
                let dir: std::collections::BTreeMap<String, String> =
                    serde_json::from_str(text).map_err(|e| bad(format!("assessment: {e}")))?;
                let a =
                    crate::assessment::pack::load(&dir).map_err(|e| bad(format!("assessment: {}", e.join("; "))))?;
                crate::assessment::engine::install(pool, actor, &a, Some(id)).await?;
            }
            "compliance" => {
                let mut c = crate::compliance::packs::parse(text)?;
                // Community packs are drafts until a maintainer verifies them, and live under the
                // plugin's own id so they can never replace a built-in jurisdiction.
                c.verified = false;
                c.jurisdiction = namespaced(id, "compliance", &c.jurisdiction);
                crate::compliance::packs::upsert(pool, &c).await?;
                sqlx::query("UPDATE jurisdiction SET source_pack_id=? WHERE id=?")
                    .bind(id)
                    .bind(&c.jurisdiction)
                    .execute(pool)
                    .await?;
            }
            "structure" => {
                let doc: Value = serde_json::from_str(text).map_err(|e| bad(format!("structure: {e}")))?;
                crate::books::pack::validate(&doc)?;
            }
            "calendar-overlay" => {
                let cat: Option<String> = sqlx::query_scalar(
                    "SELECT id FROM block_category WHERE household_id=? AND kind='appointment' LIMIT 1",
                )
                .bind(&actor.household_id)
                .fetch_optional(pool)
                .await?;
                let Some(cat) = cat else { continue };
                for (uid, title, start, minutes) in overlay_events(text) {
                    let b = crate::scheduler::blocks::insert(
                        pool,
                        &actor.household_id,
                        &crate::scheduler::blocks::NewBlock {
                            title,
                            category_id: cat.clone(),
                            start_at: start,
                            duration_min: minutes,
                            together: true,
                            pinned: true,
                            notes: Some(format!("From the {} pack", p.manifest.title)),
                            source: Some("program".into()),
                            ..Default::default()
                        },
                    )
                    .await?;
                    sqlx::query("UPDATE schedule_block SET external_event_id=?, source_pack_id=? WHERE id=?")
                        .bind(namespaced(id, "overlay", &uid))
                        .bind(id)
                        .bind(&b.row.id)
                        .execute(pool)
                        .await?;
                }
            }
            "courses" if first_install => {
                let v: Value = serde_json::from_str(text).map_err(|e| bad(format!("courses: {e}")))?;
                for c in v.get("courses").and_then(Value::as_array).into_iter().flatten() {
                    let course = courses::create(
                        pool,
                        actor,
                        courses::CourseInput {
                            title: c.get("title").and_then(Value::as_str).unwrap_or("Course").into(),
                            grading_scheme: c
                                .get("grading_scheme")
                                .and_then(Value::as_str)
                                .unwrap_or("complete")
                                .into(),
                            ..Default::default()
                        },
                    )
                    .await?;
                    for u in c.get("units").and_then(Value::as_array).into_iter().flatten() {
                        let unit = lessons::create_unit(
                            pool,
                            actor,
                            &course.row.id,
                            u.get("title").and_then(Value::as_str).unwrap_or("Unit"),
                        )
                        .await?;
                        for l in u.get("lessons").and_then(Value::as_array).into_iter().flatten() {
                            lessons::create(
                                pool,
                                actor,
                                lessons::LessonInput {
                                    unit_id: unit.id.clone(),
                                    title: l.get("title").and_then(Value::as_str).unwrap_or("Lesson").into(),
                                    est_minutes: l.get("est_minutes").and_then(Value::as_i64),
                                    student_id: None,
                                    objectives: None,
                                },
                            )
                            .await?;
                        }
                    }
                    let key = c
                        .get("key")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .unwrap_or_else(|| slug(&course.row.title));
                    sqlx::query("UPDATE course SET source_pack_id=?, pack_key=? WHERE id=?")
                        .bind(id)
                        .bind(namespaced(id, "course", &key))
                        .bind(&course.row.id)
                        .execute(pool)
                        .await?;
                    created.push(course.row.id);
                }
            }
            _ => {}
        }
    }
    Ok(created)
}

/// Take back what an enabled pack adds (not the courses it created).
async fn retract(pool: &Pool, household_id: &str, id: &str) -> CoreResult<()> {
    sqlx::query("DELETE FROM assignment_template WHERE source_pack_id=?").bind(id).execute(pool).await?;
    for sub in ["resources", "research"] {
        let pid = format!("{id}#{sub}");
        sqlx::query("DELETE FROM resource WHERE pack_id=?").bind(&pid).execute(pool).await?;
        sqlx::query("DELETE FROM study WHERE pack_id=?").bind(&pid).execute(pool).await?;
        sqlx::query("DELETE FROM pack WHERE id=?").bind(&pid).execute(pool).await?;
    }
    sqlx::query("DELETE FROM schedule_block WHERE household_id=? AND source_pack_id=?")
        .bind(household_id)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

async fn installed(pool: &Pool, id: &str) -> CoreResult<(Installed, bool)> {
    let row: (String, bool) =
        sqlx::query_as("SELECT manifest_json, enabled FROM pack WHERE id=? AND kind='content-pack'")
            .bind(id)
            .fetch_optional(pool)
            .await?
            .ok_or_else(|| CoreError::not_found("pack"))?;
    Ok((serde_json::from_str(&row.0).unwrap_or_default(), row.1))
}

pub async fn install(pool: &Pool, blobs: &BlobStore, actor: &Actor, bytes: &[u8]) -> CoreResult<PackView> {
    actor.require_guardian()?;
    let p = open(bytes)?;
    let id = p.manifest.id.clone();
    if let Ok((_, _)) = installed(pool, &id).await {
        retract(pool, &actor.household_id, &id).await?;
        sqlx::query("DELETE FROM pack WHERE id=?").bind(&id).execute(pool).await?;
    }
    let blob = blobs.put(bytes)?;
    let created = apply(pool, actor, &p, true).await?;
    let rec = Installed { manifest: Some(p.manifest.clone()), blob, created_courses: created };
    sqlx::query(
        "INSERT INTO pack (id, kind, version, title, manifest_json, enabled, installed_at) VALUES (?,?,?,?,?,1,?)",
    )
    .bind(&id)
    .bind("content-pack")
    .bind(&p.manifest.version)
    .bind(&p.manifest.title)
    .bind(serde_json::to_string(&rec).map_err(CoreError::internal)?)
    .bind(now_iso())
    .execute(pool)
    .await?;
    audit::record(pool, Some(actor), "plugin.install", &id, json!({ "version": p.manifest.version })).await?;
    view(pool, &id).await
}

pub async fn set_enabled(
    pool: &Pool,
    blobs: &BlobStore,
    actor: &Actor,
    id: &str,
    enabled: bool,
) -> CoreResult<PackView> {
    actor.require_guardian()?;
    let (rec, was) = installed(pool, id).await?;
    if was != enabled {
        if enabled {
            let p = open(&blobs.get(&rec.blob)?)?;
            apply(pool, actor, &p, false).await?;
        } else {
            retract(pool, &actor.household_id, id).await?;
        }
        sqlx::query("UPDATE pack SET enabled=? WHERE id=?").bind(enabled).bind(id).execute(pool).await?;
        audit::record(pool, Some(actor), if enabled { "plugin.enable" } else { "plugin.disable" }, id, json!({}))
            .await?;
    }
    view(pool, id).await
}

pub async fn uninstall(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<()> {
    actor.require_guardian()?;
    let (rec, _) = installed(pool, id).await?;
    retract(pool, &actor.household_id, id).await?;
    for c in &rec.created_courses {
        let used: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM assignment WHERE course_id=?").bind(c).fetch_one(pool).await?;
        if used == 0 {
            sqlx::query("DELETE FROM lesson WHERE unit_id IN (SELECT id FROM unit WHERE course_id=?)")
                .bind(c)
                .execute(pool)
                .await?;
            sqlx::query("DELETE FROM unit WHERE course_id=?").bind(c).execute(pool).await?;
            sqlx::query("DELETE FROM enrollment WHERE course_id=?").bind(c).execute(pool).await?;
            sqlx::query("DELETE FROM course WHERE id=? AND household_id=?")
                .bind(c)
                .bind(&actor.household_id)
                .execute(pool)
                .await?;
        }
    }
    crate::assessment::engine::remove_from_source(pool, &actor.household_id, id).await?;
    sqlx::query("DELETE FROM pack WHERE id=?").bind(id).execute(pool).await?;
    audit::record(pool, Some(actor), "plugin.uninstall", id, json!({})).await
}

async fn view(pool: &Pool, id: &str) -> CoreResult<PackView> {
    list(pool).await?.into_iter().find(|p| p.id == id).ok_or_else(|| CoreError::not_found("pack"))
}

pub async fn list(pool: &Pool) -> CoreResult<Vec<PackView>> {
    let rows: Vec<(String, String, String, String, bool, String)> = sqlx::query_as(
        "SELECT id, title, version, manifest_json, enabled, installed_at FROM pack WHERE kind='content-pack' ORDER BY title",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, title, version, m, enabled, installed_at)| {
            let rec: Installed = serde_json::from_str(&m).unwrap_or_default();
            let man = rec.manifest.unwrap_or(Manifest {
                id: id.clone(),
                version: version.clone(),
                kind: "content-pack".into(),
                title: title.clone(),
                provides: vec![],
                min_hearth: None,
                license: None,
                files: Default::default(),
            });
            PackView { id, title, version, enabled, provides: man.provides, license: man.license, installed_at }
        })
        .collect())
}

/// Build an `.hpack` from (name, contents) pairs; used by tests and the example pack.
pub fn build(files: &[(&str, &str)]) -> Vec<u8> {
    use std::io::Write;
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    for (name, text) in files {
        z.start_file(*name, o).expect("zip entry");
        z.write_all(text.as_bytes()).expect("zip write");
    }
    z.finish().expect("zip").into_inner()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::ids::new_id;
    use crate::scheduler::testkit::week;

    pub(crate) fn fixture() -> Vec<u8> {
        let manifest = json!({
            "id": "org.example.test-pack", "version": "1.0.0", "kind": "content-pack", "title": "Test pack",
            "provides": ["courses", "templates", "resources", "calendar-overlay", "compliance"],
            "min_hearth": "0.1.0", "license": "CC-BY-4.0",
            "files": { "courses": "courses.json", "templates": "templates.json", "resources": "resources.json",
                       "calendar-overlay": "overlay.ics", "compliance": "pack.yaml" }
        });
        let courses = json!({ "courses": [{ "title": "Nature Study", "grading_scheme": "complete",
            "units": [{ "title": "Autumn", "lessons": [{ "title": "Leaf walk", "est_minutes": 30 }] }] }] });
        let templates = json!([{ "key": "nature-journal", "name": "Nature journal", "applies_to": ["chapter"],
            "steps": [{ "id": "go", "label": "Go outside and sketch one thing", "default": true }],
            "range": null, "answer_modes": ["photo"], "default_answer_mode": "photo", "default_grading_mode": "parent" }]);
        let resources = json!({ "format": "hearth-resources/1", "id": "x", "version": "1", "title": "Test resources",
            "resources": [{ "id": "field-guide", "name": "Field guide", "url": "https://example.org/guide", "cost": "Free",
                            "subjects": ["Science"], "tags": ["Outdoors"], "description": "A field guide." }] });
        let overlay = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:o1\r\nSUMMARY:Example day (placeholder)\r\nDTSTART:20261120T150000Z\r\nDTEND:20261120T160000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let compliance = "jurisdiction: US-ZZ\nname: Example\nversion: '1'\nlast_verified: 2026-11-12\nverified: true\nsources: [https://example.org]\nrequirements: []\n";
        build(&[
            ("manifest.json", &manifest.to_string()),
            ("courses.json", &courses.to_string()),
            ("templates.json", &templates.to_string()),
            ("resources.json", &resources.to_string()),
            ("overlay.ics", overlay),
            ("pack.yaml", compliance),
        ])
    }

    async fn count(pool: &Pool, sql: &str) -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_string())).fetch_one(pool).await.unwrap()
    }

    #[tokio::test]
    async fn install_disable_enable_uninstall() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let dir = std::env::temp_dir().join(format!("hearth-plugins-{}", new_id()));
        let blobs = BlobStore::new(&dir);
        let v = install(&pool, &blobs, &w.actor, &fixture()).await.unwrap();
        assert_eq!((v.title.as_str(), v.enabled), ("Test pack", true));
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM course WHERE title='Nature Study'").await, 1);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM lesson WHERE title='Leaf walk'").await, 1);
        // Everything the pack added is namespaced under its id and tagged with it (Plugin API v1 §4).
        let ns = "org.example.test-pack";
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM assignment_template WHERE key='org.example.test-pack/template/nature-journal' AND source_pack_id='org.example.test-pack'").await, 1);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM assignment_template WHERE key='nature-journal'").await, 0);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM course WHERE title='Nature Study' AND source_pack_id='org.example.test-pack' AND pack_key='org.example.test-pack/course/nature-study'").await, 1);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM resource WHERE id LIKE 'org.example.test-pack/resource/%' AND source_pack_id='org.example.test-pack'").await, 1);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM jurisdiction WHERE id='org.example.test-pack/compliance/US-ZZ' AND source_pack_id='org.example.test-pack'").await, 1);
        assert_eq!(
            count(
                &pool,
                "SELECT COUNT(*) FROM schedule_block WHERE external_event_id LIKE 'org.example.test-pack/overlay/%'"
            )
            .await,
            1
        );
        let _ = ns;
        assert!(library::resources(&pool).await.unwrap().iter().any(|r| r.name == "Field guide"));
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM schedule_block WHERE source_pack_id IS NOT NULL").await, 1);
        // The compliance pack stays hidden even though it claims to be verified.
        let picker = crate::compliance::selectable_jurisdictions(&pool).await.unwrap();
        assert!(picker.iter().all(|j| !j.id.contains("US-ZZ")));

        let v = set_enabled(&pool, &blobs, &w.actor, &v.id, false).await.unwrap();
        assert!(!v.enabled);
        assert_eq!(
            count(
                &pool,
                "SELECT COUNT(*) FROM assignment_template WHERE key='org.example.test-pack/template/nature-journal'"
            )
            .await,
            0
        );
        assert!(!library::resources(&pool).await.unwrap().iter().any(|r| r.name == "Field guide"));
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM schedule_block WHERE source_pack_id IS NOT NULL").await, 0);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM course WHERE title='Nature Study'").await, 1, "courses stay");

        set_enabled(&pool, &blobs, &w.actor, &v.id, true).await.unwrap();
        assert_eq!(
            count(
                &pool,
                "SELECT COUNT(*) FROM assignment_template WHERE key='org.example.test-pack/template/nature-journal'"
            )
            .await,
            1
        );
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM course WHERE title='Nature Study'").await, 1, "not duplicated");

        uninstall(&pool, &w.actor, &v.id).await.unwrap();
        assert!(list(&pool).await.unwrap().is_empty());
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM course WHERE title='Nature Study'").await, 0);
        assert_eq!(
            count(
                &pool,
                "SELECT COUNT(*) FROM assignment_template WHERE key='org.example.test-pack/template/nature-journal'"
            )
            .await,
            0
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn bad_packs_are_refused() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let blobs = BlobStore::new(&std::env::temp_dir().join(format!("hearth-plugins-{}", new_id())));
        assert!(install(&pool, &blobs, &w.actor, b"not a zip").await.is_err());
        let m = |v: Value| build(&[("manifest.json", &v.to_string())]);
        let base = json!({ "id": "org.example.x", "version": "1.0.0", "kind": "content-pack", "title": "X", "provides": [], "files": {} });
        let mut code = base.clone();
        code["kind"] = json!("plugin");
        assert!(install(&pool, &blobs, &w.actor, &m(code)).await.is_err());
        let mut future = base.clone();
        future["min_hearth"] = json!("9.0.0");
        assert!(install(&pool, &blobs, &w.actor, &m(future)).await.unwrap_err().to_string().contains("9.0.0"));
        let mut missing = base.clone();
        missing["provides"] = json!(["courses"]);
        assert!(install(&pool, &blobs, &w.actor, &m(missing)).await.is_err());
        let student = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(install(&pool, &blobs, &student, &m(base)).await.is_err());
    }
}

#[cfg(test)]
mod example_pack {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    fn dir() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/packs")
    }

    /// S216: the demo assessment pack installs and runs end to end (`UPDATE_PACK_FIXTURES=1` rebuilds it).
    #[tokio::test]
    async fn demo_assessment_pack() {
        use crate::assessment::{engine, report};
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/assessments");
        let src = root.join("demo-math");
        let hpack = root.join("demo-math.hpack");
        if std::env::var("UPDATE_PACK_FIXTURES").is_ok() {
            let mut entries =
                vec![("manifest.json".to_string(), std::fs::read_to_string(src.join("manifest.json")).unwrap())];
            let mut dir = std::collections::BTreeMap::new();
            crate::assessment::pack::load_dir(&src.join("assessment")).unwrap();
            for p in ["assessment.yaml", "skills.yaml", "items/warmup.yaml", "items/stretch.yaml"] {
                dir.insert(format!("assessment/{p}"), std::fs::read_to_string(src.join("assessment").join(p)).unwrap());
            }
            entries.extend(dir);
            let refs: Vec<(&str, &str)> = entries.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
            std::fs::write(&hpack, build(&refs)).unwrap();
        }
        let bytes = std::fs::read(&hpack).expect("packs/assessments/demo-math.hpack");
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let blobs = BlobStore::new(&std::env::temp_dir().join(format!("hearth-demo-{}", crate::ids::new_id())));
        let v = install(&pool, &blobs, &w.actor, &bytes).await.unwrap();
        assert_eq!(v.provides, ["assessment"]);
        let list = engine::list(&pool, &w.actor).await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].status, crate::assessment::pack::PackStatus::Demo);
        assert!(list[0].notice.as_deref().unwrap().starts_with("Demo only, not for placement"));
        // Run it: Eli passes the warm-up, answers the stretch, the parent scores, the report places.
        let at = engine::assign(&pool, &w.actor, &list[0].id, &w.eli).await.unwrap();
        assert!(at.demo);
        let eli = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        for (item, r) in [
            ("w1", json!({"choice": 1})),
            ("w2", json!({"value": 6})),
            ("w3", json!({"value": 4})),
            ("x1", json!({"value": 5})),
            ("x2", json!({"text": "Doubles: 4 and 4 is 8"})),
        ] {
            engine::respond(&pool, &eli, &at.id, item, r).await.unwrap();
        }
        let sc = engine::ScoreInput { attempt_id: at.id.clone(), item_id: "x2".into(), points: Some(1.0), wcpm: None };
        assert_eq!(engine::score(&pool, &w.actor, sc).await.unwrap().status, "complete");
        let r = report::report(&pool, &w.actor, &at.id).await.unwrap();
        assert_eq!(r.placement.as_deref(), Some("Demo result: finished the stretch"));
        // Disabling hides it from the picker; uninstalling keeps the taken attempt.
        set_enabled(&pool, &blobs, &w.actor, &v.id, false).await.unwrap();
        assert!(engine::list(&pool, &w.actor).await.unwrap().is_empty());
        uninstall(&pool, &w.actor, &v.id).await.unwrap();
        assert_eq!(engine::attempts(&pool, &w.actor, Some(&w.eli)).await.unwrap().len(), 1);
        assert!(report::report(&pool, &w.actor, &at.id).await.is_ok());
    }

    /// S206: the example pack installs and its course appears (`UPDATE_PACK_FIXTURES=1` rebuilds it).
    #[tokio::test]
    async fn example_faith_pack() {
        let src = dir().join("example-faith");
        if std::env::var("UPDATE_PACK_FIXTURES").is_ok() {
            let read = |n: &str| std::fs::read_to_string(src.join(n)).unwrap();
            let (m, c, o) = (read("manifest.json"), read("courses.json"), read("overlay.ics"));
            let bytes = build(&[("manifest.json", &m), ("courses.json", &c), ("overlay.ics", &o)]);
            std::fs::write(dir().join("example-faith.hpack"), bytes).unwrap();
        }
        let bytes = std::fs::read(dir().join("example-faith.hpack")).expect("fixtures/packs/example-faith.hpack");
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let blobs = BlobStore::new(&std::env::temp_dir().join(format!("hearth-example-{}", crate::ids::new_id())));
        let v = install(&pool, &blobs, &w.actor, &bytes).await.unwrap();
        assert_eq!(v.title, "Example Faith Studies (example pack)");
        let list = courses::list(&pool, &w.actor.household_id, None).await.unwrap();
        assert!(list.iter().any(|c| c.row.title == "Faith Studies (example)"));
        let lessons: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM lesson WHERE title LIKE 'Placeholder lesson %'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(lessons, 3);
        let dates: Vec<String> =
            sqlx::query_scalar("SELECT title FROM schedule_block WHERE source_pack_id IS NOT NULL ORDER BY start_at")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(dates, ["Example observance (placeholder date)", "Example celebration (placeholder date)"]);
    }
}
