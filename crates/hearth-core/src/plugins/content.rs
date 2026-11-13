//! Plugin API v1 content files (`PLUGIN_API.md` §5): every file a manifest `provides` is checked
//! against its JSON Schema in `schemas/plugin/v1/`, then by the same parser Hearth uses to load
//! it. YAML (compliance) and prompt front matter are converted to JSON first; `overlay.ics` and
//! prompt bodies are text formats, checked by their parsers (ADR-046).

use serde_json::Value;

pub const COURSES: &str = include_str!("../../schemas/plugin/v1/courses.schema.json");
pub const TEMPLATE: &str = include_str!("../../schemas/plugin/v1/template.schema.json");
pub const RESOURCES: &str = include_str!("../../schemas/plugin/v1/resources.schema.json");
pub const STUDIES: &str = include_str!("../../schemas/plugin/v1/studies.schema.json");
pub const CATEGORIES: &str = include_str!("../../schemas/plugin/v1/categories.schema.json");
pub const UI: &str = include_str!("../../schemas/plugin/v1/ui.schema.json");
pub const AI_PROMPT: &str = include_str!("../../schemas/plugin/v1/ai-prompt.schema.json");
pub const COMPLIANCE: &str = include_str!("../../schemas/plugin/v1/compliance.schema.json");
pub const STRUCTURE: &str = include_str!("../../schemas/plugin/v1/structure.schema.json");

/// Every `provides` key and whether it names a directory (ending in `/`) or a single file.
pub const KINDS: [(&str, bool); 10] = [
    ("courses", false),
    ("templates", true),
    ("resources", false),
    ("studies", false),
    ("calendar_overlay", false),
    ("compliance", true),
    ("structure", true),
    ("block_categories", false),
    ("report_layouts", true),
    ("ai_prompts", true),
];

/// Validate JSON against one of the schemas above; errors read "/path: message".
pub fn against(schema: &str, v: &Value) -> Result<(), Vec<String>> {
    let s: Value = serde_json::from_str(schema).expect("schema is JSON");
    let validator = jsonschema::validator_for(&s).expect("schema compiles");
    let errs: Vec<String> = validator
        .iter_errors(v)
        .map(|e| {
            let at = e.instance_path().to_string();
            format!("{}: {e}", if at.is_empty() { "/" } else { &at })
        })
        .collect();
    if errs.is_empty() { Ok(()) } else { Err(errs) }
}

fn json(text: &str) -> Result<Value, Vec<String>> {
    serde_json::from_str(text).map_err(|e| vec![format!("not valid JSON: {e}")])
}

/// Check an `overlay.ics`: VEVENTs only, each with a UID, summary and start; no alarms, no attendees.
pub fn check_overlay(ics: &str) -> Result<(), Vec<String>> {
    let mut errs = Vec::new();
    if !ics.trim_start().starts_with("BEGIN:VCALENDAR") {
        errs.push("not an iCalendar file (BEGIN:VCALENDAR)".to_string());
    }
    for line in ics.lines().map(str::trim) {
        let name = line.split([':', ';']).next().unwrap_or("").to_ascii_uppercase();
        match name.as_str() {
            "BEGIN" | "END" => {
                let what = line.split(':').nth(1).unwrap_or("").trim().to_ascii_uppercase();
                if !matches!(what.as_str(), "VCALENDAR" | "VEVENT" | "VTIMEZONE" | "STANDARD" | "DAYLIGHT") {
                    errs.push(format!("{what} components are not allowed in an overlay"));
                }
            }
            "ATTENDEE" | "ORGANIZER" => errs.push(format!("{name} is not allowed in an overlay")),
            _ => {}
        }
    }
    let events: Vec<&str> = ics.split("BEGIN:VEVENT").skip(1).collect();
    if events.is_empty() {
        errs.push("the overlay has no events".to_string());
    }
    for (i, e) in events.iter().enumerate() {
        let body = e.split("END:VEVENT").next().unwrap_or("");
        if crate::calendar::caldav::parse_vevent(&format!("BEGIN:VEVENT{body}END:VEVENT")).is_none() {
            errs.push(format!("event {}: needs UID, SUMMARY and DTSTART", i + 1));
        }
    }
    if errs.is_empty() { Ok(()) } else { Err(errs) }
}

/// Front matter of an AI prompt template (`---` YAML `---` then the body).
pub fn prompt_front_matter(md: &str) -> Result<Value, Vec<String>> {
    let md = md.replace("\r\n", "\n");
    let rest = md.strip_prefix("---\n").ok_or_else(|| vec!["starts with --- front matter".to_string()])?;
    let (front, body) = rest.split_once("\n---").ok_or_else(|| vec!["front matter ends with ---".to_string()])?;
    if body.trim_start_matches('-').trim().is_empty() {
        return Err(vec!["the template has no body".to_string()]);
    }
    serde_yaml_ng::from_str(front).map_err(|e| vec![format!("front matter: {e}")])
}

