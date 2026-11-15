//! Installing plugins per Plugin API v1 §4 (`docs/addendum/PLUGIN_API.md`).
//!
//! - **Install** records the package per household (`plugin_install`) and applies its definitions,
//!   every one namespaced `<plugin id>/<kind>/<key>` and tagged `source_pack_id`.
//! - **Disable** hides the pack's definitions; nothing is deleted (`active_install` view).
//!
//! Every definition goes into the installing household's own catalog (ADR-177): its rows carry
//! the household, every read shows a household its own rows and the shared built-ins only, and an
//! uninstall or update touches that household's rows only. On a hosted Hearth (`hosted`, from the
//! server's configuration) an install made there has ids that also carry the household (kept by the
//! install, `qualified_ids`), and a household may install content packs only
//! ([`super::hosted_refusal`]).
//! - **Uninstall** first returns a summary; on confirm it removes the pack's definitions and keeps
//!   the household's data made from them (courses, categories in use, taken assessments), detached.
//! - **Update** replaces the pack's definitions in place. A version that asks for capabilities the
//!   guardian has not granted waits as a pending update until the guardian approves it again.
//!
//! Pre-v1 content packs (no `api` key) are read by the legacy loader as the previous API major.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::manifest::{Kind, semver};
use super::{namespaced, package, slug};
use crate::auth::Actor;
use crate::blobs::BlobStore;
use crate::db::Pool;
use crate::time::now_iso;
use crate::{CoreError, CoreResult, audit, courses, lessons, library, templates};

fn bad(m: impl Into<String>) -> CoreError {
    CoreError::invalid("pack", m)
}

/// A pending update that needs the guardian's approval (it asks for new capabilities).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Pending {
    pub version: String,
    pub blob: String,
    pub requested: Vec<String>,
    pub added: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PluginView {
    pub id: String,
    pub name: String,
    pub version: String,
    pub api: String,
    pub kind: String,
    pub enabled: bool,
    pub paused: bool,
    pub description: String,
    pub authors: Vec<String>,
    pub license: Option<String>,
    pub provides: Vec<String>,
    pub granted: Vec<String>,
    pub requested: Vec<String>,
    pub events: Vec<String>,
    /// Declared actions (`{ id, label, confirm }`), shown as buttons.
    pub actions: Vec<Value>,
    /// The manifest declares a `config_schema`: Settings → Plugins shows its settings form.
    pub has_config: bool,
    /// The manifest offers its actions to AI apps (`mcp.expose_actions`, Plugin API §9).
    pub exposes_actions: bool,
    /// The guardian's "Allow in AI apps" switch (ADR-172); off by default.
    pub ai_apps_allowed: bool,
    pub pending: Option<Pending>,
    pub signature: Value,
    pub installed_at: String,
    pub updated_at: String,
}

#[derive(sqlx::FromRow)]
struct Row {
    plugin_id: String,
    api: String,
    kind: String,
    version: String,
    name: String,
    manifest_json: String,
    package_blob: String,
    granted_json: String,
    pending_json: Option<String>,
    enabled: bool,
    paused: bool,
    mcp_allowed: bool,
    signature_json: String,
    installed_at: String,
    updated_at: String,
    /// The install's rows have household-qualified ids ([`super::Owner`]); set once, when the
    /// install is made, so a later change to `[server] hosted` never changes them.
    qualified_ids: bool,
}

impl Row {
    fn view(&self) -> PluginView {
        let m: Value = serde_json::from_str(&self.manifest_json).unwrap_or(Value::Null);
        let strings = |v: &Value| -> Vec<String> {
            v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default()
        };
        let provides = match &m["provides"] {
            Value::Object(o) => o.keys().cloned().collect(),
            other => strings(other),
        };
        PluginView {
            id: self.plugin_id.clone(),
            name: self.name.clone(),
            version: self.version.clone(),
            api: self.api.clone(),
            kind: self.kind.clone(),
            enabled: self.enabled,
            paused: self.paused,
            description: m["description"].as_str().unwrap_or_default().to_string(),
            authors: m["authors"]
                .as_array()
                .map(|a| a.iter().filter_map(|x| x["name"].as_str().map(str::to_string)).collect())
                .unwrap_or_default(),
            license: m["license"].as_str().map(str::to_string),
            provides,
            granted: serde_json::from_str(&self.granted_json).unwrap_or_default(),
            requested: {
                let mut caps = strings(&m["capabilities"]);
                for e in strings(&m["events"]) {
                    let c = format!("events:{e}");
                    if !caps.contains(&c) {
                        caps.push(c);
                    }
                }
                caps
            },
            events: strings(&m["events"]),
            actions: m["actions"].as_array().cloned().unwrap_or_default(),
            has_config: m["config_schema"].is_object(),
            exposes_actions: serde_json::from_value::<super::manifest::Manifest>(m.clone())
                .is_ok_and(|m| super::mcp::exposes(&m)),
            ai_apps_allowed: self.mcp_allowed,
            pending: self.pending_json.as_deref().and_then(|p| serde_json::from_str(p).ok()),
            signature: serde_json::from_str(&self.signature_json).unwrap_or(json!({})),
            installed_at: self.installed_at.clone(),
            updated_at: self.updated_at.clone(),
        }
    }
}

const COLS: &str = "plugin_id, api, kind, version, name, manifest_json, package_blob, granted_json, pending_json, enabled, paused, mcp_allowed, signature_json, installed_at, updated_at, qualified_ids";

async fn row(pool: &Pool, household: &str, id: &str) -> CoreResult<Option<Row>> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLS} FROM plugin_install WHERE household_id=? AND plugin_id=?"
    )))
    .bind(household)
    .bind(id)
    .fetch_optional(pool)
    .await?)
}

