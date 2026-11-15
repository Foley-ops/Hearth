//! Plugin API v1 manifest (`docs/addendum/PLUGIN_API.md` §3): the JSON Schema in
//! `schemas/plugin/v1/manifest.schema.json` (unknown keys, bad ids and versions fail), then the
//! rules a schema cannot express.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const SCHEMA: &str = include_str!("../../schemas/plugin/v1/manifest.schema.json");
/// Plugin API major versions this Hearth reads: the current one. (The pre-v1 content-pack and
/// code-plugin manifests from v0.2–v0.5 are read through `legacy`.)
pub const SUPPORTED_API: [&str; 1] = ["1"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Author {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Content,
    Code,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output_kb: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Code {
    pub module: String,
    pub exports: Vec<String>,
    #[serde(default)]
    pub limits: Limits,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct UiContribution {
    pub slot: String,
    pub view: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub confirm: Option<String>,
    /// A JSON Schema (`"type": "object"`) for the action's `params`. Hearth checks params against
    /// it before `run_action`, and an AI app sees it as the MCP tool's input schema (§9). Without
    /// one, the UI may pass any object and an AI app may pass none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_schema: Option<Value>,
}

/// The largest action input schema Hearth accepts (the same ceiling as an AI answer schema).
pub const MAX_INPUT_SCHEMA: usize = crate::ai::validate::MAX_SCHEMA;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Mcp {
    #[serde(default)]
    pub expose_actions: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub api: String,
    pub id: String,
    pub name: String,
    pub version: String,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_hearth: Option<String>,
    pub authors: Vec<Author>,
    pub license: String,
    pub description: String,
    /// Content kind (`courses`, `templates`, …) → file or directory (ending in `/`) in the package.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub provides: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<Code>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capabilities: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ui: Vec<UiContribution>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<Action>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_schema: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp: Option<Mcp>,
}

/// The capability a UI slot needs.
pub fn slot_capability(slot: &str) -> Option<&'static str> {
    Some(match slot {
        "sidebar" => "ui:sidebar",
        "today_card" => "ui:today_card",
        "progress.report" => "ui:report",
        "student_tab" => "ui:student_tab",
        "assignment_template" => "ui:assignment_template",
        _ => return None,
    })
}

/// `(major, minor, patch)` of a SemVer string (pre-release and build ignored).
pub fn semver(v: &str) -> Option<(u64, u64, u64)> {
    let core = v.split(['-', '+']).next()?;
    let mut it = core.split('.').map(|p| p.parse::<u64>().ok());
    let t = (it.next()??, it.next()??, it.next()??);
    it.next().is_none().then_some(t)
}

fn schema_errors(v: &Value) -> Vec<String> {
    let schema: Value = serde_json::from_str(SCHEMA).expect("manifest schema is JSON");
    let validator = jsonschema::validator_for(&schema).expect("manifest schema compiles");
    validator
        .iter_errors(v)
        .map(|e| {
            let at = e.instance_path().to_string();
            format!("{}: {e}", if at.is_empty() { "/" } else { &at })
        })
        .collect()
}

/// Validate a manifest for the Hearth version `hearth` (e.g. `env!("CARGO_PKG_VERSION")`).
pub fn validate(v: &Value, hearth: &str) -> Result<Manifest, Vec<String>> {
    if let Some(api) = v.get("api").and_then(Value::as_str)
        && !SUPPORTED_API.contains(&api)
    {
        return Err(vec![format!(
            "/api: Plugin API {api} is not supported by this Hearth (supports {})",
            SUPPORTED_API.join(", ")
        )]);
    }
    let errs = schema_errors(v);
    if !errs.is_empty() {
        return Err(errs);
    }
    let m: Manifest = serde_json::from_value(v.clone()).map_err(|e| vec![format!("/: {e}")])?;
    let mut errs = Vec::new();
    if let Some(min) = &m.min_hearth
        && semver(min) > semver(hearth)
    {
        errs.push(format!("/min_hearth: needs Hearth {min} or newer"));
    }
    for (i, u) in m.ui.iter().enumerate() {
        if let Some(cap) = slot_capability(&u.slot)
            && !m.capabilities.iter().any(|c| c == cap)
        {
            errs.push(format!("/ui/{i}: the {} slot needs the {cap} capability", u.slot));
        }
        if u.slot != "assignment_template" && m.code.is_none() {
            errs.push(format!("/ui/{i}: only code plugins render views"));
        }
    }
    if let Some(code) = &m.code {
        let has = |e: &str| code.exports.iter().any(|x| x == e);
        if !m.actions.is_empty() && !has("run_action") {
            errs.push("/actions: actions need the run_action export".into());
        }
        if !m.events.is_empty() && !has("on_event") {
            errs.push("/events: subscribed events need the on_event export".into());
        }
        if m.ui.iter().any(|u| u.slot == "progress.report") && !has("run_report") {
            errs.push("/ui: a progress.report view needs the run_report export".into());
        }
        if m.ui.iter().any(|u| !matches!(u.slot.as_str(), "progress.report" | "assignment_template"))
            && !has("render_view")
        {
            errs.push("/ui: views need the render_view export".into());
        }
    }
    let mut seen = std::collections::HashSet::new();
    for (i, a) in m.actions.iter().enumerate() {
        if !seen.insert(a.id.as_str()) {
            errs.push(format!("/actions: duplicate action id {}", a.id));
        }
        if let Some(schema) = &a.input_schema {
            if schema.to_string().len() > MAX_INPUT_SCHEMA {
                errs.push(format!("/actions/{i}/input_schema: the schema is larger than {MAX_INPUT_SCHEMA} bytes"));
            } else if let Err(e) = jsonschema::validator_for(schema) {
                errs.push(format!("/actions/{i}/input_schema: not a JSON Schema Hearth can check: {e}"));
            }
        }
    }
    if m.mcp.as_ref().is_some_and(|x| x.expose_actions) && m.actions.is_empty() {
        errs.push("/mcp: expose_actions needs at least one action".into());
    }
    if errs.is_empty() { Ok(m) } else { Err(errs) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The §3 example manifest (with a 0.6.0 Hearth).
    pub fn example() -> Value {
        json!({
          "api": "1",
          "id": "org.example.reading-report",
          "name": "Reading minutes report",
          "version": "1.2.0",
          "kind": "code",
          "min_hearth": "0.6.0",
          "authors": [{ "name": "Example Dev", "url": "https://example.org" }],
          "license": "MIT",
          "description": "Adds a weekly reading-minutes report per student.",
          "provides": {
            "courses": "content/courses.json", "templates": "content/templates/", "resources": "content/resources.json",
            "studies": "content/studies.json", "calendar_overlay": "content/overlay.ics", "compliance": "content/compliance/",
            "structure": "content/structure/", "block_categories": "content/categories.json",
            "report_layouts": "content/reports/", "ai_prompts": "content/ai/"
          },
          "code": {
            "module": "plugin.wasm",
            "exports": ["hearth_init", "on_event", "run_report", "run_action", "render_view"],
            "limits": { "memory_mb": 64, "timeout_ms": 2000, "max_output_kb": 1024 }
          },
          "capabilities": ["read:students", "read:reading", "ui:report", "storage"],
          "events": ["reading.session_logged", "week.started"],
          "ui": [{ "slot": "progress.report", "view": "ui/weekly-minutes.json" }],
          "actions": [{ "id": "export_csv", "label": "Export reading minutes", "confirm": null }],
          "config_schema": { "type": "object", "properties": { "week_starts": { "enum": ["monday", "sunday"], "default": "monday" } } },
          "mcp": { "expose_actions": false }
        })
    }

    fn with(edit: impl FnOnce(&mut Value)) -> Result<Manifest, Vec<String>> {
        let mut v = example();
        edit(&mut v);
        validate(&v, "0.6.0")
    }

    fn fails_at(r: Result<Manifest, Vec<String>>, path: &str) {
        let e = r.expect_err("should fail");
        assert!(e.iter().any(|x| x.starts_with(path)), "expected an error at {path}: {e:?}");
    }

    #[test]
    fn the_spec_example_is_valid() {
        let m = validate(&example(), "0.6.0").unwrap();
        assert_eq!(m.kind, Kind::Code);
        assert_eq!(m.provides.len(), 10);
        assert_eq!(m.code.unwrap().limits.timeout_ms, Some(2000));
    }

    #[test]
    fn unknown_keys_fail() {
        fails_at(with(|v| v["homepage"] = json!("https://x")), "/");
        fails_at(with(|v| v["code"]["threads"] = json!(4)), "/code");
        fails_at(with(|v| v["authors"][0]["twitter"] = json!("@x")), "/authors/0");
        fails_at(with(|v| v["provides"]["videos"] = json!("content/v.json")), "/provides");
    }

    #[test]
    fn bad_ids_and_versions_fail() {
        for id in ["reading-report", "Org.Example.X", "org..x", "org.example.", "org.example x", "-org.x"] {
            fails_at(with(|v| v["id"] = json!(id)), "/id");
        }
        for ver in ["1.2", "v1.2.0", "1.2.0.0", "01.2.0", "latest"] {
            fails_at(with(|v| v["version"] = json!(ver)), "/version");
        }
        assert!(with(|v| v["version"] = json!("1.2.0-beta.1+build.5")).is_ok());
        fails_at(with(|v| v["api"] = json!("2")), "/api");
        fails_at(with(|v| v["min_hearth"] = json!("9.0.0")), "/min_hearth");
    }

    #[test]
    fn paths_capabilities_and_cross_field_rules() {
        fails_at(with(|v| v["provides"]["courses"] = json!("../courses.json")), "/provides/courses");
        fails_at(with(|v| v["provides"]["courses"] = json!("/etc/courses.json")), "/provides/courses");
        fails_at(with(|v| v["provides"]["templates"] = json!("content/templates")), "/provides/templates");
        fails_at(with(|v| v["code"]["module"] = json!("plugin.exe")), "/code/module");
        fails_at(with(|v| v["capabilities"] = json!(["read:answer_keys"])), "/capabilities/0");
        fails_at(with(|v| v["capabilities"] = json!(["net:localhost"])), "/capabilities/0");
        fails_at(with(|v| v["events"] = json!(["grade.changed"])), "/events/0");
        fails_at(with(|v| v["capabilities"] = json!(["read:reading"])), "/ui/0");
        fails_at(with(|v| v["code"]["exports"] = json!(["run_report"])), "/actions");
        fails_at(with(|v| v["kind"] = json!("content")), "/");
        fails_at(with(|v| v["actions"][0]["input_schema"] = json!({ "type": "string" })), "/actions/0/input_schema");
        fails_at(with(|v| v["actions"][0]["input_schema"] = json!({ "properties": {} })), "/actions/0");
        fails_at(
            with(|v| {
                v["actions"][0]["input_schema"] = json!({ "type": "object", "properties": { "n": { "type": 5 } } })
            }),
            "/actions/0/input_schema",
        );
        let m = with(|v| {
            v["actions"][0]["input_schema"] =
                json!({ "type": "object", "properties": { "week": { "type": "string" } }, "additionalProperties": false })
        })
        .unwrap();
        assert!(m.actions[0].input_schema.is_some());
        let content = json!({
            "api": "1", "id": "org.example.faith", "name": "Faith", "version": "1.0.0", "kind": "content",
            "authors": [{ "name": "Hearth" }], "license": "CC0-1.0", "description": "A course.",
            "provides": { "courses": "content/courses.json" }
        });
        assert!(validate(&content, "0.6.0").is_ok());
        let mut no_provides = content.clone();
        no_provides.as_object_mut().unwrap().remove("provides");
        fails_at(validate(&no_provides, "0.6.0"), "/");
    }
}