/// Validate one file `name` of `kind`. Directory kinds validate each file inside them.
pub fn validate_file(kind: &str, name: &str, text: &str) -> Result<(), Vec<String>> {
    let prefix =
        |r: Result<(), Vec<String>>| r.map_err(|e| e.into_iter().map(|x| format!("{name}: {x}")).collect::<Vec<_>>());
    prefix(match kind {
        "courses" => json(text).and_then(|v| against(COURSES, &v)),
        "templates" => json(text).and_then(|v| against(TEMPLATE, &v)),
        "resources" => json(text).and_then(|v| against(RESOURCES, &v)),
        "studies" => json(text).and_then(|v| against(STUDIES, &v)),
        "block_categories" => json(text).and_then(|v| against(CATEGORIES, &v)),
        "report_layouts" => json(text).and_then(|v| against(UI, &v)),
        "calendar_overlay" => check_overlay(text),
        "compliance" => serde_yaml_ng::from_str::<Value>(text)
            .map_err(|e| vec![format!("not valid YAML: {e}")])
            .and_then(|v| against(COMPLIANCE, &v))
            .and_then(|_| crate::compliance::packs::parse(text).map(|_| ()).map_err(|e| vec![e.to_string()])),
        "structure" => json(text)
            .and_then(|v| against(STRUCTURE, &v).map(|_| v))
            .and_then(|v| crate::books::pack::validate(&v).map_err(|e| vec![e.to_string()])),
        "ai_prompts" => prompt_front_matter(text).and_then(|v| against(AI_PROMPT, &v)),
        other => Err(vec![format!("unknown content kind {other}")]),
    })
}