pub async fn view(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<PluginView> {
    Ok(row(pool, &actor.household_id, id).await?.ok_or_else(|| CoreError::not_found("plugin"))?.view())
}

pub async fn list(pool: &Pool, actor: &Actor) -> CoreResult<Vec<PluginView>> {
    actor.require_adult()?;
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLS} FROM plugin_install WHERE household_id=? ORDER BY name"
    )))
    .bind(&actor.household_id)
    .fetch_all(pool)
    .await?;
    Ok(rows.iter().map(Row::view).collect())
}

/// What a package is, read without installing anything.
pub enum Loaded {
    V1(Box<package::Package>),
    Legacy(Box<super::Pack>),
}

impl Loaded {
    pub fn id(&self) -> &str {
        match self {
            Loaded::V1(p) => &p.manifest.id,
            Loaded::Legacy(p) => &p.manifest.id,
        }
    }
    pub fn version(&self) -> &str {
        match self {
            Loaded::V1(p) => &p.manifest.version,
            Loaded::Legacy(p) => &p.manifest.version,
        }
    }
    pub fn name(&self) -> &str {
        match self {
            Loaded::V1(p) => &p.manifest.name,
            Loaded::Legacy(p) => &p.manifest.title,
        }
    }
    fn api(&self) -> &'static str {
        match self {
            Loaded::V1(_) => "1",
            Loaded::Legacy(_) => "0",
        }
    }
    pub fn kind(&self) -> &'static str {
        match self {
            Loaded::V1(p) if p.manifest.kind == Kind::Code => "code",
            _ => "content",
        }
    }
    pub fn requested(&self) -> Vec<String> {
        match self {
            Loaded::V1(p) => {
                // Subscribing to an event is a grant too (`events:<event>`), shown on the install screen.
                let mut caps = p.manifest.capabilities.clone();
                for e in &p.manifest.events {
                    let c = format!("events:{e}");
                    if !caps.contains(&c) {
                        caps.push(c);
                    }
                }
                caps
            }
            Loaded::Legacy(_) => vec![],
        }
    }
    /// Does the package carry a compliance pack (a jurisdiction's requirements)?
    pub fn provides_compliance(&self) -> bool {
        match self {
            Loaded::V1(p) => p.manifest.provides.contains_key("compliance"),
            Loaded::Legacy(p) => p.manifest.provides.iter().any(|x| x == "compliance"),
        }
    }
    pub fn manifest_json(&self) -> CoreResult<String> {
        match self {
            Loaded::V1(p) => serde_json::to_string(&p.manifest),
            Loaded::Legacy(p) => serde_json::to_string(&p.manifest),
        }
        .map_err(CoreError::internal)
    }
}

/// Read a package of either API major.
pub fn load(bytes: &[u8]) -> CoreResult<Loaded> {
    let files = package::unzip(bytes)?;
    let m: Value = files
        .get("manifest.json")
        .and_then(|b| serde_json::from_slice(b).ok())
        .ok_or_else(|| bad("manifest.json is missing or not JSON"))?;
    if m.get("api").is_some() {
        Ok(Loaded::V1(Box::new(package::read(bytes, env!("CARGO_PKG_VERSION"))?)))
    } else {
        Ok(Loaded::Legacy(Box::new(super::open(bytes)?)))
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallOptions {
    /// Capabilities the guardian approved on the install screen (a subset of those requested).
    #[serde(default)]
    pub approved: Vec<String>,
    /// The guardian chose to install an unsigned package anyway, after the warning (§10).
    #[serde(default)]
    pub allow_unsigned: bool,
    /// Publisher keys this Hearth trusts, from configuration (never from the request).
    #[serde(skip)]
    pub trusted: Vec<super::signing::TrustedKey>,
    /// On a hosted Hearth, from configuration (never from the request): `hearth_init` reaches
    /// public internet addresses only, as every other run does (ADR-160).
    #[serde(skip)]
    pub public_only: Option<Guard>,
    /// A hosted Hearth, from configuration (never from the request): a fresh install's ids carry the
    /// household, and code plugins and compliance packs are refused (ADR-177).
    #[serde(skip)]
    pub hosted: bool,
}

/// The resolver that keeps a plugin's `hearth_http` on public addresses ([`crate::egress`]).
pub type Guard = std::sync::Arc<dyn crate::egress::Resolve>;

/// What the install screen shows before anything is installed (§10).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub id: String,
    pub name: String,
    pub version: String,
    pub api: String,
    pub kind: String,
    pub description: String,
    pub authors: Vec<String>,
    pub license: Option<String>,
    pub provides: Vec<String>,
    /// Every capability asked for, including `events:<event>` for each subscribed event.
    pub requested: Vec<String>,
    pub events: Vec<String>,
    pub actions: Vec<Value>,
    /// `{ status, publisher?, reason? }`: verified, unknown_key, unsigned or invalid.
    pub signature: Value,
    /// The version already installed, when this is an update.
    pub installed_version: Option<String>,
    /// Capabilities already granted (an update keeps them).
    pub granted: Vec<String>,
    /// Capabilities an update asks for that were not granted before.
    pub added: Vec<String>,
}

/// Read a package for the install screen without installing it.
pub async fn preview(
    pool: &Pool,
    actor: &Actor,
    bytes: &[u8],
    trusted: &[super::signing::TrustedKey],
) -> CoreResult<Preview> {
    actor.require_guardian()?;
    let loaded = load(bytes)?;
    let m: Value = serde_json::from_str(&loaded.manifest_json()?).map_err(CoreError::internal)?;
    let strings = |v: &Value| -> Vec<String> {
        v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default()
    };
    let provides = match &m["provides"] {
        Value::Object(o) => o.keys().cloned().collect(),
        other => strings(other),
    };
    let existing = row(pool, &actor.household_id, loaded.id()).await?;
    let granted: Vec<String> =
        existing.as_ref().map(|r| serde_json::from_str(&r.granted_json).unwrap_or_default()).unwrap_or_default();
    let requested = loaded.requested();
    let added =
        if existing.is_some() { requested.iter().filter(|c| !granted.contains(c)).cloned().collect() } else { vec![] };
    Ok(Preview {
        id: loaded.id().into(),
        name: loaded.name().into(),
        version: loaded.version().into(),
        api: m["api"].as_str().unwrap_or("0").into(),
        kind: loaded.kind().into(),
        description: m["description"].as_str().unwrap_or_default().into(),
        authors: m["authors"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x["name"].as_str().map(str::to_string)).collect())
            .unwrap_or_default(),
        license: m["license"].as_str().map(str::to_string),
        provides,
        requested,
        events: strings(&m["events"]),
        actions: m["actions"].as_array().cloned().unwrap_or_default(),
        signature: super::signing::verify(bytes, trusted)?,
        installed_version: existing.map(|r| r.version),
        granted,
        added,
    })
}

