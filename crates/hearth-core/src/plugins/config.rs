//! A plugin's settings (Plugin API v1 §3 `config_schema`, §6 `hearth_init`; ADR-171).
//!
//! The guardian sets them in Settings → Plugins, on a form drawn from the schema. Saving checks
//! the values against the schema here (never only in the browser), runs `hearth_init` with them
//! (a plugin that does not start keeps its old settings), stores the values the guardian set and
//! audits which keys changed. `hearth_init` always gets the schema's defaults with the saved
//! values over them; saved values a newer version no longer accepts fall back to the defaults.

use serde::Serialize;
use serde_json::{Map, Value, json};

use super::install::{Guard, load};
use crate::auth::Actor;
use crate::blobs::BlobStore;
use crate::db::Pool;
use crate::time::now_iso;
use crate::{CoreError, CoreResult, audit};

/// What Settings → Plugins shows: the schema and the values the plugin gets now.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ConfigView {
    pub plugin_id: String,
    pub schema: Value,
    /// The defaults with the guardian's saved values over them: what `hearth_init` gets.
    pub values: Map<String, Value>,
}

fn properties(schema: &Value) -> Option<&Map<String, Value>> {
    schema.get("properties").and_then(Value::as_object)
}

fn defaults(schema: &Value) -> Map<String, Value> {
    properties(schema)
        .map(|props| props.iter().filter_map(|(k, v)| v.get("default").map(|d| (k.clone(), d.clone()))).collect())
        .unwrap_or_default()
}