/// Is `name` a file this directory kind reads?
pub fn wanted_in_dir(kind: &str, name: &str) -> bool {
    match kind {
        "templates" | "report_layouts" => name.ends_with(".json"),
        "structure" => name.ends_with(".structure.json"),
        "compliance" => name.ends_with(".yaml") || name.ends_with(".yml"),
        "ai_prompts" => name.ends_with(".md"),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ok(kind: &str, text: &str) {
        validate_file(kind, "f", text).unwrap_or_else(|e| panic!("{kind} should be valid: {e:?}"));
    }
    fn bad(kind: &str, text: &str, needle: &str) {
        let e = validate_file(kind, "f", text).expect_err(&format!("{kind} should be invalid"));
        assert!(e.iter().any(|x| x.contains(needle)), "{kind}: expected {needle:?} in {e:?}");
    }

    #[test]
    fn courses() {
        let c = json!({ "courses": [{ "key": "catechism-6-12", "title": "Catechism, Ages 6–12", "subject": "Religion",
            "compliance_subjects": [], "grade_band": "1-6", "grading_scheme": "complete",
            "units": [{ "title": "Unit 1", "lessons": [{ "title": "Lesson 1", "objectives": "…", "est_minutes": 20 }] }] }] });
        ok("courses", &c.to_string());
        let mut b = c.clone();
        b["courses"][0]["grading_scheme"] = json!("vibes");
        bad("courses", &b.to_string(), "/courses/0/grading_scheme");
        bad("courses", "{", "not valid JSON");
    }

    #[test]
    fn templates_including_every_built_in() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/templates");
        for f in std::fs::read_dir(dir).unwrap() {
            let p = f.unwrap().path();
            ok("templates", &std::fs::read_to_string(&p).unwrap());
        }
        bad(
            "templates",
            &json!({ "key": "x", "name": "X", "applies_to": ["planet"], "steps": [] }).to_string(),
            "/applies_to/0",
        );
    }

    #[test]
    fn resources_and_studies() {
        ok("resources", &json!({ "resources": [{ "name": "Khan Academy", "url": "https://www.khanacademy.org", "description": "Free courses.",
            "cost": "Free", "grades": "K-12", "subjects": ["Math"], "formats": ["online"], "approaches": ["eclectic"], "license": "CC-BY-NC-SA" }] }).to_string());
        bad(
            "resources",
            &json!({ "resources": [{ "name": "X", "url": "ftp://x", "description": "d" }] }).to_string(),
            "/resources/0/url",
        );
        ok("studies", &json!({ "studies": [{ "title": "A study", "authors": "Smith", "venue": "J", "year": 2020,
            "evidence_label": "peer_reviewed_journal", "design": "RCT", "categories": ["Math instruction"], "summary": "S.", "url": "https://x.org", "doi": "10.1000/xyz" }] }).to_string());
        bad("studies", &json!({ "studies": [{ "title": "A", "authors": "B", "year": 2020, "evidence_label": "blog", "summary": "S" }] }).to_string(), "/studies/0/evidence_label");
    }

    #[test]
    fn overlay() {
        ok(
            "calendar_overlay",
            "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a@x\r\nSUMMARY:Feast\r\nDTSTART;VALUE=DATE:20261208\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
        );
        bad(
            "calendar_overlay",
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:a\nSUMMARY:X\nDTSTART:20261208T100000Z\nBEGIN:VALARM\nEND:VALARM\nEND:VEVENT\nEND:VCALENDAR\n",
            "VALARM",
        );
        bad(
            "calendar_overlay",
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:a\nSUMMARY:X\nDTSTART:20261208T100000Z\nATTENDEE:mailto:a@b\nEND:VEVENT\nEND:VCALENDAR\n",
            "ATTENDEE",
        );
    }

    #[test]
    fn compliance_and_structure() {
        let tx = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/compliance/us-tx/pack.yaml"),
        )
        .unwrap();
        ok("compliance", &tx);
        bad("compliance", "jurisdiction: [", "YAML");
        // A pack may never carry program dates: a window only names its signed feed.
        bad(
            "compliance",
            &tx.replace("window: { feed: us-tx/tefa }", "window: { opens: 2027-01-05, closes: 2027-03-01 }"),
            "/requirements/2/window",
        );
        bad("compliance", &tx.replace("level: optional", "level: maybe"), "/requirements/2/level");
        ok("structure", &json!({ "format": "hearth-structure/1", "nodes": [{ "kind": "chapter", "number": "1", "children": [
            { "kind": "section", "number": "1.1", "problem_sets": [{ "kind": "problem_set", "numbering": "1.1.{n}", "problem_count": 8 }] }] }] }).to_string());
        bad(
            "structure",
            &json!({ "format": "hearth-structure/1", "nodes": [{ "kind": "chapter", "text": "Once upon" }] })
                .to_string(),
            "/nodes/0",
        );
        bad("structure", &json!({ "format": "hearth-structure/1", "nodes": [{ "kind": "chapter", "children": [{ "kind": "section", "answers": ["42"] }] }] }).to_string(), "/nodes/0/children/0");
    }

    #[test]
    fn categories_reports_and_prompts() {
        ok("block_categories", &json!({ "categories": [{ "key": "catechism", "label": "Catechism", "kind": "academic", "color_bg": "#eef2ff", "color_fg": "#3730a3", "compliance_subjects": [] }] }).to_string());
        bad(
            "block_categories",
            &json!({ "categories": [{ "key": "c", "label": "C", "kind": "academic", "color_bg": "blue" }] })
                .to_string(),
            "/categories/0/color_bg",
        );
        ok("report_layouts", &json!({ "ui": "1", "title": "Reading minutes by week", "blocks": [
            { "type": "stat", "label": "This week", "value": "185 min" },
            { "type": "chart", "kind": "bar", "x": ["W40", "W41"], "series": [{ "name": "Eli", "values": [120, 150] }] },
            { "type": "table", "columns": ["Week", "Minutes"], "rows": [["W40", 120]] },
            { "type": "text", "text": "Minutes come from logged reading sessions." },
            { "type": "button", "label": "Export CSV", "action": "export_csv" },
            { "type": "list", "items": ["a"] }, { "type": "divider" },
            { "type": "link", "label": "Progress", "href": "/progress" },
            { "type": "form", "schema": { "type": "object" }, "action": "save" } ] }).to_string());
        bad(
            "report_layouts",
            &json!({ "ui": "1", "title": "T", "blocks": [{ "type": "html", "html": "<script>" }] }).to_string(),
            "/blocks/0",
        );
        // `//host` is another site, not a Hearth route.
        bad(
            "report_layouts",
            &json!({ "ui": "1", "title": "T", "blocks": [{ "type": "link", "label": "x", "href": "//evil.example/x" }] }).to_string(),
            "/blocks/0",
        );
        ok(
            "ai_prompts",
            "---\nfeature: draft_feedback\nversion: 1\ntier: small\ndata_class: D2\n---\nYou are helping a parent.\n",
        );
        bad("ai_prompts", "---\nfeature: draft_feedback\nversion: 1\ntier: huge\ndata_class: D2\n---\nBody\n", "/tier");
        bad("ai_prompts", "no front matter", "front matter");
    }
}