/// Install a new plugin, or update an installed one (§4).
pub async fn install(
    pool: &Pool,
    blobs: &BlobStore,
    actor: &Actor,
    bytes: &[u8],
    opts: &InstallOptions,
) -> CoreResult<PluginView> {
    actor.require_guardian()?;
    let loaded = load(bytes)?;
    if opts.hosted {
        super::hosted_refusal(&loaded)?;
    }
    let requested = loaded.requested();
    if let Some(c) = opts.approved.iter().find(|c| !requested.contains(c)) {
        return Err(bad(format!("{c} was not requested by this plugin")));
    }
    let signature = super::signing::check(&loaded, bytes, opts.allow_unsigned, &opts.trusted)?;
    let id = loaded.id().to_string();
    let existing = row(pool, &actor.household_id, &id).await?;
    let blob = blobs.put(bytes)?;
    let now = now_iso();
    if let Some(cur) = &existing {
        let (new, old) = (semver(loaded.version()), semver(&cur.version));
        if new < old {
            return Err(bad(format!(
                "{} {} is older than the installed {}",
                loaded.name(),
                loaded.version(),
                cur.version
            )));
        }
        let granted: Vec<String> = serde_json::from_str(&cur.granted_json).unwrap_or_default();
        let added: Vec<String> = requested.iter().filter(|c| !granted.contains(c)).cloned().collect();
        // New capabilities the guardian approved on the install screen count as approved now.
        let approved_now = !added.is_empty() && added.iter().all(|c| opts.approved.contains(c));
        let granted: Vec<String> = if approved_now {
            requested.iter().filter(|c| granted.contains(c) || opts.approved.contains(c)).cloned().collect()
        } else {
            // Grants the new version no longer asks for are dropped, so they cannot come back unapproved.
            requested.iter().filter(|c| granted.contains(c)).cloned().collect()
        };
        if !added.is_empty() && !approved_now {
            // The update waits until the guardian approves the new capabilities (§4).
            let pending = Pending { version: loaded.version().into(), blob, requested: requested.clone(), added };
            sqlx::query("UPDATE plugin_install SET pending_json=?, updated_at=? WHERE household_id=? AND plugin_id=?")
                .bind(serde_json::to_string(&pending).map_err(CoreError::internal)?)
                .bind(&now)
                .bind(&actor.household_id)
                .bind(&id)
                .execute(pool)
                .await?;
            audit::record(
                pool,
                Some(actor),
                "plugin.updatePending",
                &id,
                json!({ "version": pending.version, "added": pending.added }),
            )
            .await?;
            return view(pool, actor, &id).await;
        }
        let run = (opts.public_only.as_ref(), opts.hosted);
        activate(pool, actor, &loaded, &blob, &granted, &signature, Some(cur), run).await?;
        audit::record(pool, Some(actor), "plugin.update", &id, json!({ "from": cur.version, "to": loaded.version() }))
            .await?;
    } else {
        let run = (opts.public_only.as_ref(), opts.hosted);
        activate(pool, actor, &loaded, &blob, &opts.approved, &signature, None, run).await?;
        audit::record(
            pool,
            Some(actor),
            "plugin.install",
            &id,
            json!({ "version": loaded.version(), "granted": opts.approved }),
        )
        .await?;
    }
    view(pool, actor, &id).await
}

/// The guardian approves (or narrows) the capabilities a pending update asked for; it activates.
/// `public_only` is the hosted server's guard for `hearth_init` ([`InstallOptions::public_only`]);
/// `hosted` as [`InstallOptions::hosted`].
#[allow(clippy::too_many_arguments)]
pub async fn approve_update(
    pool: &Pool,
    blobs: &BlobStore,
    actor: &Actor,
    id: &str,
    approved: &[String],
    trusted: &[super::signing::TrustedKey],
    public_only: Option<&Guard>,
    hosted: bool,
) -> CoreResult<PluginView> {
    actor.require_guardian()?;
    let cur = row(pool, &actor.household_id, id).await?.ok_or_else(|| CoreError::not_found("plugin"))?;
    let pending: Pending = cur
        .pending_json
        .as_deref()
        .and_then(|p| serde_json::from_str(p).ok())
        .ok_or_else(|| bad("There is no update waiting for approval"))?;
    if let Some(c) = approved.iter().find(|c| !pending.requested.contains(c)) {
        return Err(bad(format!("{c} was not requested by this plugin")));
    }
    let bytes = blobs.get(&pending.blob)?;
    let loaded = load(&bytes)?;
    if hosted {
        super::hosted_refusal(&loaded)?;
    }
    // The guardian already accepted this package's signature status when it arrived.
    let signature = super::signing::check(&loaded, &bytes, true, trusted)?;
    activate(pool, actor, &loaded, &pending.blob, approved, &signature, Some(&cur), (public_only, hosted)).await?;
    audit::record(
        pool,
        Some(actor),
        "plugin.update",
        id,
        json!({ "from": cur.version, "to": pending.version, "granted": approved }),
    )
    .await?;
    view(pool, actor, id).await
}

