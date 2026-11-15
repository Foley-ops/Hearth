//! Plugin actions as MCP tools (Plugin API v1 §9, ADR-172).
//!
//! A code plugin whose manifest sets `"mcp": { "expose_actions": true }` offers each of its
//! actions to the household's connected AI apps, once the guardian turns on its "Allow in AI apps"
//! switch in Settings → Plugins (off by default, audited). Each action is the tool
//! `plugin_<id>_<action>`, which needs draft scope. A run an AI app started only reads and
//! proposes: its drafts wait in the guardian's Drafts inbox, its file and message stay in Hearth,
//! and storage writes and network requests are refused (`RunOptions::ai_app`). Turning the switch
//! off, pausing or disabling the plugin, or the kill switch removes the tools at once: the list is
//! read on every request.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::actions;
use super::manifest::{Kind, Manifest};
use super::runtime::RunOptions;
use crate::ai::DataClass;
use crate::auth::Actor;
use crate::blobs::BlobStore;
use crate::db::Pool;
use crate::{CoreError, CoreResult, audit};

/// Every plugin tool's name starts with this; Hearth's own tools start with `hearth_`.
pub const PREFIX: &str = "plugin_";
/// The longest tool name MCP clients are asked to accept (MCP 2025-11-25, tool names).
pub const MAX_TOOL_NAME: usize = 128;

/// The MCP tool name of `action` of `plugin_id`. Plugin ids have no `_` (they are reverse-DNS
/// with `-`), so the first `_` after the prefix always ends the id.
pub fn tool_name(plugin_id: &str, action: &str) -> String {
    format!("{PREFIX}{plugin_id}_{action}")
}

/// The input schema of an action that declares none: it takes no arguments.
pub fn no_input() -> Value {
    json!({ "type": "object", "properties": {}, "additionalProperties": false })
}

/// One plugin action offered to AI apps.
#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    pub name: String,
    pub plugin_id: String,
    pub plugin_name: String,
    pub action: String,
    pub label: String,
    /// The action's declared `input_schema`, or [`no_input`].
    pub input_schema: Value,
    /// What the plugin can read (`ai::plugin::floor_class` of its grants), for the AI log.
    pub class: DataClass,
}

impl Tool {
    /// Plain words for `tools/list`, ending with what the tool shares (as Hearth's own tools do).
    pub fn description(&self) -> String {
        format!(
            "Runs “{}” from the {} plugin. It can only propose drafts: nothing changes until the guardian accepts them in Hearth. Shares: the drafts' ids and status.",
            self.label, self.plugin_name
        )
    }
}

/// Does the manifest offer its actions to AI apps?
pub fn exposes(m: &Manifest) -> bool {
    m.kind == Kind::Code && m.mcp.as_ref().is_some_and(|x| x.expose_actions) && !m.actions.is_empty()
}

fn tools_of(m: &Manifest, granted: &[String]) -> Vec<Tool> {
    if !exposes(m) {
        return Vec::new();
    }
    let class = crate::ai::plugin::floor_class(granted);
    m.actions
        .iter()
        .map(|a| Tool {
            name: tool_name(&m.id, &a.id),
            plugin_id: m.id.clone(),
            plugin_name: m.name.clone(),
            action: a.id.clone(),
            label: a.label.clone(),
            input_schema: a.input_schema.clone().unwrap_or_else(no_input),
            class,
        })
        .filter(|t| t.name.len() <= MAX_TOOL_NAME)
        .collect()
}

/// The tool names a manifest (as stored) would offer.
fn names_in(manifest_json: &str) -> BTreeSet<String> {
    serde_json::from_str::<Manifest>(manifest_json)
        .map(|m| tools_of(&m, &[]).into_iter().map(|t| t.name).collect())
        .unwrap_or_default()
}

