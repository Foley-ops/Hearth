# Writing Hearth plugins

This guide is for people who build plugins for Hearth. It is drawn from the Plugin API v1 contract
(`docs/addendum/PLUGIN_API.md`) and from how Hearth implements it, plus a walkthrough of the
developer kit in `hearth-cli`. When the two disagree, PLUGIN_API.md is the contract.

Hearth is local-first homeschool software. A household's data stays on its computer. Plugins work
inside that promise: they see only what the guardian lets them see, they cannot reach the
network except for hosts the guardian approved, and they never change anything themselves. Every
change a plugin wants is a draft that waits in the guardian's Drafts inbox.

## 1. Two kinds of plugin

| Kind | What it is | Runs code | Typical use |
|---|---|---|---|
| Content pack | Data only: courses, assignment templates, resources, studies, calendar overlays, compliance rules, textbook structures, block categories, report layouts, AI prompt templates | No | A co-op's shared courses, a publisher's assignment templates |
| Code plugin | A WebAssembly module run in a sandbox (Extism), plus optional content | Yes, in the sandbox | A custom report, an assignment generator, an integration with an outside service |

One `.hpack` can carry both. Prefer content; add code only when something has to compute.

## 2. Quick start with the developer kit

```
hearth-cli plugin new org.example.nature-study --kind content   # or --kind code
hearth-cli plugin validate nature-study
hearth-cli plugin test nature-study        # code plugins: runs against a demo household
hearth-cli plugin pack nature-study        # writes org.example.nature-study-0.1.0.hpack
hearth-cli plugin keygen --name example-press --dir keys   # once; prints your secret
HEARTH_PLUGIN_SK=... hearth-cli plugin sign org.example.nature-study-0.1.0.hpack --publisher "Example Press"
hearth-cli plugin verify org.example.nature-study-0.1.0.hpack
```

- `plugin new <id> --kind content|code [--dir .]` makes `<dir>/<last part of the id>`. It never
  overwrites. A content pack starts with a sample course. A code plugin starts as a standalone Rust
  project using `extism-pdk`, with a `progress.report` view, a `say_hello` action and a README.
- `plugin validate <dir>` checks the manifest and every content file against the v1 schemas, and
  checks that a code module loads against Hearth's host functions. These are the same checks Hearth
  runs at install.
- `plugin test <dir>` installs the plugin into a throwaway copy of the demo household (Eli and
  June) with every capability it asks for. It runs on a fake clock (`2026-11-10T15:00:00Z`) and
  calls `hearth_init`, every declared view and every action. It prints a JSON report: what each
  run returned, how many drafts are waiting, and every host call. It exits 1 if any run failed.
- `plugin pack <dir> [--out file]` writes the `.hpack` with only package files (§3). For a code
  plugin it uses `plugin.wasm`, or if that is missing, the release build in
  `target/wasm32-unknown-unknown/release/`.
- `plugin sign` adds an ed25519 `SIGNATURE`. `plugin verify` prints `verified`, `unknown_key`,
  `unsigned` or `invalid`.

Build a code plugin with:

```
rustup target add wasm32-unknown-unknown
cargo build --release --target wasm32-unknown-unknown
```

Other Extism PDK languages work too: everything crossing the boundary is UTF-8 JSON.

Worked examples in the repository:

- `fixtures/packs/example-faith/` (`org.hearth.example.faith`): a content pack (course and
  calendar overlay).
- `plugins/reading-report/` (`org.hearth.example.reading-report`): a code plugin with a Progress
  report, a chart and a CSV export. Built and signed as `packs/plugins/reading-report.hpack`.
- `plugins/spaced-review/` (`org.hearth.example.spaced-review`): a code plugin that listens for
  `textbook.section_done` and drafts two short review assignments, 3 and 10 days later. Built and
  signed as `packs/plugins/spaced-review.hpack`.
- `plugins/probe-v1/`: Hearth's own test plugin, which calls every export and host function and
  misbehaves on purpose (endless loop, oversized output). Read it for edge cases, not as a model.