/// Write the install record and (re)apply definitions. On update, definitions the new version no
/// longer has are removed; the household's own data is never touched.
/// Remove what a plugin left in the household outside its definitions: its storage, its waiting
/// events and its drafts nobody decided on.
pub(crate) async fn forget(pool: &Pool, household: &str, plugin_id: &str) -> CoreResult<()> {
    for sql in [
        "DELETE FROM plugin_kv WHERE household_id=? AND plugin_id=?",
        "DELETE FROM plugin_delivery WHERE household_id=? AND plugin_id=?",
        "DELETE FROM ai_draft WHERE household_id=? AND plugin_id=? AND status='pending'",
    ] {
        sqlx::query(sql).bind(household).bind(plugin_id).execute(pool).await?;
    }
    Ok(())
}

/// Plugin API v1 §6: a code plugin's `hearth_init` runs at install, update, approval, enable and
/// config change, with the capabilities it will hold and its settings: the `config_schema`
/// defaults with the guardian's saved values over them ([`super::config::effective`], ADR-171).
/// A plugin that does not start (an error, or no `{ "ok": true }`) is not activated. With the kill
/// switch on nothing runs, so this waits for the next enable. `public_only` is the hosted server's
/// guard, as for any other run.
pub(crate) async fn init(
    pool: &Pool,
    actor: &Actor,
    loaded: &Loaded,
    granted: &[String],
    public_only: Option<&Guard>,
) -> CoreResult<()> {
    let Loaded::V1(p) = loaded else { return Ok(()) };
    let saved = super::config::saved(pool, &actor.household_id, &p.manifest.id).await?;
    let config = super::config::effective(p.manifest.config_schema.as_ref(), &saved);
    init_with(pool, actor, loaded, granted, &config, public_only).await
}

/// [`init`] with these settings (a config change runs it before it saves them).
pub(crate) async fn init_with(
    pool: &Pool,
    actor: &Actor,
    loaded: &Loaded,
    granted: &[String],
    config: &serde_json::Map<String, Value>,
    public_only: Option<&Guard>,
) -> CoreResult<()> {
    let Loaded::V1(p) = loaded else { return Ok(()) };
    let Some(code) = &p.manifest.code else { return Ok(()) };
    if !code.exports.iter().any(|e| e == "hearth_init") || super::kill_switch_on(pool).await? {
        return Ok(());
    }
    let wasm = p.files.get(&code.module).ok_or_else(|| bad(format!("{} is missing from the package", code.module)))?;
    let input = json!({ "api": "1", "plugin_id": p.manifest.id, "config": config });
    let limits = super::host::Limits::resolve(&code.limits);
    let opts = super::runtime::RunOptions { public_only: public_only.cloned(), ..Default::default() };
    let out = super::runtime::run_module(
        pool,
        actor,
        &p.manifest.id,
        wasm,
        granted.to_vec(),
        "hearth_init",
        input,
        limits,
        &opts,
    )
    .await
    .map_err(|e| bad(format!("{} could not start: {e}", p.manifest.name)))?;
    if out.output["ok"] != json!(true) {
        return Err(bad(format!("{} did not start: hearth_init did not return {{ \"ok\": true }}", p.manifest.name)));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn activate(
    pool: &Pool,
    actor: &Actor,
    loaded: &Loaded,
    blob: &str,
    granted: &[String],
    signature: &Value,
    previous: Option<&Row>,
    run: (Option<&Guard>, bool),
) -> CoreResult<()> {
    let r = activate_steps(pool, actor, loaded, blob, granted, signature, previous, run).await;
    if r.is_err() && previous.is_none() {
        // A fresh install that failed (hearth_init or applying its content) leaves nothing behind
        // for a later install of the same id to inherit.
        forget(pool, &actor.household_id, loaded.id()).await?;
        remove_definitions(pool, &actor.household_id, loaded.id(), None).await?;
    }
    r
}

#[allow(clippy::too_many_arguments)]
async fn activate_steps(
    pool: &Pool,
    actor: &Actor,
    loaded: &Loaded,
    blob: &str,
    granted: &[String],
    signature: &Value,
    previous: Option<&Row>,
    (public_only, hosted): (Option<&Guard>, bool),
) -> CoreResult<()> {
    // A paused plugin runs nothing, not even hearth_init: it starts again on resume.
    if previous.is_none_or(|r| r.enabled && !r.paused) {
        init(pool, actor, loaded, granted, public_only).await?;
    }
    let id = loaded.id();
    // A fresh install takes this Hearth's id scheme; an update keeps the one its rows already have.
    let qualified = previous.map_or(hosted, |p| p.qualified_ids);
    let keep = apply(pool, actor, loaded, super::signing::by_maintainers(signature), hosted, qualified).await?;
    if previous.is_some() {
        remove_definitions(pool, &actor.household_id, id, Some(&keep)).await?;
    }
    let now = now_iso();
    let manifest_json = loaded.manifest_json()?;
    // New tools turn "Allow in AI apps" off in the same statement that stores them (ADR-172).
    let added = previous.map(|p| super::mcp::added_tools(&p.manifest_json, &manifest_json)).unwrap_or_default();
    sqlx::query(
        "INSERT INTO plugin_install (household_id, plugin_id, api, kind, version, name, manifest_json, package_blob, granted_json,
           pending_json, enabled, paused, signature_json, installed_at, updated_at, qualified_ids)
         VALUES (?,?,?,?,?,?,?,?,?,NULL,1,0,?,?,?,?)
         ON CONFLICT(household_id, plugin_id) DO UPDATE SET api=excluded.api, kind=excluded.kind, version=excluded.version,
           name=excluded.name, manifest_json=excluded.manifest_json, package_blob=excluded.package_blob,
           granted_json=excluded.granted_json, pending_json=NULL, signature_json=excluded.signature_json,
           updated_at=excluded.updated_at,
           mcp_allowed=CASE WHEN ?=1 THEN 0 ELSE plugin_install.mcp_allowed END",
    )
    .bind(&actor.household_id)
    .bind(id)
    .bind(loaded.api())
    .bind(loaded.kind())
    .bind(loaded.version())
    .bind(loaded.name())
    .bind(&manifest_json)
    .bind(blob)
    .bind(serde_json::to_string(granted).map_err(CoreError::internal)?)
    .bind(signature.to_string())
    .bind(previous.map(|p| p.installed_at.clone()).unwrap_or_else(|| now.clone()))
    .bind(&now)
    .bind(qualified)
    .bind(i64::from(!added.is_empty()))
    .execute(pool)
    .await?;
    if previous.is_some_and(|p| p.mcp_allowed) && !added.is_empty() {
        super::mcp::audit_turned_off(pool, actor, id, &added).await?;
    }
    Ok(())
}

/// The ids of the definitions one version provides, so an update can remove the rest.
#[derive(Debug, Default)]
pub struct Keep {
    pub templates: BTreeSet<String>,
    pub resources: BTreeSet<String>,
    pub categories: BTreeSet<String>,
    pub jurisdictions: BTreeSet<String>,
    pub definitions: BTreeSet<String>,
}

/// `maintainers`: signed with the Hearth maintainers' key, the only signer whose compliance
/// packs are trusted (§5). `hosted`: a hosted Hearth, which refuses compliance packs.
/// `qualified`: the install's id scheme ([`Row::qualified_ids`], [`super::Owner`]).
async fn apply(
    pool: &Pool,
    actor: &Actor,
    loaded: &Loaded,
    maintainers: bool,
    hosted: bool,
    qualified: bool,
) -> CoreResult<Keep> {
    match loaded {
        Loaded::Legacy(p) => super::apply(pool, actor, p, maintainers, hosted, qualified).await,
        Loaded::V1(p) => apply_v1(pool, actor, p, maintainers, hosted, qualified).await,
    }
}

fn texts<'a>(p: &'a package::Package, kind: &str) -> CoreResult<Vec<(&'a String, &'a str)>> {
    let Some(path) = p.manifest.provides.get(kind) else { return Ok(vec![]) };
    package::provided_files(&p.files, kind, path)
        .into_iter()
        .map(|(n, b)| std::str::from_utf8(b).map(|t| (n, t)).map_err(|_| bad(format!("{n} is not UTF-8"))))
        .collect()
}