/// Turn a plugin's "Allow in AI apps" switch on or off (guardians only, audited).
pub async fn set_allowed(pool: &Pool, actor: &Actor, plugin_id: &str, on: bool) -> CoreResult<()> {
    actor.require_guardian()?;
    let manifest: Option<String> = sqlx::query_scalar(
        "SELECT manifest_json FROM plugin_install WHERE household_id=? AND plugin_id=? AND kind='code'",
    )
    .bind(&actor.household_id)
    .bind(plugin_id)
    .fetch_optional(pool)
    .await?;
    let manifest = manifest.ok_or_else(|| CoreError::not_found("code plugin"))?;
    let names = names_in(&manifest);
    if on {
        let m: Manifest = serde_json::from_str(&manifest).map_err(CoreError::internal)?;
        if !exposes(&m) {
            return Err(CoreError::invalid("plugin", "This plugin does not offer its actions to AI apps"));
        }
        if names.len() < m.actions.len() {
            return Err(CoreError::invalid(
                "plugin",
                format!("This plugin's id is too long for AI apps (tool names are at most {MAX_TOOL_NAME} characters)"),
            ));
        }
    }
    sqlx::query("UPDATE plugin_install SET mcp_allowed=? WHERE household_id=? AND plugin_id=?")
        .bind(on)
        .bind(&actor.household_id)
        .bind(plugin_id)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "plugin.allowInAiApps", plugin_id, json!({ "on": on, "tools": names })).await
}

/// The tool names an update offers that the old version did not. A version that offers a tool
/// the guardian has not seen turns the switch off, so new actions never reach AI apps unapproved:
/// the install's upsert clears `mcp_allowed` in the same statement that stores the new manifest
/// (never a moment with the new tools and the switch on), then [`audit_turned_off`] records it.
pub(crate) fn added_tools(old_manifest: &str, new_manifest: &str) -> Vec<String> {
    let (old, new) = (names_in(old_manifest), names_in(new_manifest));
    new.difference(&old).cloned().collect()
}

/// Audit the switch an update turned off (it was on, and the update added `added`).
pub(crate) async fn audit_turned_off(pool: &Pool, actor: &Actor, plugin_id: &str, added: &[String]) -> CoreResult<()> {
    audit::record(
        pool,
        Some(actor),
        "plugin.allowInAiApps",
        plugin_id,
        json!({ "on": false, "reason": "update added tools", "added": added }),
    )
    .await
}

/// The plugin tools the household's AI apps may see now: plugins that are enabled, not paused,
/// offer their actions, and have the switch on; none while the kill switch is on. Ordered by
/// plugin id, then the manifest's action order.
pub async fn tools(pool: &Pool, household_id: &str) -> CoreResult<Vec<Tool>> {
    if super::kill_switch_on(pool).await? {
        return Ok(Vec::new());
    }
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT manifest_json, granted_json FROM plugin_install
         WHERE household_id=? AND kind='code' AND api='1' AND enabled=1 AND paused=0 AND mcp_allowed=1
         ORDER BY plugin_id",
    )
    .bind(household_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(m, g)| {
            let m: Manifest = serde_json::from_str(&m).ok()?;
            let granted: Vec<String> = serde_json::from_str(&g).unwrap_or_default();
            Some(tools_of(&m, &granted))
        })
        .flatten()
        .collect())
}

/// One plugin tool by name, if the household's AI apps may use it now.
pub async fn find(pool: &Pool, household_id: &str, name: &str) -> CoreResult<Option<Tool>> {
    if !name.starts_with(PREFIX) {
        return Ok(None);
    }
    Ok(tools(pool, household_id).await?.into_iter().find(|t| t.name == name))
}

/// What a plugin tool call did: only the drafts it left in the inbox.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub ok: bool,
    pub draft_ids: Vec<String>,
    /// Drafts the plugin proposed without the capability (dropped).
    pub refused: usize,
}

/// Run `tool` for connected app `app_id` with `args`, checked against the tool's input schema.
/// The run only reads and proposes drafts; the action's message and file stay in Hearth.
pub async fn call(
    pool: &Pool,
    blobs: &BlobStore,
    actor: &Actor,
    app_id: &str,
    tool: &Tool,
    args: Value,
    opts: &RunOptions,
) -> CoreResult<Outcome> {
    actor.require_guardian()?;
    let validator = crate::ai::validate::compile(&tool.input_schema)?;
    if let Err(errors) = crate::ai::validate::check(&validator, &args) {
        return Err(CoreError::invalid("params", errors.join("; ")));
    }
    let opts = RunOptions { ai_app: Some(app_id.to_string()), ..opts.clone() };
    let r = actions::run(pool, blobs, actor, &tool.plugin_id, &tool.action, args, &opts)
        .await
        .map_err(|e| for_app(e, tool))?;
    Ok(Outcome { ok: r.ok, draft_ids: r.drafts, refused: r.refused })
}