`plugins/README.md` explains how the examples are built. The plugin development kit is MIT: the
code examples and the test plugin in `plugins/` (`plugins/LICENSE`), the example content pack
`fixtures/packs/example-faith/` (its own `LICENSE`, the same text), and the starters that
`plugin new --kind content|code` writes (the Rust starter's `src/lib.rs` carries the MIT notice).
You can copy them into a plugin under any license, keeping the MIT notice with what you copy;
Hearth itself is AGPL-3.0-or-later.

## 3. Package layout

```
example.hpack (zip)
  manifest.json                 # required
  icon.svg                      # optional, ≤ 64 KB, no scripts
  content/                      # files named in manifest.provides
  plugin.wasm                   # code plugins only
  ui/                           # declarative view definitions (§9)
  SIGNATURE                     # added by `plugin sign`
```

Limits: 50 MB packed, 200 MB unpacked. Paths may not escape the package.

## 4. Manifest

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
  "provides": { "courses": "content/courses.json" },
  "code": {
    "module": "plugin.wasm",
    "exports": ["hearth_init", "on_event", "run_report", "run_action", "render_view"],
    "limits": { "memory_mb": 64, "timeout_ms": 2000, "max_output_kb": 1024 }
  },
  "capabilities": ["read:students", "read:reading", "ui:report", "storage"],
  "events": ["reading.session_logged", "week.started"],
  "ui": [{ "slot": "progress.report", "view": "ui/weekly-minutes.json", "title": "Reading minutes" }],
  "actions": [{ "id": "export_csv", "label": "Export reading minutes", "confirm": null }],
  "config_schema": { "type": "object", "properties": { "week_starts": { "enum": ["monday", "sunday"] } } },
  "mcp": { "expose_actions": false }
}
```

Rules:

- `id` is reverse-DNS in lower case and globally unique. `version` is SemVer. `api` is the Plugin
  API major version. This Hearth reads API `"1"` (and the older pre-v1 content-pack and
  code-plugin manifests from Hearth 0.2–0.5); any other `api` is refused. Unknown keys fail
  validation.
- `config_schema` is a JSON Schema object. Settings → Plugins draws it as a settings form with the
  same fields as the `form` UI block (§8): `string`, `number`, `integer` and `boolean` properties,
  and `enum` choices of strings or numbers, labelled by `title` and explained by `description`;
  other properties are not shown and keep their `default`. Saving checks the values against the
  whole schema on the server, then runs `hearth_init` again. Hearth keeps only the values that differ
  from a `default` (an empty text with no `default` counts as not set), so a new `default` in a
  later version still reaches households that saved. Settings cannot be saved while the kill switch
  is on. `hearth_init` gets each property's `default` with the guardian's saved values over them
  as `config` (at install, update, approval, enable, resume and each save). If it does not start
  with the new values, they are not saved. Give every property a default, so the plugin starts
  before a guardian changes anything.
- An action may declare `input_schema`, a JSON Schema whose `type` is `"object"` (at most 32 KB,
  no remote `$ref`), for its `params`. Hearth checks `params` against it before `run_action`, from a
  button, a form or an AI app alike, and refuses the run when they don't match. Without one, a
  button or form may pass any object and an AI app passes none (§11).
- `mcp.expose_actions` (it needs at least one action) offers the actions to connected AI apps once
  the guardian allows it (§11).
- Every `ui` view needs its slot's capability (`sidebar` needs `ui:sidebar`, and so on), and is a
  file under `ui/`. Views need `render_view`, except `progress.report`, which needs `run_report`.
  Actions need `run_action`, and events need `on_event`.
- Each event in `events` is also a permission (`events:<event>`) that the guardian approves.

## 5. Namespacing, ownership, updates and uninstall

- Everything a pack adds gets an id prefixed with the plugin id
  (`org.example.faith/course/catechism-6-12`), so two packs can never overwrite each other or the
  guardian's own data.
- **Disable** hides what the pack added; nothing is deleted.
- **Uninstall** removes the pack's definitions, its private storage and its waiting events. Data
  the guardian made from them (a course in use, assignments, grades) is kept and detached. The
  guardian sees a summary first and confirms.
- **Update** replaces the pack's definitions in place and refuses downgrades. If the new version
  asks for more permissions, it waits for the guardian, unless the guardian already ticked them on
  the install screen.

## 6. Content files

Every file is checked against a JSON Schema in `crates/hearth-core/schemas/plugin/v1/`.

| `provides` key | File | Shape |
|---|---|---|
| `courses` | `content/courses.json` | `{ "courses": [{ "key", "title", "subject", "compliance_subjects", "grade_band", "grading_scheme", "units": [{ "title", "lessons": [{ "title", "objectives", "est_minutes" }] }] }] }` |
| `templates` | `content/templates/*.json` | the assignment template format (PROJECT.md §B8) |
| `resources` | `content/resources.json` | `{ "resources": [{ "name", "url", "description", "cost", "grades", "subjects", "formats", "approaches", "license" }] }` |
| `studies` | `content/studies.json` | `{ "studies": [{ "title", "authors", "venue", "year", "evidence_label", "design", "categories", "summary", "url", "doi" }] }` |
| `calendar_overlay` | `content/overlay.ics` | RFC 5545 VEVENTs, no VALARM, no attendees; shown read-only, never as program dates |
| `compliance` | `content/compliance/` | the compliance pack format (PROJECT.md §8.12); treated as unverified unless the Hearth maintainers signed the package |
| `structure` | `content/structure/*.structure.json` | a textbook's structure only: chapters, sections, page ranges, problem numbers |
| `block_categories` | `content/categories.json` | `{ "categories": [{ "key", "label", "kind", "color_bg", "color_fg", "compliance_subjects" }] }` |
| `report_layouts` | `content/reports/*.json` | static UI documents (§9) |
| `ai_prompts` | `content/ai/*.md` | AI prompt templates (front matter checked against the schema); stored under the plugin's namespace and removed on uninstall. This Hearth's model gateway runs only its own built-in templates, so a pack's templates are not used yet |

Never put a book's text or problems in a package. Hearth stores structure and the guardian's
private answer key, not content.

## 7. Code plugins: the runtime

- A fresh sandbox per call. No WASI, files, sockets or environment; time comes from `hearth_now`.
- Limits come from `code.limits`, capped by Hearth: memory ≤ 128 MB (default 64), time ≤ 10 s
  (default 2 s), output ≤ 4 MB (default 1 MB). Going over stops the call and logs it.
- A plugin the guardian turned off or paused, or every plugin when the kill switch is on, does not
  run at all.
- Every host-function call is logged (function, permission, allowed or denied, bytes in and out),
  and the guardian can read the log in Settings → Plugins.

### Exports

| Export | Input | Output | Called when |
|---|---|---|---|
| `hearth_init` | `{ "api": "1", "plugin_id", "config" }` | `{ "ok": true }` | install, enable, config change |
| `on_event` | `{ "event", "id", "at", "payload" }` | `{ "ok": true, "drafts"?: [...] }` | a subscribed event fires (§8) |
| `run_report` | `{ "report", "params" }` | a UI document (§9) | someone opens a `progress.report` view |
| `run_action` | `{ "action", "params" }` | `{ "ok", "message"?, "drafts"?, "download"? }` | someone runs an action |
| `render_view` | `{ "view", "params" }` | a UI document (§9) | someone opens any other view |

`params` carries `student_id` for a `student_tab` view (and may for a report). An action started from
a view also gets that view's params.

`download` is `{ "filename", "content_type", "text" }` or `{ "filename", "content_type", "base64" }`.
The type must be one of `text/csv`, `text/plain`, `text/markdown`, `application/json`,
`application/pdf` or `text/calendar`.

`drafts` (from `on_event` or `run_action`) is a list of `{ "entity", "op", "data" }`, checked the
same way as `hearth_draft`. A draft without its permission is dropped.

### Host functions (namespace `extism:host/user`)

Each takes and returns a JSON string.

| Function | Permission | Input → output |
|---|---|---|
| `hearth_query` | `read:<entity>` | `{ "entity", "filter"?, "fields"?, "limit"? }` → `{ "rows": [...] }` |
| `hearth_draft` | `draft:<entity>` | `{ "entity", "op": "create" \| "update", "data" }` → `{ "draft_id" }` |
| `hearth_kv_get` / `hearth_kv_set` / `hearth_kv_delete` | `storage` | `{ "key" }` / `{ "key", "value" }` → `{ "value" }` / `{ "ok" }` / `{ "ok", "deleted" }`; 10 MB per plugin, keys ≤ 256 characters |
| `hearth_http` | `net:<host>` | `{ "method", "url", "headers"?, "body"? }` → `{ "status", "headers", "body" }`; https only, the exact host (a full domain name: `net:localhost` fails validation), no redirects, 5 MB each way, 10 s |
| `hearth_ai_complete` | `ai:complete` | `{ "prompt_template" \| "messages", "schema"?, "data_class" }` → `{ "output" }`, routed by Hearth's model gateway under the guardian's AI settings |
| `hearth_log` | none | `{ "level": "debug" \| "info" \| "warn" \| "error", "message" }` → `{ "ok" }` |
| `hearth_now` | none | `{}` → `{ "utc", "household_tz", "local_date" }` (`local_date` is the household's own date) |

A call without its permission fails the whole export with "capability denied", and the denial is
logged.

**Asking a model.** `hearth_ai_complete` takes either `{ "prompt_template": "<feature>", "input": {…} }`
(a Hearth prompt template marked `plugins: true`) or `{ "messages": [{ "role": "user" | "assistant",
"content": "…" }] }` (text only, at most 64 KB, no system message). None of the templates that ship
with this Hearth is marked `plugins: true`, and a pack's own `ai_prompts` are not loaded (§6), so in
practice use `messages`. It also takes an optional JSON `schema` (the answer is checked and
repaired once; if it still doesn't match, the call fails) and a required `data_class`:

- `D0`: no household data;
- `D1`: planning data;
- `D2`: student work.

`D3` (sensitive notes) is refused, and the refusal is in the guardian's AI log ("Refused: a plugin
asked to send sensitive notes"). The class is raised to what your grants let you see:
`read:submissions`, `read:grades`, `read:progress`, `read:portfolio`, `read:reading` or
`read:assignments`, or any `events:assignment.*`, `events:reading.*` or `events:progress.*`, makes
every request D2; any other `read:` or `events:` grant makes it D1. The answer comes back as
`{ "output" }`, at most 2,048 tokens.

The guardian controls each plugin's AI separately: a plugin granted `ai:complete` gets its own row
under Settings → AI → Features → "Plugins that can use AI", off until they turn it on, with its own
model and cloud choice. The request then goes through Hearth's model gateway like any of Hearth's
own features:

- the data-class policy decides which models may be used (local first; a cloud model only where
  the guardian allowed it for this plugin);
- names, and the words the guardian listed as private, are replaced before anything is sent;
- every call is in the AI log;
- a plugin's request never runs as a student, and plugins never trigger a model probe.

Real names come back in the answer only if you hold `read:students`; otherwise they stay as
"Student A". A model call counts against your time limit (2 s by default, at most 10 s), so keep
prompts short, and do not expect a slow local model to answer within it. A draft you propose after
an answer records where the answer came from (provider, model, time) and shows it in the inbox.

Plugins have no way to reach Hearth's own AI features: they cannot run a built-in feature (feedback,
report comments, the weekly digest and so on), create an "AI draft", or reach the student helpers
(hint tutor, writing coach, word help, practice quiz, dictation) or their conversations. No `read:`
entity covers helper conversations.

**Reading data.** Each `read:` entity is a fixed, household-scoped view with camelCase fields.
`fields` picks some of them (default: all). `filter` maps a field to a value (equal), to `null` (is
empty), or to `{ "gte", "lte", "in" }`. `limit` defaults to 100, at most 1000.

| Entity | Fields |
|---|---|
| `students` | id, displayName, gradeLabel, color, archived |
| `schedule` | id, title, categoryId, startAt, durationMin, rrule, timezone, lessonId, assignmentId, status, notes, source, sourcePackId |
| `courses` | id, title, subjectId, gradeBand, gradingScheme, textbookId, sourcePackId |
| `assignments` | id, courseId, studentId, lessonId, title, answerMode, gradingMode, category, pointsPossible, dueDate, status, createdAt |
| `submissions` | id, assignmentId, studentId, textBody, status, submittedAt |
| `grades` | id, assignmentId, studentId, score, maxScore, masteryLevel, complete, feedback, gradedAt, courseId |
| `reading` | id (session), entryId, studentId, bookTitle, onDate, minutes, pages, chapters, entryStatus, startedOn, finishedOn |
| `textbooks` | id, bookId, title, studentId, courseId, status, startedOn, finishedOn, paceUnitsPerWeek |
| `compliance` | id, requirementId, title, studentId, dueOn, status, completedAt |
| `portfolio` | id, studentId, termId, subjectId, onDate, sourceType, sourceId, caption |

No permission ever reaches answer keys, other households, community data, credentials, settings
or another plugin's storage.

**Proposing changes.** `hearth_draft` accepts `schedule`, `assignments`, `lessons`, `portfolio` and
`messages`. `data` is the payload of Hearth's normal command for that change (for example
`assignment.create`'s `{ courseId, studentId, title, dueDate, ... }`); an update names `data.id`.
When the guardian accepts, Hearth runs that normal command with the same checks as a hand edit.
A message draft is never sent by Hearth; the guardian sends it. Drafts wait in Settings → AI →
Drafts inbox with a "Plugin draft" chip. Grades, submissions, students and
settings cannot be drafted.

### Permissions

`read:students`, `read:schedule`, `read:courses`, `read:assignments`, `read:submissions`,
`read:grades`, `read:reading`, `read:textbooks`, `read:progress`, `read:compliance`, `read:portfolio`,
`draft:schedule`, `draft:assignments`, `draft:lessons`, `draft:portfolio`, `draft:messages`,
`storage`, `net:<host>`, `ai:complete`,
`ui:sidebar`, `ui:today_card`, `ui:report`, `ui:student_tab`, `ui:assignment_template`,
`events:<event>`.

The install screen shows each in plain words and lets the guardian untick any of them. The four
that read children's work (`read:submissions`, `read:grades`, `read:progress`, `read:portfolio`)
are highlighted. Ask only for what the plugin needs.

`read:progress` reads the household's Progress flags in words (`id`, `studentId`, `rule`, `metric`,
`subject`, `title`, `detail`, `ruleText`, `fromDate`, `toDate`, `status`, `raisedAt`). Like
`read:compliance`, it is guardian-only. A plugin granted `read:progress`, `read:compliance`,
`events:progress.flag_raised` or `events:compliance.task_due` is run and shown only for guardians,
never for co-teachers.

## 8. Events

| Event | Payload |
|---|---|
| `assignment.created` | `assignment_id`, `student_id`, `course_id`, `due` |
| `assignment.submitted` | `assignment_id`, `student_id`, `submitted_at` |
| `assignment.graded` | `assignment_id`, `student_id`, `score`, `max` |
| `block.status_changed` | `block_id`, `occurrence`, `old`, `new` |
| `reading.session_logged` | `entry_id`, `student_id`, `minutes`, `pages`, `chapters` |
| `reading.finished` | `entry_id`, `student_id`, `days` |
| `textbook.section_done` | `textbook_id`, `node_id`, `student_id` |
| `progress.flag_raised` | `flag_id`, `student_id`, `rule` |
| `week.started` | `week` (ISO, like `2026-W46`), `household_tz` |
| `term.started` / `term.ended` | `term_id` |
| `compliance.task_due` | `task_id`, `due` |

Delivery is asynchronous, at least once, and in order for each plugin. Use the event `id` to
ignore repeats. A failed delivery is retried, and the events behind it wait. After 5 failures in a
row the plugin is paused, and the guardian sees a notice on Today until they resume it.

## 9. Views (declarative UI)

Plugins never send HTML or JavaScript. A view is a JSON document that Hearth draws with its own
components, so it matches the app, stays accessible and cannot run scripts:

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

Blocks: `text`, `stat` (`label`, `value`, `note`?), `table` (`columns`, `rows`, `caption`?),
`chart` (`kind`: `bar` | `line` | `dot`, `x`, `series`, `title`?), `list` (`items`, `ordered`?),
`form` (`schema` with `properties`, `required`, `enum`, number bounds; submits to `action`),
`button` (`label`, `action`, `params`?), `link` (`label`, `href`: a Hearth route like `/reading`,
or an `https` URL that opens only after the guardian confirms leaving Hearth) and `divider`. Text
is always plain text. A document with an unknown block type is refused whole, and so is an action
name that is not lower-case `a-z0-9_`.

Slots: `sidebar` (a page of its own), `today_card` (a card on Today), `progress.report` (under
"More reports" at the bottom of the Progress page, for the student on screen), `student_tab` (a
section on one child's Portfolio page, which adults see; it gets `params.student_id`) and
`assignment_template` (content only). Only adults see plugin
views. There are no student-facing slots, and plugins cannot show anything to students.

Buttons and forms run the plugin's declared actions. An action with `confirm` text asks first.
The result shows as a message, says how many drafts are waiting, or saves the returned file.
If the action declares an `input_schema`, the params a button or form sends must match it (an
empty text field is `""`, an empty number or choice `null`).

What a `form` draws and submits: `boolean`, `string`, `number` and `integer` properties, and
`enum` choices whose entries are all strings or numbers, with a text `title` and `description`.
Any other property (an object, an array, an untyped one, an `enum` of other values, a `title`
that is not text) is not shown and is not submitted. The action's `params` hold every field shown:
a checkbox as `true` or `false`, text as a string (`""` when empty), a number as a number, and an
`enum` choice as the entry's own JSON value (a numeric choice stays a number). An empty number
field or an empty choice is `null`. (Earlier builds sent an empty choice as `""`, a numeric choice
as a string, and drew other properties as text fields.)

## 10. Signing, install and trust

- Sign packages with an ed25519 publisher key (`plugin keygen`, `plugin sign`). The signature
  covers every other file in the package.
- The install screen shows the publisher and whether Hearth knows the key. "Verified" means the
  Hearth maintainers' key or a key the server operator trusts in configuration. A valid signature
  from an unknown key shows as "a key this Hearth doesn't know", and the name is not confirmed. An
  unsigned package installs only after the guardian accepts a warning. A package whose signature
  does not match never installs.
- Compliance rules from a plugin stay unverified unless the maintainers signed the package.
- The maintainers' key in this repository (`packs/keys/maintainers.pub`) is still a development key.
  The bundled packages are signed with it until the maintainers' key ceremony replaces it.
- Settings → Plugins has a kill switch for all code plugins, a pause for each one, each plugin's
  settings form (from `config_schema`), an **Allow in AI apps** switch for plugins that expose
  their actions (§11), and the host-call log.

## 11. MCP

Hearth runs an MCP server for AI apps the guardian connects (Settings → AI → Connected apps).

- A plugin cannot reach the MCP server, a connected app or an app's token. Its only way into Hearth
  is the host functions above.
- With `"mcp": { "expose_actions": true }`, each action can become the MCP tool
  `plugin_<id>_<action>` (for example `plugin_org.example.reading-report_export_csv`). It is off
  until the guardian turns on **Allow in AI apps** on the plugin in Settings → Plugins, and only
  while the plugin is enabled, not paused and the kill switch is off. An update that adds actions
  turns the switch off again. Tool names are at most 128 characters, so a very long id can't be
  allowed.
- The tool needs draft access (`hearth:draft`); read-only apps can't run it, and admin is never
  needed. Its input schema is the action's `input_schema`; an action without one takes no
  arguments. Arguments that don't match are refused before `run_action`.
- A run an AI app started only reads and proposes: `hearth_draft` and returned `drafts` work and
  wait in the guardian's Drafts inbox marked as from that app via your plugin ("From *app* via
  *plugin*"), while `hearth_kv_set`, `hearth_kv_delete` and `hearth_http` are denied
  (`capability denied: storage from an AI app`, `… network requests from an AI app`), which
  fails the run. The app gets back only the drafts' ids; your `message` and `download` stay in
  Hearth. A run that fails keeps none of its drafts, and the app is told only "*plugin* could not do
  that. Nothing was drafted." (or the denial above): your error text stays in Hearth's audit. So an
  exposed action that drafts and then writes storage always fails from an AI app. Write actions you
  expose so that they only read and make drafts.

## 12. Checklist before you publish

- `plugin validate` passes, and `plugin test` runs every view and action cleanly on the demo household.
- You ask for the fewest permissions, and your description says plainly what you read and send.
- Every change goes through `hearth_draft`; nothing assumes a draft was accepted.
- Charts and numbers are computed in your code from the data you read, not made up. A model's
  answer may word them; it never produces them.
- If you use `ai:complete`, the plugin still works when the guardian leaves its AI switch off (the
  default), and `data_class` is honest.
- No book text, problems or answer keys in the package.
- The package is signed, and `plugin verify` says so.