fn stem(name: &str) -> String {
    let file = name.rsplit('/').next().unwrap_or(name);
    file.split('.').next().unwrap_or(file).to_string()
}

const EVIDENCE: [(&str, &str); 5] = [
    ("peer_reviewed_journal", "Peer-reviewed journal"),
    ("peer_reviewed_conference", "Peer-reviewed conference"),
    ("government_report", "Government report"),
    ("working_paper", "Working paper"),
    ("advocacy_organization", "Advocacy organization"),
];

async fn apply_v1(
    pool: &Pool,
    actor: &Actor,
    p: &package::Package,
    maintainers: bool,
    hosted: bool,
    qualified: bool,
) -> CoreResult<Keep> {
    let id = p.manifest.id.as_str();
    let owner = super::Owner { plugin: id, household: &actor.household_id, qualified };
    let mut keep = Keep::default();
    for (_, text) in texts(p, "courses")? {
        let v: Value = serde_json::from_str(text).map_err(|e| bad(format!("courses: {e}")))?;
        for c in v["courses"].as_array().into_iter().flatten() {
            let key = namespaced(id, "course", c["key"].as_str().unwrap_or_default());
            create_course(pool, actor, id, &key, c).await?;
        }
    }
    for (_, text) in texts(p, "templates")? {
        let mut t = templates::parse(text)?;
        t.key = owner.id("template", &t.key);
        templates::upsert(pool, &t, Some(&owner)).await?;
        keep.templates.insert(t.key);
    }
    for (_, text) in texts(p, "resources")? {
        let v: Value = serde_json::from_str(text).map_err(|e| bad(format!("resources: {e}")))?;
        let list: Vec<library::ResourceInput> = v["resources"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|r| library::ResourceInput {
                id: r["key"]
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| slug(r["name"].as_str().unwrap_or_default())),
                name: r["name"].as_str().unwrap_or_default().into(),
                url: r["url"].as_str().unwrap_or_default().into(),
                cost: r["cost"].as_str().unwrap_or("Unknown").into(),
                grades: r["grades"].as_str().map(str::to_string),
                subjects: serde_json::from_value(r["subjects"].clone()).unwrap_or_default(),
                tags: serde_json::from_value(r["formats"].clone()).unwrap_or_default(),
                approaches: serde_json::from_value(r["approaches"].clone()).unwrap_or_default(),
                license: r["license"].as_str().map(str::to_string),
                description: r["description"].as_str().unwrap_or_default().into(),
            })
            .collect();
        let pack = library::ResourcePack {
            format: "hearth-resources/1".into(),
            id: owner.sub_pack("resources"),
            version: p.manifest.version.clone(),
            title: p.manifest.name.clone(),
            resources: list,
        };
        library::load_resources(pool, &pack, Some(&owner)).await?;
        keep.resources.extend(pack.resources.iter().map(|r| owner.id("resource", &r.id)));
    }
    for (_, text) in texts(p, "studies")? {
        let v: Value = serde_json::from_str(text).map_err(|e| bad(format!("studies: {e}")))?;
        let mut cats = BTreeSet::new();
        let mut studies = Vec::new();
        for s in v["studies"].as_array().into_iter().flatten() {
            let label = s["evidence_label"].as_str().unwrap_or_default();
            let evidence = EVIDENCE.iter().find(|(k, _)| *k == label).map(|(_, l)| l.to_string()).unwrap_or_default();
            let categories: Vec<String> = serde_json::from_value(s["categories"].clone()).unwrap_or_default();
            cats.extend(categories.iter().cloned());
            studies.push(library::research::StudyInput {
                id: s["key"]
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| slug(s["title"].as_str().unwrap_or_default())),
                title: s["title"].as_str().unwrap_or_default().into(),
                authors: s["authors"].as_str().unwrap_or_default().into(),
                venue: s["venue"].as_str().map(str::to_string),
                year: s["year"].as_i64(),
                evidence,
                design: s["design"].as_str().map(str::to_string),
                categories,
                summary: s["summary"].as_str().unwrap_or_default().into(),
                url: s["url"].as_str().map(str::to_string),
                doi: s["doi"].as_str().map(str::to_string),
            });
        }
        let pack = library::research::ResearchPack {
            format: library::research::FORMAT.into(),
            id: owner.sub_pack("research"),
            version: p.manifest.version.clone(),
            title: p.manifest.name.clone(),
            categories: cats.into_iter().collect(),
            studies,
        };
        library::research::load(pool, &pack, Some(&owner)).await?;
    }
    for (_, text) in texts(p, "calendar_overlay")? {
        super::apply_overlay(pool, actor, id, &p.manifest.name, text).await?;
    }
    for (_, text) in texts(p, "compliance")? {
        if hosted {
            return Err(CoreError::forbidden("Compliance packs are added by the server operator"));
        }
        keep.jurisdictions.insert(super::apply_compliance(pool, id, text, maintainers).await?);
    }
    for (_, text) in texts(p, "block_categories")? {
        let v: Value = serde_json::from_str(text).map_err(|e| bad(format!("categories: {e}")))?;
        for c in v["categories"].as_array().into_iter().flatten() {
            let key = namespaced(id, "category", c["key"].as_str().unwrap_or_default());
            upsert_category(pool, actor, id, &key, c).await?;
            keep.categories.insert(key);
        }
    }
    for (kind, def) in [("structure", "structure"), ("report_layouts", "report_layout"), ("ai_prompts", "ai_prompt")] {
        for (name, text) in texts(p, kind)? {
            let key = if def == "ai_prompt" {
                super::content::prompt_front_matter(text)
                    .ok()
                    .and_then(|f| f["feature"].as_str().map(str::to_string))
                    .unwrap_or_else(|| stem(name))
            } else {
                stem(name)
            };
            let body = if def == "ai_prompt" {
                json!({ "markdown": text })
            } else {
                serde_json::from_str(text).map_err(|e| bad(format!("{name}: {e}")))?
            };
            keep.definitions.insert(super::put_definition(pool, &owner, def, &key, &body).await?);
        }
    }
    Ok(keep)
}