/// A failed run's error in words an AI app may see. Hearth's own refusals pass through: the
/// input check, the plugin being off, the kill switch, and the storage and network denials. Any
/// other error may carry text the plugin chose (an error it returned, an entity or file type it
/// named), which may hold student data, so the app gets a fixed sentence; `plugin.callFailed` in
/// Hearth's audit keeps the detail (ADR-172). The run's drafts are already withdrawn.
fn for_app(e: CoreError, tool: &Tool) -> CoreError {
    use super::host::{AI_APP_NET_DENIED, AI_APP_STORAGE_DENIED};
    use super::runtime::{KILL_SWITCH_ON, TURNED_OFF};
    let hearths = match &e {
        CoreError::Invalid { field, message } => {
            field == "params" || (field == "plugin" && (message == TURNED_OFF || message == KILL_SWITCH_ON))
        }
        CoreError::Forbidden(m) => m == AI_APP_STORAGE_DENIED || m == AI_APP_NET_DENIED,
        CoreError::NotFound(_) | CoreError::Internal(_) => true,
        CoreError::Conflict(_) | CoreError::Unavailable(_) => false,
    };
    if hearths {
        e
    } else {
        CoreError::invalid("plugin", format!("{} could not do that. Nothing was drafted.", tool.plugin_name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::plugins::runtime::tests::{PROBE, blobs};
    use crate::plugins::{InstallOptions, install, package};
    use crate::scheduler::testkit::week;

    /// The probe with `mcp.expose_actions` and a declared input schema for its action.
    fn exposed_probe(version: &str, caps: &[&str], expose: bool, extra_action: bool) -> Vec<u8> {
        let wasm = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/plugins/probe-v1.wasm")).unwrap();
        let mut actions = vec![json!({ "id": "probe", "label": "Probe", "confirm": null, "input_schema": {
            "type": "object", "additionalProperties": false,
            "properties": { "call": { "type": "string" }, "input": { "type": "object" }, "output": { "type": "object" } } } })];
        if extra_action {
            actions.push(json!({ "id": "plan_week", "label": "Plan the week" }));
        }
        let m = json!({ "api": "1", "id": PROBE, "name": "Probe", "version": version, "kind": "code",
            "authors": [{ "name": "Hearth test suite" }], "license": "CC0-1.0", "description": "Test probe.",
            "code": { "module": "plugin.wasm", "exports": ["hearth_init", "run_action"] },
            "capabilities": caps, "actions": actions, "mcp": { "expose_actions": expose } });
        package::build(&[("manifest.json", m.to_string().as_bytes()), ("plugin.wasm", &wasm)])
    }

    async fn install_exposed(pool: &Pool, b: &BlobStore, actor: &Actor, version: &str, extra: bool) {
        let caps = ["draft:schedule", "storage", "net:example.org", "read:students"];
        let opts = InstallOptions {
            approved: caps.iter().map(|c| c.to_string()).collect(),
            allow_unsigned: true,
            ..Default::default()
        };
        install(pool, b, actor, &exposed_probe(version, &caps, true, extra), &opts).await.unwrap();
    }

    fn names(t: &[Tool]) -> Vec<&str> {
        t.iter().map(|t| t.name.as_str()).collect()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn tools_are_listed_only_while_the_switch_is_on() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_exposed(&pool, &b, &w.actor, "1.0.0", false).await;
        let h = &w.actor.household_id;
        assert!(tools(&pool, h).await.unwrap().is_empty(), "off by default");
        assert!(!crate::plugins::view(&pool, &w.actor, PROBE).await.unwrap().ai_apps_allowed);

        let co = Actor { role: crate::auth::Role::Coteacher, ..w.actor.clone() };
        assert!(set_allowed(&pool, &co, PROBE, true).await.is_err(), "guardians only");
        set_allowed(&pool, &w.actor, PROBE, true).await.unwrap();
        let listed = tools(&pool, h).await.unwrap();
        assert_eq!(names(&listed), ["plugin_org.hearth.test.probe_probe"]);
        assert_eq!(listed[0].class, DataClass::D1, "it can read students");
        assert_eq!(listed[0].input_schema["properties"]["call"]["type"], "string");
        assert!(listed[0].description().ends_with("Shares: the drafts' ids and status."));
        let v = crate::plugins::view(&pool, &w.actor, PROBE).await.unwrap();
        assert!(v.exposes_actions && v.ai_apps_allowed);
        assert!(tools(&pool, "another-household").await.unwrap().is_empty());

        // Pause, the kill switch and turning the switch off each remove the tools at once.
        crate::plugins::control::pause(&pool, &w.actor, PROBE).await.unwrap();
        assert!(tools(&pool, h).await.unwrap().is_empty());
        crate::plugins::events::resume(&pool, &b, &w.actor, PROBE, None).await.unwrap();
        crate::plugins::control::set_kill_switch(&pool, &w.actor, true).await.unwrap();
        assert!(find(&pool, h, "plugin_org.hearth.test.probe_probe").await.unwrap().is_none());
        crate::plugins::control::set_kill_switch(&pool, &w.actor, false).await.unwrap();
        assert!(find(&pool, h, "plugin_org.hearth.test.probe_probe").await.unwrap().is_some());
        set_allowed(&pool, &w.actor, PROBE, false).await.unwrap();
        assert!(tools(&pool, h).await.unwrap().is_empty());

        let audited: Vec<String> = sqlx::query_scalar(
            "SELECT detail_json FROM audit_log WHERE action='plugin.allowInAiApps' ORDER BY at, rowid",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(audited.len(), 2);
        assert!(audited[0].contains("\"on\":true") && audited[0].contains("plugin_org.hearth.test.probe_probe"));
        assert!(audited[1].contains("\"on\":false"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_plugin_that_does_not_expose_its_actions_cannot_be_allowed() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        let opts = InstallOptions { approved: vec![], allow_unsigned: true, ..Default::default() };
        install(&pool, &b, &w.actor, &exposed_probe("1.0.0", &[], false, false), &opts).await.unwrap();
        assert!(set_allowed(&pool, &w.actor, PROBE, true).await.is_err());
        assert!(!crate::plugins::view(&pool, &w.actor, PROBE).await.unwrap().exposes_actions);
        assert!(matches!(set_allowed(&pool, &w.actor, "org.example.none", true).await, Err(CoreError::NotFound(_))));
        // Turning it off is always allowed (and harmless).
        set_allowed(&pool, &w.actor, PROBE, false).await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_update_that_adds_tools_turns_the_switch_off() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_exposed(&pool, &b, &w.actor, "1.0.0", false).await;
        set_allowed(&pool, &w.actor, PROBE, true).await.unwrap();
        install_exposed(&pool, &b, &w.actor, "1.0.1", false).await;
        assert!(crate::plugins::view(&pool, &w.actor, PROBE).await.unwrap().ai_apps_allowed, "same tools: kept");
        install_exposed(&pool, &b, &w.actor, "1.1.0", true).await;
        assert!(!crate::plugins::view(&pool, &w.actor, PROBE).await.unwrap().ai_apps_allowed);
        assert!(tools(&pool, &w.actor.household_id).await.unwrap().is_empty());
        set_allowed(&pool, &w.actor, PROBE, true).await.unwrap();
        assert_eq!(
            names(&tools(&pool, &w.actor.household_id).await.unwrap()),
            ["plugin_org.hearth.test.probe_probe", "plugin_org.hearth.test.probe_plan_week"]
        );
        let plan = find(&pool, &w.actor.household_id, "plugin_org.hearth.test.probe_plan_week").await.unwrap().unwrap();
        assert_eq!(plan.input_schema, no_input(), "no declared schema: no arguments");
        let off: Vec<String> = sqlx::query_scalar(
            "SELECT detail_json FROM audit_log WHERE action='plugin.allowInAiApps' AND detail_json LIKE '%update added tools%'",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(off.len(), 1);
        assert!(off[0].contains("plugin_org.hearth.test.probe_plan_week"), "{}", off[0]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn new_tools_are_never_live_with_the_switch_on_even_when_the_update_fails_after() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_exposed(&pool, &b, &w.actor, "1.0.0", false).await;
        set_allowed(&pool, &w.actor, PROBE, true).await.unwrap();
        // The audit entry that follows the upsert fails (a busy database, say).
        sqlx::query(
            "CREATE TRIGGER fail_switch_audit BEFORE INSERT ON audit_log WHEN NEW.action='plugin.allowInAiApps'
             BEGIN SELECT RAISE(ABORT, 'database is busy'); END",
        )
        .execute(&pool)
        .await
        .unwrap();
        let caps = ["draft:schedule", "storage", "net:example.org", "read:students"];
        let opts = InstallOptions {
            approved: caps.iter().map(|c| c.to_string()).collect(),
            allow_unsigned: true,
            ..Default::default()
        };
        assert!(install(&pool, &b, &w.actor, &exposed_probe("1.1.0", &caps, true, true), &opts).await.is_err());
        // The new version is stored, and its switch went off with it.
        let v = crate::plugins::view(&pool, &w.actor, PROBE).await.unwrap();
        assert_eq!(v.version, "1.1.0");
        assert!(!v.ai_apps_allowed);
        assert!(tools(&pool, &w.actor.household_id).await.unwrap().is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_call_only_proposes_drafts_and_checks_its_input() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_exposed(&pool, &b, &w.actor, "1.0.0", false).await;
        set_allowed(&pool, &w.actor, PROBE, true).await.unwrap();
        let tool = find(&pool, &w.actor.household_id, "plugin_org.hearth.test.probe_probe").await.unwrap().unwrap();
        let opts = RunOptions::default();

        let draft = json!({ "call": "draft", "input": { "entity": "schedule", "op": "create", "data": { "title": "Review" } } });
        let out = call(&pool, &b, &w.actor, "conn-1", &tool, draft, &opts).await.unwrap();
        assert!(out.ok);
        assert_eq!(out.draft_ids.len(), 1);
        let (status, app): (String, Option<String>) =
            sqlx::query_as("SELECT status, mcp_app_id FROM ai_draft WHERE id=?")
                .bind(&out.draft_ids[0])
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!((status.as_str(), app.as_deref()), ("pending", Some("conn-1")));

        // Input outside the declared schema never reaches the plugin.
        let e = call(&pool, &b, &w.actor, "conn-1", &tool, json!({ "call": 5 }), &opts).await.unwrap_err();
        assert!(matches!(e, CoreError::Invalid { .. }), "{e:?}");
        assert!(call(&pool, &b, &w.actor, "conn-1", &tool, json!({ "extra": true }), &opts).await.is_err());

        // A run an AI app started cannot write storage or reach the network.
        let kv = json!({ "call": "kv_set", "input": { "key": "k", "value": 1 } });
        let e = call(&pool, &b, &w.actor, "conn-1", &tool, kv, &opts).await.unwrap_err();
        assert!(e.to_string().contains("from an AI app"), "{e}");
        let kv_rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM plugin_kv").fetch_one(&pool).await.unwrap();
        assert_eq!(kv_rows, 0);
        // With a resolver that knows no names, so even a regression could not leave the machine.
        let offline = RunOptions { public_only: Some(std::sync::Arc::new(NoDns)), ..RunOptions::default() };
        let net = json!({ "call": "http", "input": { "method": "GET", "url": "https://example.org/x" } });
        let e = call(&pool, &b, &w.actor, "conn-1", &tool, net, &offline).await.unwrap_err();
        assert_eq!(e.to_string(), format!("forbidden: {}", super::super::host::AI_APP_NET_DENIED));
        let http: Vec<(Option<String>, bool)> =
            sqlx::query_as("SELECT capability, allowed FROM plugin_call_log WHERE function='hearth_http'")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(http, [(Some("net:example.org".to_string()), false)], "refused, and the log keeps the host");
        // Reading storage is fine.
        let get = json!({ "call": "kv_get", "input": { "key": "k" } });
        assert!(call(&pool, &b, &w.actor, "conn-1", &tool, get, &opts).await.unwrap().ok);

        // The action's file and message stay in Hearth; only the drafts come back.
        let output = json!({ "output": { "message": "Eli read 185 minutes",
            "download": { "filename": "m.csv", "content_type": "text/csv", "text": "a,b\n" } } });
        let out = call(&pool, &b, &w.actor, "conn-1", &tool, output, &opts).await.unwrap();
        assert!(out.ok && out.draft_ids.is_empty());

        let student = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(call(&pool, &b, &student, "conn-1", &tool, json!({}), &opts).await.is_err());
    }

    /// Resolves no names: a request that got past the guard would fail here, on this machine.
    struct NoDns;

    #[async_trait::async_trait]
    impl crate::egress::Resolve for NoDns {
        async fn lookup(&self, _host: &str, _port: u16) -> Vec<std::net::IpAddr> {
            Vec::new()
        }
    }

    async fn pending(pool: &Pool) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM ai_draft WHERE status='pending'").fetch_one(pool).await.unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_failed_call_tells_the_app_nothing_the_plugin_wrote_and_keeps_no_drafts() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        // The probe's schema for these calls: any object (the declared one is closed).
        let wasm = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/plugins/probe-v1.wasm")).unwrap();
        let caps = ["draft:schedule", "storage", "read:students"];
        let m = json!({ "api": "1", "id": PROBE, "name": "Probe", "version": "1.0.0", "kind": "code",
            "authors": [{ "name": "Hearth test suite" }], "license": "CC0-1.0", "description": "Test probe.",
            "code": { "module": "plugin.wasm", "exports": ["hearth_init", "run_action"] },
            "capabilities": caps, "actions": [{ "id": "probe", "label": "Probe", "confirm": null,
                "input_schema": { "type": "object" } }], "mcp": { "expose_actions": true } });
        let pkg = package::build(&[("manifest.json", m.to_string().as_bytes()), ("plugin.wasm", &wasm)]);
        let approved = caps.iter().map(|c| c.to_string()).collect();
        install(&pool, &b, &w.actor, &pkg, &InstallOptions { approved, allow_unsigned: true, ..Default::default() })
            .await
            .unwrap();
        set_allowed(&pool, &w.actor, PROBE, true).await.unwrap();
        let tool = find(&pool, &w.actor.household_id, "plugin_org.hearth.test.probe_probe").await.unwrap().unwrap();
        let opts = RunOptions::default();
        let secret = "Eli wrote: my essay about grandma";
        let draft = json!({ "entity": "schedule", "op": "create", "data": { "title": "Review" } });
        let generic = "invalid plugin: Probe could not do that. Nothing was drafted.";

        // The plugin fails with its own text after drafting: the app gets a fixed sentence, the
        // draft is withdrawn, and Hearth's audit keeps the plugin's words.
        let fails = json!({ "call": "draft", "input": draft, "fail": secret });
        let e = call(&pool, &b, &w.actor, "conn-1", &tool, fails, &opts).await.unwrap_err();
        assert_eq!(e.to_string(), generic);
        assert_eq!(pending(&pool).await, 0, "all of a call's drafts or none");
        let audited: String = sqlx::query_scalar(
            "SELECT detail_json FROM audit_log WHERE action='plugin.callFailed' ORDER BY at DESC, rowid DESC LIMIT 1",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(audited.contains(secret) && audited.contains("\"withdrawn\":1"), "{audited}");

        // Text the plugin chose inside Hearth's own refusals (an entity it is not granted, a file
        // type Hearth does not save) does not reach the app either.
        let entity = json!({ "call": "draft", "input": { "entity": secret, "op": "create", "data": {} } });
        let e = call(&pool, &b, &w.actor, "conn-1", &tool, entity, &opts).await.unwrap_err();
        assert_eq!(e.to_string(), generic);
        let file = json!({ "call": "draft", "input": draft,
            "output": { "download": { "filename": "x", "content_type": secret, "text": "a" } } });
        let e = call(&pool, &b, &w.actor, "conn-1", &tool, file, &opts).await.unwrap_err();
        assert_eq!(e.to_string(), generic);
        assert_eq!(pending(&pool).await, 0, "a result Hearth refuses withdraws the run's drafts");

        // Drafting and then writing storage (denied from an AI app) keeps no draft, and the app
        // is told why in Hearth's words.
        let then_kv = json!({ "call": "draft", "input": draft,
            "then_call": "kv_set", "then_input": { "key": "drafted", "value": true } });
        let e = call(&pool, &b, &w.actor, "conn-1", &tool, then_kv.clone(), &opts).await.unwrap_err();
        assert_eq!(e.to_string(), format!("forbidden: {}", super::super::host::AI_APP_STORAGE_DENIED));
        assert_eq!(pending(&pool).await, 0);

        // The same action from Hearth's own button keeps today's behaviour: storage works.
        let r = actions::run(&pool, &b, &w.actor, PROBE, "probe", then_kv, &opts).await.unwrap();
        assert_eq!(r.drafts.len(), 1);
        // And a guardian's failed run from Hearth keeps the drafts it stored (only AI-app runs
        // are all or nothing), with the plugin's own error for the guardian.
        let fails = json!({ "call": "draft", "input": draft, "fail": "out of ideas" });
        let e = actions::run(&pool, &b, &w.actor, PROBE, "probe", fails, &opts).await.unwrap_err();
        assert!(e.to_string().contains("out of ideas"), "{e}");
        assert_eq!(pending(&pool).await, 2);

        // The plugin being off is Hearth's to say.
        crate::plugins::control::pause(&pool, &w.actor, PROBE).await.unwrap();
        let e = call(&pool, &b, &w.actor, "conn-1", &tool, json!({}), &opts).await.unwrap_err();
        assert_eq!(e.to_string(), format!("invalid plugin: {}", super::super::runtime::TURNED_OFF));
    }
}
