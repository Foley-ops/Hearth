# Plugin API v1

**Status:** Approved for build after S232 (R22). The original plan already built a basic pack installer (S205–S207) and a basic WASM host (S225–S226). This document is the contract they must conform to; BUILD_PLAN_2 Phase 20 brings them in line.

## 1. Two kinds of plugin

| Kind | What it is | Can run code | Typical use |
|---|---|---|---|
| Content pack | Data only: courses, templates, resources, studies, calendar overlays, compliance rules, structures, block categories, report layouts, AI prompt templates | No | A faith curriculum, a co-op's shared courses, a publisher's assignment templates |
| Code plugin | A WebAssembly module run in a sandbox (Extism), plus optional content | Yes, inside the sandbox | A custom report, an integration with an outside service, a new assignment generator |

A single `.hpack` can carry both. Prefer content; add code only when something must compute.

## 2. Package layout

```
example.hpack (zip)
  manifest.json                 # required
  icon.svg                      # optional, ≤ 64 KB, no scripts
  content/                      # files referenced by manifest.provides
  plugin.wasm                   # code plugins only
  ui/                           # declarative UI definitions (§8)
  SIGNATURE                     # ed25519 signature over all other files (§10)
```

## 3. Manifest

```json
{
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
    "courses": "content/courses.json",
    "templates": "content/templates/",
    "resources": "content/resources.json",
    "studies": "content/studies.json",
    "calendar_overlay": "content/overlay.ics",
    "compliance": "content/compliance/",
    "structure": "content/structure/",
    "block_categories": "content/categories.json",
    "report_layouts": "content/reports/",
    "ai_prompts": "content/ai/"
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
}
```