/// Create a pack course (with units and lessons) unless this household already has it: once
/// created, a course is the household's own data and an update never changes it.
pub(crate) async fn create_course(pool: &Pool, actor: &Actor, plugin: &str, key: &str, c: &Value) -> CoreResult<()> {
    let have: Option<String> = sqlx::query_scalar("SELECT id FROM course WHERE household_id=? AND pack_key=?")
        .bind(&actor.household_id)
        .bind(key)
        .fetch_optional(pool)
        .await?;
    if have.is_some() {
        return Ok(());
    }
    let course = courses::create(
        pool,
        actor,
        courses::CourseInput {
            title: c["title"].as_str().unwrap_or("Course").into(),
            grade_band: c["grade_band"].as_str().map(str::to_string),
            grading_scheme: c["grading_scheme"].as_str().unwrap_or("complete").into(),
            ..Default::default()
        },
    )
    .await?;
    for u in c["units"].as_array().into_iter().flatten() {
        let unit = lessons::create_unit(pool, actor, &course.row.id, u["title"].as_str().unwrap_or("Unit")).await?;
        for l in u["lessons"].as_array().into_iter().flatten() {
            lessons::create(
                pool,
                actor,
                lessons::LessonInput {
                    unit_id: unit.id.clone(),
                    title: l["title"].as_str().unwrap_or("Lesson").into(),
                    est_minutes: l["est_minutes"].as_i64(),
                    student_id: None,
                    objectives: l["objectives"].as_str().map(str::to_string),
                },
            )
            .await?;
        }
    }
    sqlx::query("UPDATE course SET source_pack_id=?, pack_key=? WHERE id=?")
        .bind(plugin)
        .bind(key)
        .bind(&course.row.id)
        .execute(pool)
        .await?;
    Ok(())
}

async fn upsert_category(pool: &Pool, actor: &Actor, plugin: &str, key: &str, c: &Value) -> CoreResult<()> {
    let bg = c["color_bg"].as_str().unwrap_or("#eef2f7");
    let fg = c["color_fg"].as_str().unwrap_or("#334155");
    let subjects = c["compliance_subjects"].clone();
    let subjects = if subjects.is_array() { subjects.to_string() } else { "[]".into() };
    sqlx::query(
        "INSERT INTO block_category (id, household_id, key, label, kind, color_bg, color_fg, compliance_subjects_json, source_pack_id)
         VALUES (?,?,?,?,?,?,?,?,?)
         ON CONFLICT(household_id, key) DO UPDATE SET label=excluded.label, kind=excluded.kind, color_bg=excluded.color_bg,
           color_fg=excluded.color_fg, compliance_subjects_json=excluded.compliance_subjects_json, source_pack_id=excluded.source_pack_id",
    )
    .bind(crate::ids::new_id())
    .bind(&actor.household_id)
    .bind(key)
    .bind(c["label"].as_str().unwrap_or("Category"))
    .bind(c["kind"].as_str().unwrap_or("academic"))
    .bind(bg)
    .bind(fg)
    .bind(subjects)
    .bind(plugin)
    .execute(pool)
    .await?;
    Ok(())
}

/// A compliance pack's jurisdiction (`j`) is one row every household shares, so a household's
/// uninstall, update or failed install removes it only when no other household has that plugin
/// installed or has chosen that jurisdiction (`?1` the household, `?2` the plugin id). Otherwise a
/// content pack whose id matched another household's compliance pack would delete that state for
/// every household (ADR-177).
const JURISDICTION_MINE: &str =
    "NOT EXISTS (SELECT 1 FROM plugin_install i WHERE i.plugin_id = ?2 AND i.household_id != ?1)
     AND NOT EXISTS (SELECT 1 FROM household h WHERE h.jurisdiction_id = j.id AND h.id != ?1)";

