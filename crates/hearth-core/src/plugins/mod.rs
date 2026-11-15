//! Plugins (Plugin API v1, `docs/addendum/PLUGIN_API.md`). Content packs carry data only
//! (courses, templates, resources, studies, calendar overlays, compliance drafts, structures,
//! block categories, report layouts, AI prompt templates); code plugins (Phase 20) add a sandboxed
//! WebAssembly module. Installing, disabling, updating and uninstalling follow §4 (`install`).
//!
//! This file also reads pre-v1 content packs (v0.2–v0.5 `manifest.json` without `api`), which
//! Hearth keeps supporting as the previous API major (assessment packs use it).

pub mod actions;
pub mod audit_log;
pub mod config;
pub mod content;
pub mod control;
pub mod events;
pub mod host;
pub(crate) mod host_fns;
pub mod install;
pub mod manifest;
pub mod mcp;
pub mod package;
pub mod query;
pub mod runtime;
pub mod signing;
pub mod slots;

pub use install::{
    Guard, InstallOptions, Keep, Pending, PluginView, Preview, UninstallSummary, approve_update, install, list,
    preview, set_enabled, uninstall, uninstall_preview, view,
};

use std::io::{Cursor, Read};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::auth::Actor;
use crate::db::Pool;
use crate::{CoreError, CoreResult, library, templates};

/// The id a pack-provided definition gets (Plugin API v1 §4): `<plugin id>/<kind>/<key>`, e.g.
/// `org.example.faith/course/catechism-6-12`. Two packs can never collide with each other or
/// with Hearth's own rows, which never contain `/`.
pub fn namespaced(plugin_id: &str, kind: &str, key: &str) -> String {
    format!("{plugin_id}/{kind}/{key}")
}

/// Whose catalog a pack's rows go into (ADR-177). A pack's templates, resources, studies and
/// definitions belong to the household that installed it. An install made on a hosted Hearth has
/// `qualified` ids that also carry that household (`<plugin id>/<kind>/<key>@<household id>`), so
/// two households' copies of one plugin never share a row. Every other install (a desktop's, and
/// one made before the database was served hosted) keeps the plain ids its rows, and the course
/// links and assignments that point at them, already have. The scheme is the install's
/// (`plugin_install.qualified_ids`), never the current configuration's.
#[derive(Debug, Clone, Copy)]
pub struct Owner<'a> {
    pub plugin: &'a str,
    pub household: &'a str,
    pub qualified: bool,
}

impl Owner<'_> {
    /// The id of one of the pack's definitions.
    pub fn id(&self, kind: &str, key: &str) -> String {
        self.qualify(namespaced(self.plugin, kind, key))
    }

    /// The id of the pack's resource or research sub-pack (`<plugin id>#resources`).
    pub fn sub_pack(&self, sub: &str) -> String {
        self.qualify(format!("{}#{sub}", self.plugin))
    }

    fn qualify(&self, id: String) -> String {
        if self.qualified { format!("{id}@{}", self.household) } else { id }
    }
}

/// What a household may not install on a hosted Hearth (ADR-177): code plugins (their code would
/// run on the shared server) and compliance packs (the states households choose from are one list
/// shared by every household). Content packs go into the household's own catalog.
pub fn hosted_refusal(loaded: &install::Loaded) -> CoreResult<()> {
    if loaded.kind() == "code" || matches!(loaded, install::Loaded::V1(p) if p.manifest.code.is_some()) {
        return Err(CoreError::forbidden(
            "On a hosted Hearth a household can install content packs only: a code plugin would run on the \
             shared server, so only the server operator can add one",
        ));
    }
    if loaded.provides_compliance() {
        return Err(CoreError::forbidden(
            "On a hosted Hearth a household can't install a compliance pack: every household on the server \
             chooses from the same list of states, so only the server operator can add one",
        ));
    }
    Ok(())
}

/// A key from a title: lowercase letters, digits and dashes.
pub fn slug(title: &str) -> String {
    let s: String = title.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-")
}

/// The settings key of the global switch that turns every code plugin off (§10).
pub const KILL_SWITCH: &str = "plugins.kill_switch";

/// Is the global code-plugin kill switch on?
pub async fn kill_switch_on(pool: &Pool) -> CoreResult<bool> {
    Ok(crate::settings::get::<bool>(pool, KILL_SWITCH).await?.unwrap_or(false))
}

/// Pre-v1 `provides` kinds.
pub const LEGACY_PROVIDES: [&str; 8] =
    ["courses", "templates", "resources", "studies", "calendar-overlay", "compliance", "structure", "assessment"];
const MAX_PACK_BYTES: usize = 25 * 1024 * 1024;

/// A pre-v1 content-pack manifest.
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

fn bad(m: impl Into<String>) -> CoreError {
    CoreError::invalid("pack", m)
}

fn version_tuple(v: &str) -> (u64, u64, u64) {
    let mut it = v.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0), it.next().unwrap_or(0))
}

/// A pre-v1 content pack, read.
pub struct Pack {
    pub manifest: Manifest,
    files: std::collections::BTreeMap<String, String>,
}