Rules: `id` is reverse-DNS and globally unique; `version` is SemVer; `api` is the Plugin API major version (Hearth supports the current and previous major); unknown manifest keys fail validation. An action may also declare `input_schema`, a JSON Schema with `"type": "object"` for its `params` (checked before `run_action`, and the MCP tool's input schema, §9; ADR-172).

## 4. Namespacing, ownership and uninstall

- Everything a pack adds gets an id prefixed with the plugin id (`org.example.faith/course/catechism-6-12`). Two packs can never overwrite each other or user data.
- Rows created from pack definitions carry `source_pack_id`.
- **Disable:** pack-provided definitions are hidden; nothing is deleted.
- **Uninstall:** pack-provided definitions are removed; user data created from them (a course the guardian is using, assignments, grades) is kept and detached, after the guardian sees a summary and confirms.
- **Update:** a new version replaces the pack's definitions; if the update adds capabilities, the guardian must approve again before it activates.

## 5. Content file schemas

Every file is validated against a JSON Schema shipped in `crates/hearth-core/schemas/plugin/v1/`. Summaries:

**courses.json**
```json
{ "courses": [ {
  "key": "catechism-6-12", "title": "Catechism, Ages 6–12", "subject": "Religion",
  "compliance_subjects": [], "grade_band": "1-6", "grading_scheme": "complete",
  "units": [ { "title": "Unit 1", "lessons": [ { "title": "Lesson 1", "objectives": "…", "est_minutes": 20 } ] } ]
} ] }
```

**templates/*.json** — the assignment template format in PROJECT.md §B8.

**resources.json** — `{ "resources": [ { "name", "url", "description", "cost", "grades", "subjects", "formats", "approaches", "license" } ] }`.

**studies.json** — `{ "studies": [ { "title", "authors", "venue", "year", "evidence_label", "design", "categories", "summary", "url", "doi" } ] }`. Evidence label is one of `peer_reviewed_journal`, `peer_reviewed_conference`, `government_report`, `working_paper`, `advocacy_organization`.

**overlay.ics** — RFC 5545 VEVENTs shown as a read-only calendar overlay (feast days, co-op calendar). No VALARM, no attendees.

**compliance/** — compliance pack format (PROJECT.md §8.12) with `verified`. Packs from plugins are always treated as unverified and hidden from the jurisdiction picker unless the Hearth maintainers' signing key signed them.

**structure/*.structure.json** — PROJECT.md §B8 structure format; the no-content rule applies.

**categories.json** — `{ "categories": [ { "key", "label", "kind", "color_bg", "color_fg", "compliance_subjects" } ] }`.

**reports/*.json** — report layouts (§8) that read from approved data.

**ai/*.md** — AI prompt templates (AI_INTEGRATION.md §9). They run only if the guardian enabled AI and the matching feature.

## 6. Code plugins: runtime

- Runtime: Extism host in `hearth-core::plugins::host`, one instance per plugin per call, WASI disabled except clocks.
- Limits from the manifest, capped by host maximums: memory ≤ 128 MB, timeout ≤ 10 s, output ≤ 4 MB. Exceeding a limit aborts the call and logs it.
- No file system, no sockets, no environment. Everything goes through host functions.
- All data crossing the boundary is UTF-8 JSON.

### Exports the plugin may implement

| Export | Input | Output | Called when |
|---|---|---|---|
| `hearth_init` | `{ "api": "1", "plugin_id", "config" }` | `{ "ok": true }` | install, enable, config change |
| `on_event` | `{ "event", "id", "at", "payload" }` | `{ "ok": true, "drafts"?: [...] }` | a subscribed event fires (§7) |
| `run_report` | `{ "report", "params" }` | a UI document (§8) | the user opens a report slot |
| `run_action` | `{ "action", "params" }` | `{ "ok", "message"?, "drafts"?, "download"? }` | the user triggers an action |
| `render_view` | `{ "view", "params" }` | a UI document (§8) | the user opens a plugin view |

### Host functions

| Function | Capability | Input → output |
|---|---|---|
| `hearth_query` | `read:<entity>` | `{ "entity", "filter", "fields", "limit" }` → `{ "rows": [...] }` |
| `hearth_draft` | `draft:<entity>` | `{ "entity", "op": "create|update", "data" }` → `{ "draft_id" }` (lands in the guardian's approval inbox) |
| `hearth_kv_get` / `hearth_kv_set` / `hearth_kv_delete` | `storage` | plugin-private key/value, 10 MB per plugin |
| `hearth_http` | `net:<host>` | `{ "method", "url", "headers", "body" }` → `{ "status", "headers", "body" }`; only listed hosts, HTTPS only, 5 MB cap |
| `hearth_ai_complete` | `ai:complete` | `{ "prompt_template" | "messages", "schema"?, "data_class" }` → `{ "output" }`; routed by the model gateway and subject to the guardian's AI settings |
| `hearth_log` | none | `{ "level", "message" }` |
| `hearth_now` | none | `{ "utc", "household_tz" }` |

Plugins never write directly. Every change a plugin proposes is a draft the guardian accepts, using the same AI drafts inbox (renamed "Drafts" once plugins use it).

### Capability vocabulary

`read:students`, `read:schedule`, `read:courses`, `read:assignments`, `read:submissions`, `read:grades`, `read:reading`, `read:textbooks`, `read:progress`, `read:compliance`, `read:portfolio`,
`draft:schedule`, `draft:assignments`, `draft:lessons`, `draft:portfolio`, `draft:messages`,
`storage`, `net:<host>`, `ai:complete`,
`ui:sidebar`, `ui:today_card`, `ui:report`, `ui:student_tab`, `ui:assignment_template`,
`events:<event>`.

Never grantable: answer keys, other households, community data, credentials, settings, other plugins' storage. Any capability that reads student work (`read:submissions`, `read:grades`, `read:progress`, `read:portfolio`) is shown on the install screen in plain words ("can see your children's grades").

## 7. Events

| Event | Payload |
|---|---|
| `assignment.created` | assignment id, student id, course id, due |
| `assignment.submitted` | assignment id, student id, submitted at |
| `assignment.graded` | assignment id, student id, score, max |
| `block.status_changed` | block id, occurrence, old, new |
| `reading.session_logged` | entry id, student id, minutes, pages, chapters |
| `reading.finished` | entry id, student id, days |
| `textbook.section_done` | textbook id, node id, student id |
| `progress.flag_raised` | flag id, student id, rule |
| `week.started` | ISO week, household tz |
| `term.started` / `term.ended` | term id |
| `compliance.task_due` | task id, due |

Delivery is asynchronous, at least once, in order per plugin, with an idempotency `id`. A plugin that fails 5 deliveries in a row is paused and the guardian is told.

## 8. UI contributions (declarative)

Plugins never inject HTML or JavaScript into Hearth. They return a JSON UI document that Hearth renders with its own components, so plugin views match the app, stay accessible and cannot run scripts.

```json
{
  "ui": "1",
  "title": "Reading minutes by week",
  "blocks": [
    { "type": "stat", "label": "This week", "value": "185 min" },
    { "type": "chart", "kind": "bar", "x": ["W40","W41","W42"], "series": [{ "name": "Eli", "values": [120,150,185] }] },
    { "type": "table", "columns": ["Week","Minutes"], "rows": [["W40",120],["W41",150]] },
    { "type": "text", "text": "Minutes come from logged reading sessions." },
    { "type": "button", "label": "Export CSV", "action": "export_csv" }
  ]
}
```

Block types in v1: `text`, `stat`, `table`, `chart` (`bar`, `line`, `dot`), `list`, `form` (fields from a JSON Schema, submits to an action), `button` (calls an action), `link` (to a Hearth route or an `https` URL with a confirmation), `divider`.

Slots: `sidebar` (own page), `today_card`, `progress.report`, `student_tab` (guardian-side student page), `assignment_template` (adds templates to the builder through content, not code).

Student-facing slots do not exist in v1. Plugins cannot show anything to students.

## 9. MCP

If the manifest sets `"mcp": { "expose_actions": true }` and the guardian allows it, each plugin action is listed as an MCP tool `plugin_<id>_<action>` with draft scope. Off by default.

As built (ADR-172): the guardian's switch is **Allow in AI apps** on the plugin in Settings → Plugins (audited); turning it off, pausing or disabling the plugin, or the kill switch removes the tools at once, and an update that adds actions turns it off. The tool's input schema is the action's `input_schema` (none declared: no arguments). A call only proposes drafts: the run cannot write storage or use `hearth_http`, and the app gets back only the drafts' ids, never the action's message or file. A run that fails keeps none of its drafts, and the app gets Hearth's words for why, never the plugin's error text.

## 10. Signing, install and trust

- Packages are signed with an ed25519 publisher key (`hearth-cli plugin sign`). The install screen shows the publisher, whether the key is known, and the capabilities in plain words.
- Unsigned packages install only with a guardian override and a warning.
- Hearth keeps an audit log of every host-function call (plugin, function, capability, time, size).
- A global kill switch disables all code plugins; a per-plugin switch pauses one.

## 11. Developer kit

- `hearth-cli plugin new <id> --kind content|code` scaffolds a project.
- `hearth-cli plugin validate <dir>` checks the manifest and every content file against the schemas.
- `hearth-cli plugin test <dir>` runs the plugin's exports against the fixture household with a fake clock and records host calls.
- `hearth-cli plugin pack <dir>` builds the `.hpack`; `plugin sign` signs it.
- PDKs: Rust (`extism-pdk`) template first; other Extism PDK languages work because the ABI is JSON.

## 12. Examples to ship

1. `org.hearth.example.faith` — content pack: a course with placeholder lessons and a calendar overlay (already built in S206; bring it to v1).
2. `org.hearth.example.reading-report` — code plugin: weekly reading minutes per student as a `progress.report` (replace S226's example).
3. `org.hearth.example.spaced-review` — code plugin: on `textbook.section_done`, drafts a short review assignment 3 and 10 days later.