/// Remove a pack's definitions (all of them, or those not in `keep`) from this household's
/// catalog; another household's copy of the same pack is never touched (ADR-177). Household data
/// made from them stays: courses are kept on update and detached on uninstall; categories in use stay.
async fn remove_definitions(pool: &Pool, household: &str, id: &str, keep: Option<&Keep>) -> CoreResult<()> {
    let not_in = |set: Option<&BTreeSet<String>>, v: &str| set.is_none_or(|s| !s.contains(v));
    let templates: Vec<String> =
        sqlx::query_scalar("SELECT key FROM assignment_template WHERE household_id=? AND source_pack_id=?")
            .bind(household)
            .bind(id)
            .fetch_all(pool)
            .await?;
    for k in templates.iter().filter(|k| not_in(keep.map(|k| &k.templates), k)) {
        sqlx::query("DELETE FROM assignment_template WHERE household_id=? AND key=?")
            .bind(household)
            .bind(k)
            .execute(pool)
            .await?;
    }
    let resources: Vec<String> =
        sqlx::query_scalar("SELECT id FROM resource WHERE household_id=? AND source_pack_id=?")
            .bind(household)
            .bind(id)
            .fetch_all(pool)
            .await?;
    for r in resources.iter().filter(|r| not_in(keep.map(|k| &k.resources), r)) {
        sqlx::query("DELETE FROM resource WHERE household_id=? AND id=?").bind(household).bind(r).execute(pool).await?;
    }
    if keep.is_none() {
        for sql in [
            "DELETE FROM study WHERE household_id=?1 AND source_pack_id=?2",
            "DELETE FROM resource WHERE household_id=?1 AND source_pack_id=?2",
            // The plugin's sub-packs: '<plugin id>#resources' and '<plugin id>#research' (with
            // '@<household id>' after them on a hosted Hearth).
            "DELETE FROM pack WHERE household_id=?1 AND substr(id, 1, length(?2) + 1) = ?2 || '#'",
        ] {
            sqlx::query(sql).bind(household).bind(id).execute(pool).await?;
        }
    }
    // Overlay dates are re-read from the package on every apply; on removal they all go.
    if keep.is_none() {
        super::remove_overlay(pool, household, id).await?;
    }
    let juris: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT j.id FROM jurisdiction j WHERE j.source_pack_id=?2 AND {JURISDICTION_MINE}"
    )))
    .bind(household)
    .bind(id)
    .fetch_all(pool)
    .await?;
    for j in juris.iter().filter(|j| not_in(keep.map(|k| &k.jurisdictions), j)) {
        sqlx::query("DELETE FROM requirement WHERE jurisdiction_id=?").bind(j).execute(pool).await?;
        sqlx::query("DELETE FROM jurisdiction WHERE id=?").bind(j).execute(pool).await?;
    }
    let cats: Vec<(String, String)> =
        sqlx::query_as("SELECT id, key FROM block_category WHERE household_id=? AND source_pack_id=?")
            .bind(household)
            .bind(id)
            .fetch_all(pool)
            .await?;
    for (cid, key) in cats.iter().filter(|(_, k)| not_in(keep.map(|k| &k.categories), k)) {
        let used: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM schedule_block WHERE category_id=?")
            .bind(cid)
            .fetch_one(pool)
            .await?;
        if used > 0 {
            sqlx::query("UPDATE block_category SET source_pack_id=NULL WHERE id=?").bind(cid).execute(pool).await?;
        } else {
            sqlx::query("DELETE FROM block_category WHERE id=?").bind(cid).execute(pool).await?;
        }
        let _ = key;
    }
    let defs: Vec<String> = sqlx::query_scalar("SELECT id FROM plugin_definition WHERE household_id=? AND plugin_id=?")
        .bind(household)
        .bind(id)
        .fetch_all(pool)
        .await?;
    for d in defs.iter().filter(|d| not_in(keep.map(|k| &k.definitions), d)) {
        sqlx::query("DELETE FROM plugin_definition WHERE household_id=? AND id=?")
            .bind(household)
            .bind(d)
            .execute(pool)
            .await?;
    }
    Ok(())
}

/// Disable hides the pack's definitions and deletes nothing (§4). Enabling shows them again; it
/// also re-applies the package, so packs disabled under v0.5 (which deleted definitions) come back.
/// `public_only` is the hosted server's guard for `hearth_init` ([`InstallOptions::public_only`]);
/// `hosted` as [`InstallOptions::hosted`].
pub async fn set_enabled(
    pool: &Pool,
    blobs: &BlobStore,
    actor: &Actor,
    id: &str,
    enabled: bool,
    public_only: Option<&Guard>,
    hosted: bool,
) -> CoreResult<PluginView> {
    actor.require_guardian()?;
    let r = row(pool, &actor.household_id, id).await?.ok_or_else(|| CoreError::not_found("plugin"))?;
    if enabled && !r.enabled && !r.package_blob.is_empty() {
        let sig: Value = serde_json::from_str(&r.signature_json).unwrap_or(json!({}));
        let loaded = load(&blobs.get(&r.package_blob)?)?;
        if hosted {
            super::hosted_refusal(&loaded)?;
        }
        let granted: Vec<String> = serde_json::from_str(&r.granted_json).unwrap_or_default();
        if !r.paused {
            init(pool, actor, &loaded, &granted, public_only).await?;
        }
        apply(pool, actor, &loaded, super::signing::by_maintainers(&sig), hosted, r.qualified_ids).await?;
    }
    sqlx::query("UPDATE plugin_install SET enabled=?, updated_at=? WHERE household_id=? AND plugin_id=?")
        .bind(enabled)
        .bind(now_iso())
        .bind(&actor.household_id)
        .bind(id)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), if enabled { "plugin.enable" } else { "plugin.disable" }, id, json!({})).await?;
    view(pool, actor, id).await
}