/// Read a pre-v1 content pack.
pub fn open(bytes: &[u8]) -> CoreResult<Pack> {
    if bytes.len() > MAX_PACK_BYTES {
        return Err(bad("That pack is too large"));
    }
    let mut zip =
        zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| bad("Not a Hearth pack (.hpack is a zip file)"))?;
    let names: Vec<String> = zip.file_names().filter_map(|n| n.ok().map(|n| n.to_string())).collect();
    if let Some(n) = names.iter().find(|n| !package::safe_path(n)) {
        return Err(bad(format!("The pack contains an unsafe path: {n}")));
    }
    let mut read = |name: &str| -> CoreResult<String> {
        let mut f = zip.by_name(name).map_err(|_| bad(format!("{name} is missing from the pack")))?;
        let mut s = String::new();
        f.read_to_string(&mut s).map_err(|_| bad(format!("{name} is not text")))?;
        Ok(s)
    };
    let manifest: Manifest =
        serde_json::from_str(&read("manifest.json")?).map_err(|e| bad(format!("manifest.json is not valid: {e}")))?;
    if manifest.kind != "content-pack" {
        return Err(bad("Only content packs can be installed here"));
    }
    let id_ok = manifest.id.split('.').count() >= 2
        && manifest.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-');
    if !id_ok {
        return Err(bad("Pack ids look like org.example.name"));
    }
    if let Some(p) = manifest.provides.iter().find(|p| !LEGACY_PROVIDES.contains(&p.as_str())) {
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
        if !package::safe_path(name.trim_end_matches('/')) {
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

/// Events of an overlay file: (uid, title, start, minutes).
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

/// Show a pack's calendar dates as a read-only overlay: blocks tagged with the pack, never
/// program-feed dates. They are re-read from the package each time the pack is applied.
pub(crate) async fn apply_overlay(pool: &Pool, actor: &Actor, id: &str, pack_name: &str, ics: &str) -> CoreResult<()> {
    remove_overlay(pool, &actor.household_id, id).await?;
    let cat: Option<String> =
        sqlx::query_scalar("SELECT id FROM block_category WHERE household_id=? AND kind='appointment' LIMIT 1")
            .bind(&actor.household_id)
            .fetch_optional(pool)
            .await?;
    let Some(cat) = cat else { return Ok(()) };
    for (uid, title, start, minutes) in overlay_events(ics) {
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
                notes: Some(format!("From the {pack_name} pack")),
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
    Ok(())
}

pub(crate) async fn remove_overlay(pool: &Pool, household: &str, id: &str) -> CoreResult<()> {
    for sql in [
        "DELETE FROM block_lane WHERE block_id IN (SELECT id FROM schedule_block WHERE household_id=?1 AND source_pack_id=?2)",
        "DELETE FROM block_exception WHERE block_id IN (SELECT id FROM schedule_block WHERE household_id=?1 AND source_pack_id=?2)",
        "DELETE FROM schedule_block WHERE household_id=?1 AND source_pack_id=?2",
    ] {
        sqlx::query(sql).bind(household).bind(id).execute(pool).await?;
    }
    Ok(())
}

/// Install a pack's compliance file under the pack's namespace. It stays an unverified, hidden
/// draft unless the Hearth maintainers' key signed the package (§5). Returns the jurisdiction id.
pub(crate) async fn apply_compliance(pool: &Pool, id: &str, yaml: &str, maintainers: bool) -> CoreResult<String> {
    let mut c = crate::compliance::packs::parse(yaml)?;
    // Plugin packs live under the plugin's own id so they can never replace a built-in
    // jurisdiction (§4); only a maintainers-signed pack may keep its "verified" flag.
    c.verified = c.verified && maintainers;
    c.jurisdiction = namespaced(id, "compliance", &c.jurisdiction);
    crate::compliance::packs::upsert(pool, &c).await?;
    sqlx::query("UPDATE jurisdiction SET source_pack_id=? WHERE id=?")
        .bind(id)
        .bind(&c.jurisdiction)
        .execute(pool)
        .await?;
    Ok(c.jurisdiction)
}

/// Apply a pre-v1 pack's definitions (namespaced, tagged with the pack, in the household's
/// catalog). `hosted` refuses compliance; `qualified` is the install's id scheme ([`Owner`]).
pub(crate) async fn apply(
    pool: &Pool,
    actor: &Actor,
    p: &Pack,
    maintainers: bool,
    hosted: bool,
    qualified: bool,
) -> CoreResult<Keep> {
    let id = p.manifest.id.as_str();
    let owner = Owner { plugin: id, household: &actor.household_id, qualified };
    let mut keep = Keep::default();
    for (what, text) in &p.files {
        match what.as_str() {
            "templates" => {
                let list: Vec<Value> = serde_json::from_str(text).map_err(|e| bad(format!("templates: {e}")))?;
                for t in list {
                    let mut t = templates::parse(&t.to_string())?;
                    t.key = owner.id("template", &t.key);
                    templates::upsert(pool, &t, Some(&owner)).await?;
                    keep.templates.insert(t.key);
                }
            }
            "resources" => {
                let r = library::parse_resources(text)?;
                library::load_resources(pool, &r, Some(&owner)).await?;
                keep.resources.extend(r.resources.iter().map(|x| owner.id("resource", &x.id)));
            }
            "studies" => {
                let r = library::research::parse(text)?;
                library::research::load(pool, &r, Some(&owner)).await?;
            }
            "assessment" => {
                let dir: std::collections::BTreeMap<String, String> =
                    serde_json::from_str(text).map_err(|e| bad(format!("assessment: {e}")))?;
                let a =
                    crate::assessment::pack::load(&dir).map_err(|e| bad(format!("assessment: {}", e.join("; "))))?;
                crate::assessment::engine::install(pool, actor, &a, Some(id)).await?;
            }
            "compliance" => {
                if hosted {
                    return Err(CoreError::forbidden("Compliance packs are added by the server operator"));
                }
                keep.jurisdictions.insert(apply_compliance(pool, id, text, maintainers).await?);
            }
            "structure" => {
                let doc: Value = serde_json::from_str(text).map_err(|e| bad(format!("structure: {e}")))?;
                crate::books::pack::validate(&doc)?;
                keep.definitions.insert(put_definition(pool, &owner, "structure", "structure", &doc).await?);
            }
            "calendar-overlay" => apply_overlay(pool, actor, id, &p.manifest.title, text).await?,
            "courses" => {
                let v: Value = serde_json::from_str(text).map_err(|e| bad(format!("courses: {e}")))?;
                for c in v.get("courses").and_then(Value::as_array).into_iter().flatten() {
                    let key = c["key"]
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| slug(c["title"].as_str().unwrap_or("course")));
                    install::create_course(pool, actor, id, &namespaced(id, "course", &key), c).await?;
                }
            }
            _ => {}
        }
    }
    Ok(keep)
}

/// Store one of a pack's structures, report layouts or AI prompts in the household's catalog.
/// Returns its id.
pub(crate) async fn put_definition(
    pool: &Pool,
    owner: &Owner<'_>,
    kind: &str,
    key: &str,
    body: &Value,
) -> CoreResult<String> {
    let did = owner.id(kind, key);
    let n = sqlx::query(
        "INSERT INTO plugin_definition (id, plugin_id, kind, key, body_json, household_id) VALUES (?,?,?,?,?,?)
         ON CONFLICT(id) DO UPDATE SET body_json=excluded.body_json, household_id=excluded.household_id
         WHERE plugin_definition.household_id IS NOT DISTINCT FROM excluded.household_id OR plugin_definition.household_id IS NULL",
    )
    .bind(&did)
    .bind(owner.plugin)
    .bind(kind)
    .bind(key)
    .bind(body.to_string())
    .bind(owner.household)
    .execute(pool)
    .await?
    .rows_affected();
    if n == 0 {
        // Another household's row has this id: it is never overwritten.
        return Err(CoreError::Conflict(format!("{did} is already in use")));
    }
    Ok(did)
}

/// Build a pre-v1 `.hpack` from (name, contents) pairs; used by tests and the example packs.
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
    use crate::blobs::BlobStore;
    use crate::db::open_in_memory;
    use crate::ids::new_id;
    use crate::scheduler::testkit::week;
    use serde_json::json;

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

    /// Test packages are unsigned: the guardian overrides the warning (§10).
    fn unsigned() -> InstallOptions {
        InstallOptions { allow_unsigned: true, ..Default::default() }
    }

    fn blobs() -> BlobStore {
        BlobStore::new(&std::env::temp_dir().join(format!("hearth-plugins-{}", new_id())))
    }

    const TEMPLATE: &str =
        "SELECT COUNT(*) FROM assignment_template WHERE key='org.example.test-pack/template/nature-journal'";

    async fn overlay_blocks(pool: &Pool, household: &str) -> usize {
        crate::scheduler::blocks::list(pool, household)
            .await
            .unwrap()
            .iter()
            .filter(|b| b.row.source_pack_id.is_some())
            .count()
    }

    /// §4 disable: definitions hidden, nothing deleted; enable shows the same rows again.
    #[tokio::test]
    async fn disable_hides_and_deletes_nothing() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        let v = install(&pool, &b, &w.actor, &fixture(), &unsigned()).await.unwrap();
        assert_eq!((v.name.as_str(), v.enabled, v.api.as_str()), ("Test pack", true, "0"));
        let tid: String =
            sqlx::query_scalar("SELECT id FROM assignment_template WHERE source_pack_id='org.example.test-pack'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(
            templates::list(&pool, &w.actor.household_id)
                .await
                .unwrap()
                .iter()
                .any(|t| t.key.ends_with("/nature-journal"))
        );
        assert!(
            library::resources(&pool, &w.actor.household_id).await.unwrap().iter().any(|r| r.name == "Field guide")
        );
        assert_eq!(overlay_blocks(&pool, &w.actor.household_id).await, 1);
        let picker = crate::compliance::selectable_jurisdictions(&pool).await.unwrap();
        assert!(picker.iter().all(|j| !j.id.contains("US-ZZ")), "plugin compliance packs stay hidden");

        set_enabled(&pool, &b, &w.actor, &v.id, false, None, false).await.unwrap();
        assert!(
            !templates::list(&pool, &w.actor.household_id)
                .await
                .unwrap()
                .iter()
                .any(|t| t.key.ends_with("/nature-journal"))
        );
        assert!(
            !library::resources(&pool, &w.actor.household_id).await.unwrap().iter().any(|r| r.name == "Field guide")
        );
        assert_eq!(overlay_blocks(&pool, &w.actor.household_id).await, 0);
        assert_eq!(count(&pool, TEMPLATE).await, 1, "hidden, not deleted");
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM schedule_block WHERE source_pack_id IS NOT NULL").await, 1);

        set_enabled(&pool, &b, &w.actor, &v.id, true, None, false).await.unwrap();
        assert!(
            templates::list(&pool, &w.actor.household_id)
                .await
                .unwrap()
                .iter()
                .any(|t| t.key.ends_with("/nature-journal"))
        );
        let again: String =
            sqlx::query_scalar("SELECT id FROM assignment_template WHERE source_pack_id='org.example.test-pack'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(again, tid, "the same rows come back");
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM course WHERE title='Nature Study'").await, 1, "not duplicated");
    }

    /// Overlay dates are a read-only overlay, never program-feed dates.
    #[tokio::test]
    async fn overlay_dates_are_read_only() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        install(&pool, &blobs(), &w.actor, &fixture(), &unsigned()).await.unwrap();
        let (bid, source): (String, String) =
            sqlx::query_as("SELECT id, source FROM schedule_block WHERE source_pack_id IS NOT NULL")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(source, "local");
        let patch = crate::scheduler::blocks::BlockPatch { title: Some("Mine now".into()), ..Default::default() };
        assert!(crate::scheduler::blocks::update(&pool, &w.actor, &bid, patch).await.is_err());
        assert!(crate::scheduler::blocks::delete(&pool, &w.actor, &bid).await.is_err());
    }

    /// §4 uninstall: a summary first; on confirm, definitions go and the household's data stays.
    #[tokio::test]
    async fn uninstall_summarizes_then_keeps_user_data() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let v = install(&pool, &blobs(), &w.actor, &fixture(), &unsigned()).await.unwrap();
        // The guardian starts using the pack's course: Eli is enrolled.
        let course: String =
            sqlx::query_scalar("SELECT id FROM course WHERE title='Nature Study'").fetch_one(&pool).await.unwrap();
        sqlx::query("INSERT INTO enrollment (course_id, student_id) VALUES (?, ?)")
            .bind(&course)
            .bind(&w.eli)
            .execute(&pool)
            .await
            .unwrap();
        let s = uninstall_preview(&pool, &w.actor, &v.id).await.unwrap();
        assert_eq!(s.removes.get("templates"), Some(&1));
        assert_eq!(s.removes.get("resources"), Some(&1));
        assert_eq!(s.removes.get("calendarDates"), Some(&1));
        assert_eq!(s.removes.get("compliance"), Some(&1));
        assert_eq!(s.keeps.get("courses"), Some(&vec!["Nature Study".to_string()]));
        assert!(uninstall(&pool, &w.actor, &v.id, false).await.is_err(), "needs the confirm");
        assert_eq!(count(&pool, TEMPLATE).await, 1, "nothing removed before confirm");
        uninstall(&pool, &w.actor, &v.id, true).await.unwrap();
        assert!(list(&pool, &w.actor).await.unwrap().is_empty());
        assert_eq!(count(&pool, TEMPLATE).await, 0);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM resource WHERE source_pack_id IS NOT NULL").await, 0);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM schedule_block WHERE source_pack_id IS NOT NULL").await, 0);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM jurisdiction WHERE id LIKE 'org.example.test-pack/%'").await, 0);
        // User data survives, detached.
        let (title, src): (String, Option<String>) =
            sqlx::query_as("SELECT title, source_pack_id FROM course WHERE id=?")
                .bind(&course)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!((title.as_str(), src), ("Nature Study", None));
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM lesson WHERE title='Leaf walk'").await, 1);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM enrollment").await, 1);
    }

    pub(super) fn v1(version: &str, kind: &str, caps: &[&str], templates: &[&str]) -> Vec<u8> {
        let mut provides = serde_json::Map::new();
        if !templates.is_empty() {
            provides.insert("templates".into(), json!("content/templates/"));
        }
        provides.insert("courses".into(), json!("content/courses.json"));
        let mut m = json!({ "api": "1", "id": "org.example.v1", "name": "V1 pack", "version": version, "kind": kind,
            "authors": [{ "name": "Example" }], "license": "CC0-1.0", "description": "Test.", "provides": provides,
            "capabilities": caps });
        let mut files: Vec<(String, Vec<u8>)> = vec![(
            "content/courses.json".into(),
            json!({ "courses": [{ "key": "garden", "title": "Garden Science",
                "units": [{ "title": "Soil", "lessons": [{ "title": "Dig", "objectives": "Find worms" }] }] }] })
            .to_string()
            .into_bytes(),
        )];
        for t in templates {
            let body = json!({ "key": t, "name": format!("Template {t}"), "applies_to": ["section"],
                "steps": [{ "id": "do", "label": format!("Do {t} ({version})") }], "answer_modes": ["typed"] });
            files.push((format!("content/templates/{t}.json"), body.to_string().into_bytes()));
        }
        if kind == "code" {
            m["code"] = json!({ "module": "plugin.wasm", "exports": ["hearth_init"] });
            let wasm =
                std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/plugins/probe-v1.wasm")).unwrap();
            files.push(("plugin.wasm".into(), wasm));
        }
        files.push(("manifest.json".into(), m.to_string().into_bytes()));
        let refs: Vec<(&str, &[u8])> = files.iter().map(|(a, b)| (a.as_str(), b.as_slice())).collect();
        package::build(&refs)
    }

    /// §4 update: definitions replaced in place, removed ones go, user data untouched, no downgrades.
    #[tokio::test]
    async fn update_replaces_definitions_in_place() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        let o = unsigned();
        install(&pool, &b, &w.actor, &v1("1.0.0", "content", &[], &["alpha", "beta"]), &o).await.unwrap();
        let alpha: String =
            sqlx::query_scalar("SELECT id FROM assignment_template WHERE key='org.example.v1/template/alpha'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM lesson WHERE objectives='Find worms'").await, 1);
        let v = install(&pool, &b, &w.actor, &v1("1.1.0", "content", &[], &["alpha"]), &o).await.unwrap();
        assert_eq!(v.version, "1.1.0");
        let (id2, def): (String, String) = sqlx::query_as(
            "SELECT id, definition_json FROM assignment_template WHERE key='org.example.v1/template/alpha'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(id2, alpha, "updated in place");
        assert!(def.contains("(1.1.0)"));
        assert_eq!(
            count(&pool, "SELECT COUNT(*) FROM assignment_template WHERE key='org.example.v1/template/beta'").await,
            0,
            "dropped by the new version"
        );
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM course WHERE title='Garden Science'").await, 1, "not duplicated");
        let e = install(&pool, &b, &w.actor, &v1("1.0.0", "content", &[], &["alpha"]), &o).await.unwrap_err();
        assert!(e.to_string().contains("older"), "{e}");
    }

    /// §4 update: new capabilities wait for the guardian before the update activates.
    #[tokio::test]
    async fn update_asking_for_more_waits_for_approval() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        let opts = InstallOptions { approved: vec!["read:students".into()], ..unsigned() };
        install(&pool, &b, &w.actor, &v1("1.0.0", "code", &["read:students"], &[]), &opts).await.unwrap();
        let more = v1("1.1.0", "code", &["read:students", "read:grades"], &[]);
        let v = install(&pool, &b, &w.actor, &more, &unsigned()).await.unwrap();
        assert_eq!(v.version, "1.0.0", "still the old version");
        assert_eq!(v.granted, ["read:students"]);
        let p = v.pending.unwrap();
        assert_eq!((p.version.as_str(), p.added.clone()), ("1.1.0", vec!["read:grades".to_string()]));
        assert!(
            approve_update(&pool, &b, &w.actor, "org.example.v1", &["read:everything".into()], &[], None, false)
                .await
                .is_err()
        );
        let both = ["read:students".to_string(), "read:grades".to_string()];
        let v = approve_update(&pool, &b, &w.actor, "org.example.v1", &both, &[], None, false).await.unwrap();
        assert_eq!((v.version.as_str(), v.granted.len(), v.pending.is_none()), ("1.1.0", 2, true));
        // An update that asks for nothing new activates at once.
        let same = v1("1.2.0", "code", &["read:students"], &[]);
        let v = install(&pool, &b, &w.actor, &same, &unsigned()).await.unwrap();
        assert_eq!(v.version, "1.2.0");
    }

    /// §10: unsigned packages need the guardian's override; a tampered signature never installs.
    #[tokio::test]
    async fn signatures_are_checked_at_install() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        let e = install(&pool, &b, &w.actor, &fixture(), &InstallOptions::default()).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "unsigned"), "{e:?}");
        assert!(list(&pool, &w.actor).await.unwrap().is_empty());
        let signed = signing::sign(&fixture(), &signing::test_key(), "Example Press").unwrap();
        let v = install(&pool, &b, &w.actor, &signed, &InstallOptions::default()).await.unwrap();
        assert_eq!(v.signature["status"], "unknown_key");
        let mut files = package::unzip(&signed).unwrap();
        files.insert("courses.json".into(), b"{\"courses\": []}".to_vec());
        let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
        let tampered = package::build(&refs);
        let e = install(&pool, &b, &w.actor, &tampered, &unsigned()).await.unwrap_err();
        assert!(
            matches!(&e, CoreError::Invalid { field, .. } if field == "signature"),
            "even with the override: {e:?}"
        );
    }

    /// §5: a pack's compliance file keeps "verified" only when the maintainers signed it.
    #[tokio::test]
    async fn plugin_compliance_is_trusted_only_from_the_maintainers() {
        let pool = open_in_memory().await.unwrap();
        let yaml = "jurisdiction: US-ZZ
name: Example
version: '1'
last_verified: 2026-11-12
verified: true
sources: [https://example.org]
requirements: []
";
        let id = apply_compliance(&pool, "org.example.a", yaml, false).await.unwrap();
        let v: bool = sqlx::query_scalar("SELECT verified FROM jurisdiction WHERE id=?")
            .bind(&id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(!v);
        let id = apply_compliance(&pool, "org.example.b", yaml, true).await.unwrap();
        let v: bool = sqlx::query_scalar("SELECT verified FROM jurisdiction WHERE id=?")
            .bind(&id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(v);
    }

    #[tokio::test]
    async fn bad_packs_are_refused() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        let o = unsigned();
        assert!(install(&pool, &b, &w.actor, b"not a zip", &o).await.is_err());
        let m = |v: serde_json::Value| build(&[("manifest.json", &v.to_string())]);
        let base = json!({ "id": "org.example.x", "version": "1.0.0", "kind": "content-pack", "title": "X", "provides": [], "files": {} });
        let mut code = base.clone();
        code["kind"] = json!("plugin");
        assert!(install(&pool, &b, &w.actor, &m(code), &o).await.is_err());
        let mut future = base.clone();
        future["min_hearth"] = json!("9.0.0");
        assert!(install(&pool, &b, &w.actor, &m(future), &o).await.unwrap_err().to_string().contains("9.0.0"));
        let mut missing = base.clone();
        missing["provides"] = json!(["courses"]);
        assert!(install(&pool, &b, &w.actor, &m(missing), &o).await.is_err());
        let student = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(install(&pool, &b, &student, &m(base.clone()), &o).await.is_err());
        let unasked = InstallOptions { approved: vec!["read:grades".into()], ..unsigned() };
        assert!(install(&pool, &b, &w.actor, &m(base), &unasked).await.is_err());
        let y = json!({ "id": "org.example.y", "version": "1.0.0", "kind": "content-pack", "title": "Y", "provides": [], "files": {} });
        let traversal = build(&[("manifest.json", &y.to_string()), ("../evil", "x")]);
        assert!(install(&pool, &b, &w.actor, &traversal, &o).await.unwrap_err().to_string().contains("unsafe path"));
    }
}

#[cfg(test)]
mod example_pack {
    use super::*;
    use crate::blobs::BlobStore;
    use crate::courses;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;
    use serde_json::json;

    fn dir() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/packs")
    }

    /// Sign a rebuilt bundled pack with the maintainers' development key (`packs/keys/maintainers-dev.sk`,
    /// never committed). CI only reads the committed, already-signed files.
    fn maintainers_sign(bytes: &[u8]) -> Vec<u8> {
        use base64::Engine;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/keys/maintainers-dev.sk");
        let secret = std::fs::read_to_string(root).expect("packs/keys/maintainers-dev.sk (maintainers only)");
        let b64 = secret.trim().rsplit(':').next().unwrap();
        let seed: [u8; 32] = base64::engine::general_purpose::STANDARD.decode(b64).unwrap().try_into().unwrap();
        signing::sign(bytes, &ed25519_dalek::SigningKey::from_bytes(&seed), signing::MAINTAINERS).unwrap()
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
            std::fs::write(&hpack, maintainers_sign(&build(&refs))).unwrap();
        }
        let bytes = std::fs::read(&hpack).expect("packs/assessments/demo-math.hpack");
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let blobs = BlobStore::new(&std::env::temp_dir().join(format!("hearth-demo-{}", crate::ids::new_id())));
        let v = install(&pool, &blobs, &w.actor, &bytes, &InstallOptions::default()).await.unwrap();
        assert_eq!(v.provides, ["assessment"]);
        assert_eq!(v.signature["status"], "verified", "bundled packs are signed by the maintainers");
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
        set_enabled(&pool, &blobs, &w.actor, &v.id, false, None, false).await.unwrap();
        assert!(engine::list(&pool, &w.actor).await.unwrap().is_empty());
        uninstall(&pool, &w.actor, &v.id, true).await.unwrap();
        assert_eq!(engine::attempts(&pool, &w.actor, Some(&w.eli)).await.unwrap().len(), 1);
        assert!(report::report(&pool, &w.actor, &at.id).await.is_ok());
        // Reinstalling the same pack takes its kept assessment back (and keeps the attempt).
        install(&pool, &blobs, &w.actor, &bytes, &InstallOptions::default()).await.unwrap();
        assert_eq!(engine::list(&pool, &w.actor).await.unwrap().len(), 1);
        assert_eq!(engine::attempts(&pool, &w.actor, Some(&w.eli)).await.unwrap().len(), 1);
    }

    /// S206, S254: the v1 example pack validates, installs, and its course and overlay appear
    /// (`UPDATE_PACK_FIXTURES=1` rebuilds and re-signs it).
    #[tokio::test]
    async fn example_faith_pack() {
        let src = dir().join("example-faith");
        let names = ["manifest.json", "content/courses.json", "content/overlay.ics"];
        if std::env::var("UPDATE_PACK_FIXTURES").is_ok() {
            let files: Vec<(&str, Vec<u8>)> = names.iter().map(|n| (*n, std::fs::read(src.join(n)).unwrap())).collect();
            let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (*n, b.as_slice())).collect();
            let bytes = package::build(&refs);
            std::fs::write(dir().join("example-faith.hpack"), maintainers_sign(&bytes)).unwrap();
        }
        let bytes = std::fs::read(dir().join("example-faith.hpack")).expect("fixtures/packs/example-faith.hpack");
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let blobs = BlobStore::new(&std::env::temp_dir().join(format!("hearth-example-{}", crate::ids::new_id())));
        // The bundled package is exactly the v1 source, and valid.
        let p = package::read(&bytes, env!("CARGO_PKG_VERSION")).expect("a valid v1 package");
        let mut want = names.to_vec();
        want.sort();
        assert_eq!(p.files.keys().map(String::as_str).collect::<Vec<_>>(), want);
        for n in names {
            assert_eq!(
                p.files[n],
                std::fs::read(src.join(n)).unwrap(),
                "{n} is out of date: rebuild with UPDATE_PACK_FIXTURES=1"
            );
        }
        let v = install(&pool, &blobs, &w.actor, &bytes, &InstallOptions::default()).await.unwrap();
        assert_eq!(v.name, "Example Faith Studies (example pack)");
        assert_eq!((v.id.as_str(), v.api.as_str(), v.kind.as_str()), ("org.hearth.example.faith", "1", "content"));
        assert_eq!(v.signature["publisher"], signing::MAINTAINERS);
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

    /// S255: `org.hearth.example.reading-report` installs and its report renders from the fixture
    /// household (`UPDATE_PACK_FIXTURES=1` rebuilds and re-signs `packs/plugins/reading-report.hpack`
    /// from `plugins/reading-report` and `fixtures/plugins/reading-report.wasm`).
    #[tokio::test(flavor = "multi_thread")]
    async fn example_reading_report() {
        use crate::books::{self, BookInput, reading};
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let hpack = root.join("packs/plugins/reading-report.hpack");
        if std::env::var("UPDATE_PACK_FIXTURES").is_ok() {
            let src = root.join("plugins/reading-report");
            let m = std::fs::read(src.join("manifest.json")).unwrap();
            let ui = std::fs::read(src.join("ui/report.json")).unwrap();
            let wasm = std::fs::read(root.join("fixtures/plugins/reading-report.wasm")).unwrap();
            let bytes = package::build(&[("manifest.json", &m), ("ui/report.json", &ui), ("plugin.wasm", &wasm)]);
            std::fs::write(&hpack, maintainers_sign(&bytes)).unwrap();
        }
        let bytes = std::fs::read(&hpack).expect("packs/plugins/reading-report.hpack");
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let blobs = BlobStore::new(&std::env::temp_dir().join(format!("hearth-rr-{}", crate::ids::new_id())));
        let preview = crate::plugins::preview(&pool, &w.actor, &bytes, &[]).await.unwrap();
        assert_eq!(preview.signature["status"], "verified");
        let opts = InstallOptions { approved: preview.requested.clone(), ..Default::default() };
        let v = install(&pool, &blobs, &w.actor, &bytes, &opts).await.unwrap();
        assert_eq!((v.id.as_str(), v.kind.as_str()), ("org.hearth.example.reading-report", "code"));

        let book = |title: &str| BookInput { title: title.into(), kind: "reading".into(), ..Default::default() };
        let charlotte = books::create(&pool, &w.actor, book("Charlotte's Web")).await.unwrap();
        let hatchet = books::create(&pool, &w.actor, book("Hatchet")).await.unwrap();
        let start = |student: &str, book: &str| reading::StartInput {
            student_id: student.into(),
            book_id: book.into(),
            started_on: "2026-08-20".into(),
            read_together: false,
        };
        let eli = reading::start(&pool, &w.actor, start(&w.eli, &charlotte.id)).await.unwrap();
        let june = reading::start(&pool, &w.actor, start(&w.june, &hatchet.id)).await.unwrap();
        for (entry, on, minutes) in [
            (&eli.id, "2026-11-10", 30),
            (&eli.id, "2026-11-11", 25),
            (&june.id, "2026-11-03", 20),
            (&eli.id, "2026-09-01", 99),
        ] {
            let s = reading::SessionInput {
                entry_id: entry.clone(),
                on_date: on.into(),
                minutes: Some(minutes),
                pages: None,
                chapters: None,
            };
            reading::log_session(&pool, &w.actor, s).await.unwrap();
        }
        let now = chrono::DateTime::parse_from_rfc3339("2026-11-12T15:00:00Z").unwrap().to_utc();
        let opts = runtime::RunOptions { now: Some(now), ..Default::default() };
        let doc =
            slots::render(&pool, &blobs, &w.actor, &v.id, "progress.report", "ui/report.json", Value::Null, &opts)
                .await
                .unwrap();
        assert_eq!(doc["title"], "Reading minutes by week");
        assert_eq!(doc["blocks"][0]["value"], "55 min", "this week: Eli's 30 + 25");
        let chart = &doc["blocks"][1];
        assert_eq!(chart["x"], json!(["Oct 5", "Oct 12", "Oct 19", "Oct 26", "Nov 2", "Nov 9"]));
        assert_eq!(chart["series"][0], json!({ "name": "Eli", "values": [0, 0, 0, 0, 0, 55] }));
        assert_eq!(chart["series"][1], json!({ "name": "June", "values": [0, 0, 0, 0, 20, 0] }));
        let table = &doc["blocks"][2];
        assert_eq!(table["columns"], json!(["Week of", "Eli", "June"]));
        assert_eq!(table["rows"][0], json!(["Nov 9", 55, 0]));
        // One student's tab shows only that student.
        let one = slots::render(
            &pool,
            &blobs,
            &w.actor,
            &v.id,
            "progress.report",
            "ui/report.json",
            json!({ "student_id": w.june }),
            &opts,
        )
        .await
        .unwrap();
        assert_eq!(one["blocks"][2]["columns"], json!(["Week of", "June"]));
        // The CSV export has the same numbers.
        let r = actions::run(&pool, &blobs, &w.actor, &v.id, "export_csv", json!({}), &opts).await.unwrap();
        let file = r.download.unwrap();
        use base64::Engine;
        let csv =
            String::from_utf8(base64::engine::general_purpose::STANDARD.decode(file.data_base64).unwrap()).unwrap();
        assert_eq!(csv.lines().next(), Some("week_of,Eli,June"));
        assert_eq!(csv.lines().last(), Some("2026-11-09,55,0"));
        // It reads only what it asked for, and proposes nothing.
        let calls = audit_log::list(&pool, &w.actor, Some(&v.id), 100).await.unwrap();
        assert!(calls.iter().all(|c| c.allowed));
        let drafts: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_draft").fetch_one(&pool).await.unwrap();
        assert_eq!(drafts, 0);
    }

    /// S256: `org.hearth.example.spaced-review`: finishing a section creates two pending review
    /// drafts, 3 and 10 days out (`UPDATE_PACK_FIXTURES=1` rebuilds `packs/plugins/spaced-review.hpack`).
    #[tokio::test(flavor = "multi_thread")]
    async fn example_spaced_review() {
        use crate::books::{BookInput, structure, textbooks};
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let hpack = root.join("packs/plugins/spaced-review.hpack");
        if std::env::var("UPDATE_PACK_FIXTURES").is_ok() {
            let m = std::fs::read(root.join("plugins/spaced-review/manifest.json")).unwrap();
            let wasm = std::fs::read(root.join("fixtures/plugins/spaced-review.wasm")).unwrap();
            let bytes = package::build(&[("manifest.json", &m), ("plugin.wasm", &wasm)]);
            std::fs::write(&hpack, maintainers_sign(&bytes)).unwrap();
        }
        let bytes = std::fs::read(&hpack).expect("packs/plugins/spaced-review.hpack");
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let blobs = BlobStore::new(&std::env::temp_dir().join(format!("hearth-sr-{}", crate::ids::new_id())));
        let preview = crate::plugins::preview(&pool, &w.actor, &bytes, &[]).await.unwrap();
        assert_eq!(preview.signature["status"], "verified");
        assert!(preview.requested.contains(&"events:textbook.section_done".to_string()));
        let opts = InstallOptions { approved: preview.requested.clone(), ..Default::default() };
        let v = install(&pool, &blobs, &w.actor, &bytes, &opts).await.unwrap();

        let course = courses::create(
            &pool,
            &w.actor,
            courses::CourseInput {
                title: "Math 5".into(),
                grading_scheme: "points".into(),
                student_ids: vec![w.eli.clone()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let tb = textbooks::add(
            &pool,
            &w.actor,
            textbooks::TextbookInput {
                book: Some(BookInput { title: "Prealgebra".into(), kind: "textbook".into(), ..Default::default() }),
                student_id: w.eli.clone(),
                course_id: Some(course.row.id.clone()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let section = structure::upsert(
            &pool,
            &w.actor,
            structure::NodeInput {
                textbook_id: tb.row.id.clone(),
                kind: "section".into(),
                number: Some("4.2".into()),
                title: Some("Fractions".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        structure::set_status(&pool, &w.actor, &section.id, "done").await.unwrap();
        let drafts = || async { crate::drafts::list(&pool, &w.actor, Some("pending")).await.unwrap() };
        assert!(drafts().await.is_empty(), "delivery is asynchronous");
        let now = chrono::DateTime::parse_from_rfc3339("2026-11-12T15:00:00Z").unwrap().to_utc();
        let run = runtime::RunOptions { now: Some(now), ..Default::default() };
        let b = blobs.clone();
        let report = events::deliver(&pool, &move |_: &str| b.clone(), &run).await.unwrap();
        assert_eq!((report.delivered, report.failed), (1, 0));
        let mut pending = drafts().await;
        pending.sort_by(|a, b| a.payload["data"]["dueDate"].as_str().cmp(&b.payload["data"]["dueDate"].as_str()));
        assert_eq!(pending.len(), 2);
        assert!(pending.iter().all(|d| d.source == "plugin" && d.target_type.as_deref() == Some("assignments")));
        let due: Vec<&str> = pending.iter().map(|d| d.payload["data"]["dueDate"].as_str().unwrap()).collect();
        assert_eq!(due, ["2026-11-15", "2026-11-22"]);
        assert_eq!(pending[0].payload["data"]["title"], "Quick review 1 of 2: Prealgebra");
        assert_eq!(pending[0].payload["data"]["structureNodeId"], section.id.as_str());
        // Each draft is a valid assignment the guardian can accept as is.
        let before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM assignment").fetch_one(&pool).await.unwrap();
        for d in &pending {
            let a: crate::assignments::AssignmentInput = serde_json::from_value(d.payload["data"].clone()).unwrap();
            crate::assignments::create(&pool, &w.actor, a).await.unwrap();
        }
        let after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM assignment").fetch_one(&pool).await.unwrap();
        assert_eq!(after, before + 2);
        // Marking it done again sends nothing new.
        structure::set_status(&pool, &w.actor, &section.id, "done").await.unwrap();
        let b = blobs.clone();
        assert_eq!(events::deliver(&pool, &move |_: &str| b.clone(), &run).await.unwrap().delivered, 0);
        let _ = v;
    }
}

/// ADR-177: on a hosted Hearth each household installs content packs into its own catalog.
#[cfg(test)]
mod hosted_tests {
    use super::*;
    use crate::blobs::BlobStore;
    use crate::db::open_in_memory;
    use crate::ids::new_id;
    use crate::scheduler::testkit::week;
    use serde_json::json;

    /// The test pack without its compliance file: content only.
    fn content_pack() -> Vec<u8> {
        let mut files = package::unzip(&super::tests::fixture()).unwrap();
        files.remove("pack.yaml");
        let mut m: Value = serde_json::from_slice(&files["manifest.json"]).unwrap();
        m["provides"] = json!(["courses", "templates", "resources", "calendar-overlay"]);
        m["files"].as_object_mut().unwrap().remove("compliance");
        files.insert("manifest.json".into(), m.to_string().into_bytes());
        let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
        package::build(&refs)
    }

    fn hosted() -> InstallOptions {
        InstallOptions { allow_unsigned: true, hosted: true, ..Default::default() }
    }

    fn blobs() -> BlobStore {
        BlobStore::new(&std::env::temp_dir().join(format!("hearth-hosted-{}", new_id())))
    }

    async fn second_household(pool: &Pool) -> Actor {
        let (_, g) = crate::auth::users::signup_guardian(
            pool,
            crate::auth::users::SetupGuardian {
                guardian_name: "Ada".into(),
                login: "ada".into(),
                password: "another long password".into(),
                household_name: "Other Homeschool".into(),
                jurisdiction_id: "US-TX".into(),
                timezone: "America/Chicago".into(),
            },
        )
        .await
        .unwrap();
        g.actor().unwrap()
    }

    /// Every row of the catalog tables, and every course link, that belongs to `household`.
    async fn rows_of(pool: &Pool, household: &str) -> Vec<String> {
        let mut out = Vec::new();
        for t in crate::export::scope::CATALOG {
            let cols: Vec<String> =
                sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT name FROM pragma_table_info('{t}')")))
                    .fetch_all(pool)
                    .await
                    .unwrap();
            let pairs: Vec<String> = cols.iter().map(|c| format!("'{c}', \"{c}\"")).collect();
            let rows: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT json_object({}) FROM \"{t}\" WHERE household_id=? ORDER BY rowid",
                pairs.join(", ")
            )))
            .bind(household)
            .fetch_all(pool)
            .await
            .unwrap();
            out.extend(rows.into_iter().map(|r| format!("{t}:{r}")));
        }
        let links: Vec<String> = sqlx::query_scalar(
            "SELECT cr.course_id || '>' || cr.resource_id FROM course_resource cr JOIN course c ON c.id = cr.course_id
             WHERE c.household_id=? ORDER BY 1",
        )
        .bind(household)
        .fetch_all(pool)
        .await
        .unwrap();
        out.extend(links);
        out
    }

    /// The pack's templates and resources a household sees.
    async fn seen(pool: &Pool, household: &str) -> (Vec<String>, Vec<String>) {
        let t = templates::list(pool, household).await.unwrap().into_iter().map(|t| t.key).filter(|k| k.contains('/'));
        let r =
            library::resources(pool, household).await.unwrap().into_iter().map(|r| r.id).filter(|k| k.contains('/'));
        (t.collect(), r.collect())
    }

    #[tokio::test]
    async fn two_hosted_households_each_keep_their_own_catalog() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let (a, b) = (w.actor.clone(), second_household(&pool).await);
        let (blobs_a, blobs_b) = (blobs(), blobs());
        let pack = content_pack();
        let v = install(&pool, &blobs_a, &a, &pack, &hosted()).await.unwrap();
        install(&pool, &blobs_b, &b, &pack, &hosted()).await.unwrap();
        // Each household's copy is its own rows, with its own ids.
        let (ta, ra) = seen(&pool, &a.household_id).await;
        let (tb, rb) = seen(&pool, &b.household_id).await;
        assert_eq!(ta, [format!("org.example.test-pack/template/nature-journal@{}", a.household_id)]);
        assert_eq!(tb, [format!("org.example.test-pack/template/nature-journal@{}", b.household_id)]);
        assert_eq!(ra, [format!("org.example.test-pack/resource/field-guide@{}", a.household_id)]);
        assert_eq!(rb.len(), 1);
        assert_ne!(ra, rb);
        // The built-ins are shared and read-only: both see them.
        assert!(templates::list(&pool, &b.household_id).await.unwrap().iter().any(|t| t.key == "aops-section"));
        let shared = library::resources(&pool, &b.household_id).await.unwrap();
        assert!(shared.iter().any(|r| r.id == "core-resources:khan-academy"));
        // B cannot use A's template or link A's resource.
        assert!(matches!(templates::get(&pool, &b.household_id, &ta[0]).await, Err(CoreError::NotFound(_))));
        let course_b = crate::courses::create(
            &pool,
            &b,
            crate::courses::CourseInput {
                title: "B course".into(),
                grading_scheme: "complete".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let e = library::add_to_course(&pool, &b, &ra[0], &course_b.row.id).await;
        assert!(matches!(e, Err(CoreError::NotFound(_))), "{e:?}");
        library::add_to_course(&pool, &b, &rb[0], &course_b.row.id).await.unwrap();
        // A uses its own copy.
        let course_a: String =
            sqlx::query_scalar("SELECT id FROM course WHERE household_id=? AND title='Nature Study'")
                .bind(&a.household_id)
                .fetch_one(&pool)
                .await
                .unwrap();
        library::add_to_course(&pool, &a, &ra[0], &course_a).await.unwrap();
        // A's switch is A's: disabling hides A's copy only.
        set_enabled(&pool, &blobs_a, &a, &v.id, false, None, true).await.unwrap();
        assert_eq!(seen(&pool, &a.household_id).await, (vec![], vec![]));
        assert_eq!(seen(&pool, &b.household_id).await, (tb.clone(), rb.clone()));
        set_enabled(&pool, &blobs_a, &a, &v.id, true, None, true).await.unwrap();
        // B's uninstall touches B's rows only: A's are unchanged and A's course link stays.
        let before = rows_of(&pool, &a.household_id).await;
        assert!(before.iter().any(|r| r == &format!("{course_a}>{}", ra[0])));
        let summary = uninstall_preview(&pool, &b, &v.id).await.unwrap();
        assert_eq!((summary.removes.get("templates"), summary.removes.get("calendarDates")), (Some(&1), Some(&1)));
        uninstall(&pool, &b, &v.id, true).await.unwrap();
        assert_eq!(rows_of(&pool, &a.household_id).await, before, "A's catalog is untouched");
        assert!(rows_of(&pool, &b.household_id).await.is_empty());
        assert_eq!(seen(&pool, &a.household_id).await, (ta.clone(), ra.clone()));
        // B's export has the shared built-ins and B's own rows, never A's.
        install(&pool, &blobs_b, &b, &pack, &hosted()).await.unwrap();
        let snap = crate::export::snapshot_household(&pool, &b.household_id).await.unwrap();
        let text = serde_json::to_string(&snap.tables).unwrap();
        assert!(!text.contains(&a.household_id), "nothing of A's in B's export");
        assert!(text.contains(&format!("nature-journal@{}", b.household_id)));
        assert!(text.contains("core-resources:khan-academy"));
        // Deleting B removes B's catalog rows only.
        crate::privacy::delete_household(&pool, &blobs_b, &b, "Other Homeschool", true).await.unwrap();
        assert!(rows_of(&pool, &b.household_id).await.is_empty());
        assert_eq!(rows_of(&pool, &a.household_id).await, before);
        assert!(templates::list(&pool, &a.household_id).await.unwrap().iter().any(|t| t.key == "aops-section"));
    }

    #[tokio::test]
    async fn a_hosted_household_installs_content_packs_only() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        let e = install(&pool, &b, &w.actor, &super::tests::fixture(), &hosted()).await.unwrap_err();
        assert!(matches!(&e, CoreError::Forbidden(m) if m.contains("compliance pack")), "{e:?}");
        let code = super::tests::v1("1.0.0", "code", &[], &[]);
        let e = install(&pool, &b, &w.actor, &code, &hosted()).await.unwrap_err();
        assert!(matches!(&e, CoreError::Forbidden(m) if m.contains("code plugin")), "{e:?}");
        assert!(list(&pool, &w.actor).await.unwrap().is_empty(), "nothing was installed");
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM jurisdiction WHERE source_pack_id IS NOT NULL")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(n, 0);
        // A content pack installs, and a desktop still installs the others.
        install(&pool, &b, &w.actor, &content_pack(), &hosted()).await.unwrap();
        let unsigned = InstallOptions { allow_unsigned: true, ..Default::default() };
        install(&pool, &b, &w.actor, &code, &unsigned).await.unwrap();
    }

    /// A jurisdiction is shared. Household A installed a compliance pack before the database was
    /// served hosted (an import, say); B's content pack with the same id can't remove A's state,
    /// not by installing, updating or uninstalling it, and B's summary doesn't count it.
    #[tokio::test]
    async fn a_content_pack_never_removes_another_households_jurisdiction() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let (a, b) = (w.actor.clone(), second_household(&pool).await);
        let unsigned = InstallOptions { allow_unsigned: true, ..Default::default() };
        install(&pool, &blobs(), &a, &super::tests::fixture(), &unsigned).await.unwrap();
        let j = "org.example.test-pack/compliance/US-ZZ";
        sqlx::query(
            "INSERT INTO requirement (id, jurisdiction_id, key, level, kind, title, body, rule_json, sources_json)
             VALUES ('r1', ?, 'notice', 'required', 'annual', 'Notice', 'Send a notice', '{}', '[]')",
        )
        .bind(j)
        .execute(&pool)
        .await
        .unwrap();
        let state = |pool: Pool| async move {
            sqlx::query_scalar::<_, String>(
                "SELECT json_object('j', (SELECT json_group_array(id) FROM jurisdiction WHERE id LIKE 'org.example%'),
                 'r', (SELECT json_group_array(id) FROM requirement WHERE jurisdiction_id LIKE 'org.example%'))",
            )
            .fetch_one(&pool)
            .await
            .unwrap()
        };
        let before = state(pool.clone()).await;
        assert!(before.contains(j) && before.contains("r1"), "{before}");
        let bb = blobs();
        install(&pool, &bb, &b, &content_pack(), &hosted()).await.unwrap();
        install(&pool, &bb, &b, &content_pack(), &hosted()).await.unwrap(); // an update
        let summary = uninstall_preview(&pool, &b, "org.example.test-pack").await.unwrap();
        assert_eq!(summary.removes.get("compliance"), None, "{summary:?}");
        uninstall(&pool, &b, "org.example.test-pack", true).await.unwrap();
        assert_eq!(state(pool.clone()).await, before, "A's jurisdiction and requirements stay");
        // While another household has chosen it, A's own uninstall keeps it too.
        sqlx::query("UPDATE household SET jurisdiction_id=? WHERE id=?")
            .bind(j)
            .bind(&b.household_id)
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(
            uninstall_preview(&pool, &a, "org.example.test-pack").await.unwrap().removes.get("compliance"),
            None
        );
        uninstall(&pool, &a, "org.example.test-pack", true).await.unwrap();
        assert_eq!(state(pool.clone()).await, before);
    }

    /// An install keeps the ids it was made with. A pack installed before the Hearth was hosted
    /// keeps its plain ids when it is re-enabled or updated on the hosted Hearth: no second copy of
    /// each row, and its course links stay. A fresh install there gets household ids.
    #[tokio::test]
    async fn an_install_keeps_its_ids_when_the_hearth_becomes_hosted() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let a = w.actor.clone();
        let b = blobs();
        let unsigned = InstallOptions { allow_unsigned: true, ..Default::default() };
        let v = install(&pool, &b, &a, &content_pack(), &unsigned).await.unwrap();
        let plain = (
            vec!["org.example.test-pack/template/nature-journal".to_string()],
            vec!["org.example.test-pack/resource/field-guide".to_string()],
        );
        assert_eq!(seen(&pool, &a.household_id).await, plain);
        let course: String = sqlx::query_scalar("SELECT id FROM course WHERE household_id=? AND title='Nature Study'")
            .bind(&a.household_id)
            .fetch_one(&pool)
            .await
            .unwrap();
        library::add_to_course(&pool, &a, &plain.1[0], &course).await.unwrap();
        let link = format!("{course}>{}", plain.1[0]);
        // Now served hosted: disable, enable and update.
        set_enabled(&pool, &b, &a, &v.id, false, None, true).await.unwrap();
        set_enabled(&pool, &b, &a, &v.id, true, None, true).await.unwrap();
        install(&pool, &b, &a, &content_pack(), &hosted()).await.unwrap();
        assert_eq!(seen(&pool, &a.household_id).await, plain, "one copy, with the ids it had");
        assert!(rows_of(&pool, &a.household_id).await.contains(&link), "the course link stays");
        let packs: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM pack WHERE id LIKE '%@%'").fetch_one(&pool).await.unwrap();
        assert_eq!(packs, 0);
        // A fresh install on the hosted Hearth has household ids.
        uninstall(&pool, &a, &v.id, true).await.unwrap();
        install(&pool, &b, &a, &content_pack(), &hosted()).await.unwrap();
        let (t, r) = seen(&pool, &a.household_id).await;
        assert_eq!(t, [format!("{}@{}", plain.0[0], a.household_id)]);
        assert_eq!(r, [format!("{}@{}", plain.1[0], a.household_id)]);
    }

    /// `put_definition`'s null-safe owner test (`IS NOT DISTINCT FROM`, ADR-178): a household
    /// replaces its own row or an unowned one, never another household's.
    #[tokio::test]
    async fn put_definition_replaces_only_its_own_row() {
        let pool = open_in_memory().await.unwrap();
        let a = crate::household::create(&pool, "A", "US-TX", "America/Chicago").await.unwrap();
        let b = crate::household::create(&pool, "B", "US-TX", "America/Chicago").await.unwrap();
        let owner = |household| Owner { plugin: "org.example.p", household, qualified: false };
        let body = |s: &str| -> (String, Option<String>) { (json!({ "v": s }).to_string(), None) };
        let row = |id: String| {
            let pool = pool.clone();
            async move {
                sqlx::query_as::<_, (String, Option<String>)>(
                    "SELECT body_json, household_id FROM plugin_definition WHERE id=?",
                )
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap()
            }
        };
        let id = put_definition(&pool, &owner(&a.id), "structure", "s", &json!({ "v": "1" })).await.unwrap();
        put_definition(&pool, &owner(&a.id), "structure", "s", &json!({ "v": "2" })).await.unwrap();
        assert_eq!(row(id.clone()).await, (body("2").0, Some(a.id.clone())));
        let other = put_definition(&pool, &owner(&b.id), "structure", "s", &json!({ "v": "3" })).await;
        assert!(matches!(other, Err(CoreError::Conflict(_))), "{other:?}");
        assert_eq!(row(id.clone()).await.1, Some(a.id.clone()));
        // An unowned row (from before household catalogs) is adopted.
        sqlx::query("UPDATE plugin_definition SET household_id=NULL WHERE id=?")
            .bind(&id)
            .execute(&pool)
            .await
            .unwrap();
        put_definition(&pool, &owner(&b.id), "structure", "s", &json!({ "v": "4" })).await.unwrap();
        assert_eq!(row(id).await, (body("4").0, Some(b.id.clone())));
    }
}