fn merged(schema: &Value, saved: &Map<String, Value>) -> Map<String, Value> {
    let mut out = defaults(schema);
    let props = properties(schema);
    for (k, v) in saved {
        if props.is_some_and(|p| p.contains_key(k)) {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

/// The field a validation error is about: the first step of its path, or the missing property.
fn field_of(e: &jsonschema::ValidationError<'_>) -> String {
    if let jsonschema::error::ValidationErrorKind::Required { property } = e.kind() {
        return property.as_str().unwrap_or("config").to_string();
    }
    let path = e.instance_path().to_string();
    let first = path.trim_start_matches('/').split('/').next().unwrap_or("");
    if first.is_empty() { "config".to_string() } else { first.replace("~1", "/").replace("~0", "~") }
}

fn plain(v: &Value) -> String {
    v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())
}

/// The error in plain words, for the field it is shown under.
fn message(e: &jsonschema::ValidationError<'_>) -> String {
    use jsonschema::error::ValidationErrorKind as K;
    match e.kind() {
        K::Required { .. } => "This setting is required.".into(),
        K::Enum { options } => {
            let list: Vec<String> = options.as_array().map(|a| a.iter().map(plain).collect()).unwrap_or_default();
            format!("Choose one of: {}.", list.join(", "))
        }
        K::Minimum { limit } => format!("Use a number of at least {}.", plain(limit)),
        K::ExclusiveMinimum { limit } => format!("Use a number greater than {}.", plain(limit)),
        K::Maximum { limit } => format!("Use a number of at most {}.", plain(limit)),
        K::ExclusiveMaximum { limit } => format!("Use a number less than {}.", plain(limit)),
        K::MaxLength { limit } => format!("Use at most {limit} characters."),
        K::MinLength { limit } => format!("Use at least {limit} characters."),
        K::Type { .. } => format!("This is not the right kind of value: {e}."),
        _ => format!("{e}."),
    }
}

/// Check what the guardian submitted against the plugin's schema. Unknown keys are refused. Only
/// real overrides are kept: `null`, a value equal to the property's `default`, and an empty text
/// for a property with no default all mean "use the default" (so a later version's new default
/// still reaches the household). Returns the values to store.
pub fn check(schema: &Value, submitted: &Map<String, Value>) -> CoreResult<Map<String, Value>> {
    let props = properties(schema);
    let mut keep = Map::new();
    for (k, v) in submitted {
        let Some(prop) = props.and_then(|p| p.get(k)) else {
            return Err(CoreError::invalid(k.clone(), format!("This plugin has no setting called {k}.")));
        };
        let default = prop.get("default");
        let unset = v.is_null() || default == Some(v) || (default.is_none() && v.as_str() == Some(""));
        if !unset {
            keep.insert(k.clone(), v.clone());
        }
    }
    let validator = jsonschema::validator_for(schema)
        .map_err(|_| CoreError::invalid("config", "This plugin's settings description cannot be read."))?;
    let instance = Value::Object(merged(schema, &keep));
    if let Some(e) = validator.iter_errors(&instance).next() {
        return Err(CoreError::invalid(field_of(&e), message(&e)));
    }
    Ok(keep)
}

/// What `hearth_init` gets: the defaults with the saved values over them. If that no longer
/// passes the schema (a newer version changed it), the defaults alone.
pub fn effective(schema: Option<&Value>, saved: &Map<String, Value>) -> Map<String, Value> {
    let Some(schema) = schema else { return Map::new() };
    let all = merged(schema, saved);
    match jsonschema::validator_for(schema) {
        Ok(v) if v.is_valid(&Value::Object(all.clone())) => all,
        _ => defaults(schema),
    }
}

/// The values a plugin saved for this household (empty before the guardian sets any).
pub(crate) async fn saved(pool: &Pool, household: &str, plugin_id: &str) -> CoreResult<Map<String, Value>> {
    let raw: Option<String> =
        sqlx::query_scalar("SELECT config_json FROM plugin_install WHERE household_id=? AND plugin_id=?")
            .bind(household)
            .bind(plugin_id)
            .fetch_optional(pool)
            .await?;
    Ok(raw.and_then(|r| serde_json::from_str(&r).ok()).unwrap_or_default())
}

struct Installed {
    manifest: Value,
    package_blob: String,
    granted: Vec<String>,
    runs: bool,
}

async fn installed(pool: &Pool, actor: &Actor, plugin_id: &str) -> CoreResult<Installed> {
    let row: Option<(String, String, String, bool, bool)> = sqlx::query_as(
        "SELECT manifest_json, package_blob, granted_json, enabled, paused FROM plugin_install
         WHERE household_id=? AND plugin_id=?",
    )
    .bind(&actor.household_id)
    .bind(plugin_id)
    .fetch_optional(pool)
    .await?;
    let (manifest, package_blob, granted, enabled, paused) = row.ok_or_else(|| CoreError::not_found("plugin"))?;
    Ok(Installed {
        manifest: serde_json::from_str(&manifest).unwrap_or(Value::Null),
        package_blob,
        granted: serde_json::from_str(&granted).unwrap_or_default(),
        runs: enabled && !paused,
    })
}

fn schema_of(manifest: &Value) -> CoreResult<Value> {
    match manifest.get("config_schema") {
        Some(s) if s.is_object() => Ok(s.clone()),
        _ => Err(CoreError::invalid("config", "This plugin has no settings.")),
    }
}

/// The plugin's settings form: its schema and the values it gets now. Guardians only.
pub async fn get(pool: &Pool, actor: &Actor, plugin_id: &str) -> CoreResult<ConfigView> {
    actor.require_guardian()?;
    let i = installed(pool, actor, plugin_id).await?;
    let schema = schema_of(&i.manifest)?;
    let values = effective(Some(&schema), &saved(pool, &actor.household_id, plugin_id).await?);
    Ok(ConfigView { plugin_id: plugin_id.to_string(), schema, values })
}

/// Save the guardian's settings. They replace the saved ones (a setting left out, `null` or equal
/// to its default goes back to the default). Refused while the kill switch is on. A running plugin's `hearth_init` runs with them first (§6, "config
/// change"); if it does not start, nothing is saved. A disabled or paused plugin gets them at its
/// next enable or resume. `public_only` is the hosted server's guard, as for any other run.
pub async fn set(
    pool: &Pool,
    blobs: &BlobStore,
    actor: &Actor,
    plugin_id: &str,
    submitted: &Map<String, Value>,
    public_only: Option<&Guard>,
) -> CoreResult<ConfigView> {
    actor.require_guardian()?;
    let i = installed(pool, actor, plugin_id).await?;
    let schema = schema_of(&i.manifest)?;
    if super::kill_switch_on(pool).await? {
        // Nothing runs, so hearth_init could not check them, and turning the switch off does not
        // start plugins again: refuse rather than save settings the plugin would not get.
        return Err(CoreError::invalid("config", "Turn the kill switch off to change a plugin's settings."));
    }
    let keep = check(&schema, submitted)?;
    if i.runs && !i.package_blob.is_empty() {
        let loaded = load(&blobs.get(&i.package_blob)?)?;
        super::install::init_with(pool, actor, &loaded, &i.granted, &effective(Some(&schema), &keep), public_only)
            .await?;
    }
    // What changed for the plugin: the settings it got before against the ones it gets now.
    let old = effective(Some(&schema), &saved(pool, &actor.household_id, plugin_id).await?);
    let new = effective(Some(&schema), &keep);
    let mut changed: Vec<&String> = old.keys().chain(new.keys()).filter(|k| old.get(*k) != new.get(*k)).collect();
    changed.sort();
    changed.dedup();
    sqlx::query("UPDATE plugin_install SET config_json=?, updated_at=? WHERE household_id=? AND plugin_id=?")
        .bind(Value::Object(keep.clone()).to_string())
        .bind(now_iso())
        .bind(&actor.household_id)
        .bind(plugin_id)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "plugin.config", plugin_id, json!({ "changed": changed })).await?;
    get(pool, actor, plugin_id).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::plugins::install::{InstallOptions, install};
    use crate::plugins::package;
    use crate::plugins::runtime::tests::{PROBE, blobs, probe_package};
    use crate::scheduler::testkit::week;

    /// The probe's `hearth_init` calls `init_call` with `init_input`: here it writes the
    /// `week_starts` it was given to its storage, so the test can read what the plugin saw.
    fn schema() -> Value {
        json!({ "type": "object", "required": ["week_starts"], "properties": {
            "init_call": { "type": "string", "default": "kv_set" },
            "init_input": { "type": "object", "default": { "key": "seen", "value": "monday" } },
            "week_starts": { "type": "string", "enum": ["monday", "sunday"], "default": "monday" },
            "days": { "type": "integer", "minimum": 1, "maximum": 7 },
            "note": { "type": "string", "maxLength": 5 } } })
    }

    fn package_with(version: &str, schema: Value) -> Vec<u8> {
        let mut files = package::unzip(&probe_package(version, &["storage"], &[], json!({}))).unwrap();
        let mut m: Value = serde_json::from_slice(&files["manifest.json"]).unwrap();
        m["config_schema"] = schema;
        files.insert("manifest.json".into(), m.to_string().into_bytes());
        let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
        package::build(&refs)
    }

    fn opts() -> InstallOptions {
        InstallOptions {
            approved: vec!["storage".into(), "ui:report".into()],
            allow_unsigned: true,
            ..Default::default()
        }
    }

    async fn seen(pool: &Pool) -> Value {
        let v: String = sqlx::query_scalar("SELECT value_json FROM plugin_kv WHERE plugin_id=? AND key='seen'")
            .bind(PROBE)
            .fetch_one(pool)
            .await
            .unwrap();
        serde_json::from_str(&v).unwrap()
    }

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    /// The field and message `check` refuses these values with, or `None` when they pass.
    fn field_in(schema: &Value, v: Value) -> Option<(String, String)> {
        match check(schema, &map(v)) {
            Ok(_) => None,
            Err(CoreError::Invalid { field, message }) => Some((field, message)),
            Err(e) => panic!("expected invalid, got {e:?}"),
        }
    }

    async fn stored(pool: &Pool) -> Value {
        let raw: String = sqlx::query_scalar("SELECT config_json FROM plugin_install WHERE plugin_id=?")
            .bind(PROBE)
            .fetch_one(pool)
            .await
            .unwrap();
        serde_json::from_str(&raw).unwrap()
    }

    /// The `changed` list of the latest `plugin.config` audit entry.
    async fn last_changed(pool: &Pool) -> Value {
        let detail: String = sqlx::query_scalar(
            "SELECT detail_json FROM audit_log WHERE action='plugin.config' ORDER BY rowid DESC LIMIT 1",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        serde_json::from_str::<Value>(&detail).unwrap()["changed"].clone()
    }

    #[test]
    fn values_are_checked_against_the_schema() {
        let s = schema();
        let field = |v: Value| match check(&s, &map(v)) {
            Err(CoreError::Invalid { field, message }) => (field, message),
            other => panic!("expected invalid, got {other:?}"),
        };
        assert_eq!(
            field(json!({ "week_starts": "friday" })),
            ("week_starts".into(), "Choose one of: monday, sunday.".into())
        );
        assert_eq!(field(json!({ "days": 9 })), ("days".into(), "Use a number of at most 7.".into()));
        assert_eq!(field(json!({ "days": 0 })).0, "days");
        assert_eq!(field(json!({ "days": "three" })).0, "days");
        assert_eq!(field(json!({ "note": "too long" })), ("note".into(), "Use at most 5 characters.".into()));
        assert_eq!(field(json!({ "colour": "red" })).0, "colour", "a setting the schema does not declare");
        // A required setting with no default must be given.
        let strict = json!({ "type": "object", "required": ["name"], "properties": { "name": { "type": "string" } } });
        assert!(matches!(
            check(&strict, &Map::new()),
            Err(CoreError::Invalid { field, message }) if field == "name" && message == "This setting is required."
        ));
        // null means "back to the default" and is not kept.
        assert_eq!(check(&s, &map(json!({ "days": 3, "note": null }))).unwrap(), map(json!({ "days": 3 })));
        // Neither is a value equal to its default, so a later default still reaches the household.
        assert_eq!(
            check(&s, &map(json!({ "week_starts": "monday", "init_call": "kv_set", "days": 3 }))).unwrap(),
            map(json!({ "days": 3 }))
        );
        // An optional text left empty, with no default, is unset: its rules do not apply to it.
        let nick = json!({ "type": "object", "properties": {
            "nickname": { "type": "string", "minLength": 1 },
            "motto": { "type": "string", "default": "learn" } } });
        assert_eq!(check(&nick, &map(json!({ "nickname": "" }))).unwrap(), Map::new());
        // With a default, an empty text is the guardian's choice and is kept.
        assert_eq!(check(&nick, &map(json!({ "motto": "" }))).unwrap(), map(json!({ "motto": "" })));
        assert_eq!(
            field_in(&nick, json!({ "nickname": "x", "motto": "y" })),
            None,
            "a filled-in text is kept and checked"
        );
        // Exclusive bounds say the limit itself is not allowed.
        let rate = json!({ "type": "object", "properties": {
            "rate": { "type": "number", "exclusiveMinimum": 0, "exclusiveMaximum": 10 } } });
        assert_eq!(field_in(&rate, json!({ "rate": 0 })), Some(("rate".into(), "Use a number greater than 0.".into())));
        assert_eq!(field_in(&rate, json!({ "rate": 10 })), Some(("rate".into(), "Use a number less than 10.".into())));
        assert_eq!(field_in(&rate, json!({ "rate": 0.5 })), None);
        // Saved values a newer schema no longer accepts fall back to the defaults.
        let old = map(json!({ "week_starts": "sunday", "gone": 1 }));
        assert_eq!(effective(Some(&s), &old)["week_starts"], "sunday");
        assert!(!effective(Some(&s), &old).contains_key("gone"));
        let narrowed =
            json!({ "type": "object", "properties": { "week_starts": { "enum": ["monday"], "default": "monday" } } });
        assert_eq!(effective(Some(&narrowed), &old), map(json!({ "week_starts": "monday" })));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn saved_settings_reach_hearth_init_and_are_kept() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install(&pool, &b, &w.actor, &package_with("1.0.0", schema()), &opts()).await.unwrap();
        assert_eq!(seen(&pool).await, "monday", "install: the defaults");
        let v = get(&pool, &w.actor, PROBE).await.unwrap();
        assert_eq!(v.values["week_starts"], "monday");
        assert_eq!(v.schema, schema());

        // The form sends every field it shows: untouched defaults and an empty text are not kept,
        // and the audit names only the setting that changed for the plugin.
        let form = json!({ "init_call": "kv_set", "week_starts": "monday", "days": 4, "note": "" });
        set(&pool, &b, &w.actor, PROBE, &map(form), None).await.unwrap();
        assert_eq!(stored(&pool).await, json!({ "days": 4 }));
        assert_eq!(last_changed(&pool).await, json!(["days"]));

        // Saving runs hearth_init with the new values; the plugin sees them at once.
        let input = json!({ "init_input": { "key": "seen", "value": "sunday" }, "week_starts": "sunday", "days": 5 });
        let v = set(&pool, &b, &w.actor, PROBE, &map(input), None).await.unwrap();
        assert_eq!((v.values["week_starts"].clone(), v.values["days"].clone()), (json!("sunday"), json!(5)));
        assert_eq!(seen(&pool).await, "sunday");
        let kept = stored(&pool).await;
        assert!(kept.get("init_call").is_none(), "only what the guardian set is kept: {kept}");
        assert_eq!(last_changed(&pool).await, json!(["days", "init_input", "week_starts"]));

        // Enable and an update both start the plugin with the saved values, not the defaults.
        crate::plugins::set_enabled(&pool, &b, &w.actor, PROBE, false, None, false).await.unwrap();
        sqlx::query("DELETE FROM plugin_kv").execute(&pool).await.unwrap();
        crate::plugins::set_enabled(&pool, &b, &w.actor, PROBE, true, None, false).await.unwrap();
        assert_eq!(seen(&pool).await, "sunday", "enable");
        sqlx::query("DELETE FROM plugin_kv").execute(&pool).await.unwrap();
        install(&pool, &b, &w.actor, &package_with("1.1.0", schema()), &opts()).await.unwrap();
        assert_eq!(seen(&pool).await, "sunday", "update");
        assert_eq!(get(&pool, &w.actor, PROBE).await.unwrap().values["days"], 5);

        // Invalid values are refused and nothing changes.
        let e = set(&pool, &b, &w.actor, PROBE, &map(json!({ "week_starts": "friday" })), None).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "week_starts"), "{e:?}");
        assert_eq!(get(&pool, &w.actor, PROBE).await.unwrap().values["week_starts"], "sunday");
        // So are values the plugin does not start with (it cannot read grades): the old ones stay.
        let fails = json!({ "init_call": "query", "init_input": { "entity": "grades" } });
        let e = set(&pool, &b, &w.actor, PROBE, &map(fails), None).await.unwrap_err();
        assert!(e.to_string().contains("could not start"), "{e}");
        assert_eq!(get(&pool, &w.actor, PROBE).await.unwrap().values["init_call"], "kv_set");
        // A paused plugin keeps its settings for the resume, without running.
        crate::plugins::control::pause(&pool, &w.actor, PROBE).await.unwrap();
        sqlx::query("DELETE FROM plugin_kv").execute(&pool).await.unwrap();
        set(&pool, &b, &w.actor, PROBE, &map(json!({ "init_input": { "key": "seen", "value": "later" } })), None)
            .await
            .unwrap();
        let none: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM plugin_kv").fetch_one(&pool).await.unwrap();
        assert_eq!(none, 0, "paused: hearth_init did not run");
        crate::plugins::events::resume(&pool, &b, &w.actor, PROBE, None).await.unwrap();
        assert_eq!(seen(&pool).await, "later", "resume");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn settings_cannot_change_while_the_kill_switch_is_on() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install(&pool, &b, &w.actor, &package_with("1.0.0", schema()), &opts()).await.unwrap();
        crate::plugins::control::set_kill_switch(&pool, &w.actor, true).await.unwrap();
        // Turning the switch off does not start plugins again, so a save now would never reach it.
        let e = set(&pool, &b, &w.actor, PROBE, &map(json!({ "week_starts": "sunday" })), None).await.unwrap_err();
        assert!(
            matches!(&e, CoreError::Invalid { message, .. } if message == "Turn the kill switch off to change a plugin's settings."),
            "{e:?}"
        );
        assert_eq!(stored(&pool).await, json!({}));
        assert_eq!(get(&pool, &w.actor, PROBE).await.unwrap().values["week_starts"], "monday", "still readable");
        crate::plugins::control::set_kill_switch(&pool, &w.actor, false).await.unwrap();
        let after = json!({ "week_starts": "sunday", "init_input": { "key": "seen", "value": "sunday" } });
        set(&pool, &b, &w.actor, PROBE, &map(after), None).await.unwrap();
        assert_eq!(seen(&pool).await, "sunday");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn guardians_only() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install(&pool, &b, &w.actor, &package_with("1.0.0", schema()), &opts()).await.unwrap();
        let co = Actor { role: crate::auth::Role::Coteacher, ..w.actor.clone() };
        let student = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        for who in [&co, &student] {
            assert!(matches!(get(&pool, who, PROBE).await, Err(CoreError::Forbidden(_))));
            let r = set(&pool, &b, who, PROBE, &map(json!({ "week_starts": "sunday" })), None).await;
            assert!(matches!(r, Err(CoreError::Forbidden(_))));
        }
        assert_eq!(get(&pool, &w.actor, PROBE).await.unwrap().values["week_starts"], "monday");
        // An unknown plugin has no settings to show.
        let e = get(&pool, &w.actor, "org.example.missing").await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
    }
}