/// What uninstalling would remove and what it would keep (the guardian sees this first).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UninstallSummary {
    pub plugin_id: String,
    pub name: String,
    /// Definitions that go: kind → count.
    pub removes: BTreeMap<String, i64>,
    /// Household data made from the pack that stays, detached: kind → titles.
    pub keeps: BTreeMap<String, Vec<String>>,
}

pub async fn uninstall_preview(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<UninstallSummary> {
    actor.require_guardian()?;
    let v = view(pool, actor, id).await?;
    let h = &actor.household_id;
    // This household's rows only (`?1`); a compliance pack's shared jurisdiction only when
    // uninstalling would remove it ([`JURISDICTION_MINE`]).
    let count = |sql: &'static str| async move {
        sqlx::query_scalar::<_, i64>(sql).bind(h).bind(id).fetch_one(pool).await.map_err(CoreError::from)
    };
    let mut removes = BTreeMap::new();
    removes.insert(
        "templates".into(),
        count("SELECT COUNT(*) FROM assignment_template WHERE household_id=?1 AND source_pack_id=?2").await?,
    );
    removes.insert(
        "resources".into(),
        count("SELECT COUNT(*) FROM resource WHERE household_id=?1 AND source_pack_id=?2").await?,
    );
    removes.insert(
        "studies".into(),
        count("SELECT COUNT(*) FROM study WHERE household_id=?1 AND source_pack_id=?2").await?,
    );
    removes.insert(
        "calendarDates".into(),
        count("SELECT COUNT(*) FROM schedule_block WHERE household_id=?1 AND source_pack_id=?2").await?,
    );
    let compliance: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT COUNT(*) FROM jurisdiction j WHERE j.source_pack_id=?2 AND {JURISDICTION_MINE}"
    )))
    .bind(h)
    .bind(id)
    .fetch_one(pool)
    .await?;
    removes.insert("compliance".into(), compliance);
    removes.insert(
        "definitions".into(),
        count("SELECT COUNT(*) FROM plugin_definition WHERE household_id=?1 AND plugin_id=?2").await?,
    );
    let stored: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM plugin_kv WHERE household_id=? AND plugin_id=?")
        .bind(h)
        .bind(id)
        .fetch_one(pool)
        .await?;
    removes.insert("storage".into(), stored);
    let unused_cats: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM block_category c WHERE c.household_id=? AND c.source_pack_id=?
         AND NOT EXISTS (SELECT 1 FROM schedule_block b WHERE b.category_id=c.id)",
    )
    .bind(h)
    .bind(id)
    .fetch_one(pool)
    .await?;
    removes.insert("categories".into(), unused_cats);
    removes.retain(|_, n| *n > 0);
    let mut keeps = BTreeMap::new();
    let courses: Vec<String> =
        sqlx::query_scalar("SELECT title FROM course WHERE household_id=? AND source_pack_id=? ORDER BY title")
            .bind(h)
            .bind(id)
            .fetch_all(pool)
            .await?;
    keeps.insert("courses".to_string(), courses);
    let cats: Vec<String> = sqlx::query_scalar(
        "SELECT c.label FROM block_category c WHERE c.household_id=? AND c.source_pack_id=?
         AND EXISTS (SELECT 1 FROM schedule_block b WHERE b.category_id=c.id) ORDER BY c.label",
    )
    .bind(h)
    .bind(id)
    .fetch_all(pool)
    .await?;
    keeps.insert("categories".to_string(), cats);
    let taken: Vec<String> = sqlx::query_scalar(
        "SELECT a.title FROM assessment a WHERE a.household_id=? AND a.source_pack_id=?
         AND EXISTS (SELECT 1 FROM assessment_attempt t WHERE t.assessment_id=a.id) ORDER BY a.title",
    )
    .bind(h)
    .bind(id)
    .fetch_all(pool)
    .await?;
    keeps.insert("assessments".to_string(), taken);
    keeps.retain(|_, v| !v.is_empty());
    Ok(UninstallSummary { plugin_id: id.into(), name: v.name, removes, keeps })
}

/// Uninstall after the guardian has seen the summary (`confirm`).
pub async fn uninstall(pool: &Pool, actor: &Actor, id: &str, confirm: bool) -> CoreResult<UninstallSummary> {
    let summary = uninstall_preview(pool, actor, id).await?;
    if !confirm {
        return Err(bad("Review what uninstalling removes, then confirm"));
    }
    remove_definitions(pool, &actor.household_id, id, None).await?;
    sqlx::query("UPDATE course SET source_pack_id=NULL WHERE household_id=? AND source_pack_id=?")
        .bind(&actor.household_id)
        .bind(id)
        .execute(pool)
        .await?;
    crate::assessment::engine::remove_from_source(pool, &actor.household_id, id).await?;
    // Its AI switch goes too (a reinstall starts with AI off again).
    sqlx::query("DELETE FROM ai_feature_setting WHERE household_id=? AND feature_key=?")
        .bind(&actor.household_id)
        .bind(format!("plugin:{id}"))
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM plugin_kv WHERE household_id=? AND plugin_id=?")
        .bind(&actor.household_id)
        .bind(id)
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM plugin_delivery WHERE household_id=? AND plugin_id=?")
        .bind(&actor.household_id)
        .bind(id)
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM plugin_install WHERE household_id=? AND plugin_id=?")
        .bind(&actor.household_id)
        .bind(id)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "plugin.uninstall", id, json!({ "kept": summary.keeps })).await?;
    Ok(summary)
}

/// The package file of an installed plugin (for sharing it with another parent).
pub async fn package_bytes(
    pool: &Pool,
    blobs: &BlobStore,
    actor: &Actor,
    id: &str,
) -> CoreResult<(PluginView, Vec<u8>)> {
    let r = row(pool, &actor.household_id, id).await?.ok_or_else(|| CoreError::not_found("plugin"))?;
    Ok((r.view(), blobs.get(&r.package_blob)?))
}
