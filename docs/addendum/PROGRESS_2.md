# PROGRESS 2 (addendum)

Update after every step: tick the box, add the commit hash. At each phase gate, answer IDEA.md questions 1–10 and IDEA_ADDENDUM.md questions 11–15.

**Current step:** none — BUILD_PLAN_2 complete, v0.8.0 tagged

## Final summary (S362)

BUILD_PLAN_2 is complete: S233–S362, every step ticked with its commit. `CHECK_E2E=1 scripts/check.sh` passes at the release commit `f91f0c5`: 104 web test files (515 tests), 16 Playwright specs, all Rust tests.

**What was built in the addendum (v0.5.0 → v0.8.0)**
- **v0.6.0 (Phases 20–21):**
  - **Progress analytics.** The Progress page has charts A1–D1, each computed in code with "What am I looking at?", the numbers as a table and CSV. Ten early-warning flags show their evidence and rule, with dismiss and snooze. Each child can have their own progress page, and charts can go in the portfolio.
  - **Plugin API v1.** One signed `.hpack` format, an install screen listing every permission, sandboxed code plugins that only propose drafts, a kill switch and call log, and a developer kit.
- **v0.7.0 (Phases 22–24):**
  - **AI gateway.** Local or cloud providers with per-feature switches and per-feature cloud permission by data class (D0–D3). Names are pseudonymized, budgets apply, and every call is logged.
  - **Drafts inbox.** Nothing an AI feature writes changes anything until a guardian accepts it.
  - **The guardian AI features of AI_INTEGRATION §5** across progress, planning, materials, grading help and documents, plus Ask Hearth and `hearth-cli ai eval`.
  - **MCP server.** Connected AI apps get read, draft or admin scopes, 90-day tokens and revocation. They act as the guardian and can only read summaries and create drafts.
  - **Rubric editor.**
- **v0.8.0 (Phases 25–26):**
  - **Speech.** Speech-to-text and text-to-speech run locally (whisper.cpp and Kokoro adapters, a fake engine in tests). Narration transcription and voice activity logging produce drafts.
  - **Student AI helpers, per child and local only.** A hint tutor with an answer-leak checker, a writing coach that never rewrites, word help, a practice quiz scored in code, and dictation (younger layout too). Daily limits, a hint cap and no help during assessments.
  - **Transparency.** A guardian transcript viewer and the "assisted" flag in Progress.
  - **Accessibility.** Read-aloud anywhere, an easier display, translate view and voice typing.
  - **Safety and fit.** A student authorization sweep and an E2E at tablet size.
  - **Docs.** User guide, plugin developer guide, feed operations and PRIVACY_NOTES.md.
  - **Mockup fixes** for Progress, My progress and AI settings.
  - **Final drift fixes.** The library link check is now opt-in, adding blocks offers Undo everywhere, C2 means leave out mastery levels, plus the student UI fixes.

**What is in DEFERRED.md** (about 90 rows, each built behind configuration with a mock or fixture). Grouped:
- **Owner and accounts:** project license, trademark search, code signing and notarization, app-store accounts, Google/Microsoft OAuth registrations, static hosting and a domain for feeds.
- **Keys and custody:** the feed signing key ceremony and key custody, the maintainers' plugin signing key, a KMS for hosted AI keys, a real OS keychain check.
- **Hosting and infrastructure:** Docker image build, the PostgreSQL repository layer, a Matrix homeserver, the discovery service, hosted per-household packs and calendars, an OAuth 2.1 server for hosted MCP, encryption at rest.
- **Legal and privacy:** hosted mode legal review, hosted parental consent for AI, and the review of PRIVACY_NOTES.md and the consent flows.
- **Content needing educators:** assessment packs, calibrated item banks, verifying compliance packs beyond Texas.
- **Real-model quality** for every AI feature and student helper (prompts, wording, accuracy), AI evals against real models, and re-recording adapter fixtures.
- **Speech binaries and models:** whisper-cli and Kokoro/sherpa-onnx bundling, model fingerprints, transcription quality for children's voices.
- **Device testing:** Safari/iPad recording decode, word mode and dictation on real tablets, mobile builds.
- **Smaller product gaps:** a plugin settings screen, plugin actions as MCP tools, history of deleted blocks, local AI provider Edit, C2 mastery labeling, a bundled dyslexia font, human-translated interface languages, a content-safety list for word help, D3 detection in free text, masking names inside photos, HEIC conversion, overnight term comments, stale catch-up drafts, an AI price list, the MCP conformance suite.

**Release tags:** v0.1.0 (`e7e876e`), v0.2.0 (`ef509eb`), v0.3.0 (`1adea22`), v0.4.0 (`06dd56a`), v0.5.0 (`2a06d69`), v0.6.0 (`cf0acfb`), v0.7.0 (`a58e8bd`), v0.8.0 (`f91f0c5`, S362).

## Starting point (S233)

v0.5.0 = `2a06d69` (S232 done in docs/PROGRESS.md). Addendum docs committed in `1753d25`. At `1753d25`, `CHECK_E2E=1 scripts/check.sh` passes: 214 Rust tests, 153 component tests, 14 Playwright specs.

## Plugin inventory (S234)

Made by two independent readers (content packs; code plugins) plus a completeness critic, all read-only, against `PLUGIN_API.md`. Verdicts: **keep** (already conforms), **change** (adapt in place), **replace** (rewrite). Counts: replace 26, change 86, keep 21.

Decisions taken from the inventory:
- Plugin API v1 has no `assessment` content kind, and unknown keys must fail. Assessment packs (R9, v0.3) therefore stay on the pre-v1 manifest, which Hearth keeps reading as the previous API major. The v1 schema stays exactly as specified. (Noticed: propose an `assessments` kind for v1.1.)
- Pack calendar overlays are written as editable blocks with `source='program'`. That mixes them with program-feed dates (CLAUDE.md: program dates come only from the signed feed). S240 tags them with `source_pack_id`; S241 shows them as a read-only overlay, never as program dates.
- The v0.5 installer can overwrite built-in rows: a pack template with a built-in key, or a compliance pack with a built-in jurisdiction id. S240 namespacing fixes this.
- Disable currently deletes and re-inserts rows, which changes their ids. S241 hides rows instead (§4).

| Verdict | Kind | Item | Location | Why (spec section) |
|---|---|---|---|---|
| replace | type | plugins::Manifest | crates/hearth-core/src/plugins/mod.rs:25 | PLUGIN_API §3. v1 needs api ("1", plus the previous major), name instead of title, kind content|code, authors, description, provides as an object map from key to path (this replaces both `provides[]` and `files{}`), plus code, capabilities, events, ui, actions, config_schema and mcp. Unknown keys must fail, so add deny_unknown_fields and validate against schemas/plugin/v1/manifest.schema.json (S237). version must be … |
| change | type | plugins::PROVIDES constant | crates/hearth-core/src/plugins/mod.rs:20 | PLUGIN_API §3/§5 keys are courses, templates, resources, studies, calendar_overlay (underscore, not hyphen), compliance, structure, block_categories, report_layouts and ai_prompts. Three keys are missing (block_categories, report_layouts, ai_prompts). `assessment` is not in v1, and because unknown keys fail it would be rejected, which breaks demo-math. Either log a v1 extension key in DECISIONS (closest to the … |
| change | type | plugins::Installed | crates/hearth-core/src/plugins/mod.rs:42 | PLUGIN_API §4. Ownership must come from source_pack_id on each row, not from a created_courses side list, because the side list is lost on update (see install). The record needs signature/publisher status (§10) and approved capabilities (§4 update re-approval). community.sharePack (crates/hearth-api/src/commands/community.rs:286) also deserializes this type, so keep the blob field or migrate it. |
| change | type | plugins::PackView | crates/hearth-core/src/plugins/mod.rs:51 | PLUGIN_API §10 and §3. The install and list screens must show the publisher (authors), whether the signing key is known or the pack is unsigned, description, capabilities in plain words, and kind. provides becomes the keys of the v1 provides object. title becomes name. |
| replace | file | plugins::open (package reader) | crates/hearth-core/src/plugins/mod.rs:75 | PLUGIN_API §2 and §10, plus BUILD_PLAN_2 S239. Needed: the §2 layout (manifest.json, optional icon.svg ≤ 64 KB with no scripts, content/, plugin.wasm, ui/, SIGNATURE), a 50 MB package cap, per-entry path-traversal checks on every zip name (backslashes and absolute paths included, not just manifest paths), directory-valued provides (templates/, compliance/, structure/, reports/, ai/), refusal of plugin.wasm or code … |
| replace | file | plugins::apply | crates/hearth-core/src/plugins/mod.rs:148 | PLUGIN_API §4 and §5. Every definition must get a namespaced id (<plugin id>/<kind>/<key>, e.g. org.example.faith/course/catechism-6-12) and carry source_pack_id. Each file must be read in its v1 schema shape, not the legacy loader formats (see the per-kind items). Courses ignore key, subject, compliance_subjects and grade_band, and lesson objectives are hard-coded to None, contrary to the §5 courses.json schema. … |
| replace | file | plugins::retract / set_enabled (disable) | crates/hearth-core/src/plugins/mod.rs:269 and :321 | PLUGIN_API §4 says disable hides pack-provided definitions and deletes nothing. Queries must filter on the pack's enabled flag, as assessment already does (engine.rs:158), instead of deleting and re-inserting. Re-applying also regenerates template ids (new_id()) and overlay block ids, so anything that references them breaks. |
| replace | file | plugins::install (also the update path) | crates/hearth-core/src/plugins/mod.rs:295 | PLUGIN_API §4 Update: a new version must replace the pack's definitions in place. Today an update creates duplicate courses, because the old created_courses list is dropped and the old courses are orphaned, and there is no version comparison (downgrades go through). If an update adds capabilities, the guardian must approve again before it activates. PLUGIN_API §10: unsigned packages must require a guardian override … |
| replace | file | plugins::uninstall | crates/hearth-core/src/plugins/mod.rs:344 | PLUGIN_API §4 Uninstall. Remove only pack-provided definitions. User data created from them (a course the guardian is using, enrollments, lessons the guardian edited, assignments, grades) must be kept and detached (source_pack_id = NULL). Today enrollments are deleted, and course 'use' only counts assignments. Uninstall also needs a summary step (a preview command) and a confirm step. It never removes the compliance … |
| replace | file | plugins::overlay_events + calendar overlay handling | crates/hearth-core/src/plugins/mod.rs:135 and :222 | PLUGIN_API §5 overlay.ics says RFC 5545 VEVENTs are shown as a read-only calendar overlay, with no VALARM and no attendees. The current blocks are ordinary editable household rows that reuse source='program', which belongs to the signed program feed (CLAUDE.md hard rule on program dates). They drop DTEND and all-day events, and nothing rejects VALARM or ATTENDEE. Store overlay events as pack-owned definitions with … |
| change | file | plugins::list / view | crates/hearth-core/src/plugins/mod.rs:370-398 | PLUGIN_API §1 and §10. One list must cover content and code packages, since a single .hpack can carry both. It must expose signature, publisher and capabilities. It must stop depending on the legacy kind string. |
| keep | file | plugins::build (zip writer) | crates/hearth-core/src/plugins/mod.rs:400 | PLUGIN_API §2 says the package is a zip, and this helper is layout-neutral. Callers must start emitting the v1 layout (content/…, SIGNATURE) through the §11 `plugin pack` and `plugin sign` path. A binary-entry variant will be needed for plugin.wasm and icon.svg. |
| replace | test | plugins tests::install_disable_enable_uninstall (+ fixture()) | crates/hearth-core/src/plugins/mod.rs:451 | PLUGIN_API §4. Disable must hide rather than delete (these assertions encode the opposite). Uninstall must keep and detach used data, and the test should prove user data survives (S241). The fixture must move to the v1 manifest and content/ layout with namespaced ids. |
| change | test | plugins tests::bad_packs_are_refused | crates/hearth-core/src/plugins/mod.rs:486 | PLUGIN_API §3, §2 and §10. The rejection cases are worth keeping, but the kind=code rejection must go (code is valid). Add cases for an unknown manifest key, a bad SemVer, a missing api or an unsupported major, ../ zip entries (S239 Check), an oversize icon, a script in icon.svg, a tampered SIGNATURE, and unsigned without override. |
| change | test | example_pack::example_faith_pack | crates/hearth-core/src/plugins/mod.rs:573 | PLUGIN_API §12.1 and BUILD_PLAN_2 S254. The id becomes org.hearth.example.faith, the manifest becomes v1, and assertions move from schedule_block rows to overlay definitions and namespaced course ids. The rebuild must also pack and sign in the v1 layout. |
| change | test | example_pack::demo_assessment_pack | crates/hearth-core/src/plugins/mod.rs:519 | PLUGIN_API §4. Hide-on-disable and keep-and-detach-on-uninstall already behave as §4 requires. The pack still needs a v1 manifest and a decision on the non-v1 `assessment` provides key (§3 unknown keys fail). |
| change | command | pack.list | crates/hearth-api/src/commands/pack.rs:55 | PLUGIN_API §10. It must return the v1 fields (publisher, signature status, capabilities, kind) and cover packages that carry code. The name can stay. |
| change | command | pack.install | crates/hearth-api/src/commands/pack.rs:56 | PLUGIN_API §10. It needs an inspect/preview step, either a new command such as pack.inspect or a two-phase install, that returns the manifest, publisher, key status and plain-words capabilities for the install screen (S251). It also needs an explicit allowUnsigned guardian override, and for updates, capability re-approval (§4). |
| change | command | pack.setEnabled | crates/hearth-api/src/commands/pack.rs:57 | PLUGIN_API §4 Disable. The command shape is fine, but the core semantics must become hide-not-delete. Re-enabling after an update that added capabilities must be blocked until approved. |
| change | command | pack.uninstall | crates/hearth-api/src/commands/pack.rs:58 | PLUGIN_API §4 Uninstall says the guardian sees a summary and confirms. Add a summary command (e.g. pack.uninstallSummary: definitions to remove, user data to keep and detach) and require a confirm token or flag here. |
| keep | test | matrix / registry / isolation entries for pack.* | crates/hearth-api/src/matrix.rs:255-258; crates/hearth-api/src/registry.rs:138-144; crates/hearth-api/src/isolation.rs:201 | PLUGIN_API §4 says two packs must never overwrite another household's data, and these entries keep catalog writes away from hosted households (DEFERRED: per-household packs). New commands (inspect, uninstallSummary) must be added to the matrix and to HOSTED_OPERATOR_ONLY. |
| change | command | community.sharePack | crates/hearth-api/src/commands/community.rs:277 (registered :413) | PLUGIN_API §10. A shared pack must go through the same install screen (publisher, signature status, capabilities) and the unsigned override, not a one-click pack.install. It depends on plugins::Installed.blob, so keep that field. It should also not share packages that contain code without that same review. |
| change | table | pack table (migration 0008_integrations, sqlite + postgres) | crates/hearth-core/migrations/0008_integrations.sql:14; crates/hearth-core/migrations-postgres/0008_integrations.sql:15 | PLUGIN_API §4 and §10. It needs columns, or a new migration, for signature status, publisher key, approved capabilities, pending-capability approval for updates and the api version. The overloaded `kind` column mixes catalogs and plugins and should be separated (e.g. a source column). Do not edit 0008; add migration 0021+. Update fixtures/schema.snapshot.sql. export/scope.rs lists pack as SHARED, so any new … |
| change | table | assignment_template.source_pack_id (and UNIQUE key) | crates/hearth-core/migrations/0006_books.sql:28-29; crates/hearth-core/src/templates/mod.rs:98 | PLUGIN_API §4 says two packs can never overwrite each other or user data. Because `key` is globally UNIQUE and upsert overwrites on conflict, a pack template keyed 'aops-section' silently replaces the built-in one and takes ownership via source_pack_id; on disable it is then deleted. Pack template keys must be namespaced (<plugin id>/template/<key>), and inserts must refuse to clobber built-in or other-pack rows. §5 … |
| change | file | templates::upsert / parse / list (built-in templates packs/templates/*.json) | crates/hearth-core/src/templates/mod.rs:61-136; packs/templates/ | PLUGIN_API §5 and §4. The parse/validate format already matches 'templates/*.json — the assignment template format in PROJECT.md §B8', so the parser stays. list() and get() must hide templates from disabled packs (join on pack.enabled), and upsert must stop overwriting across owners. The built-in template files in packs/templates/ are fine as-is. |
| change | file | library::parse_resources / load_resources (+ packs/resources/core.json) | crates/hearth-core/src/library/mod.rs:61-115 | PLUGIN_API §5 resources.json is { resources: [{ name, url, description, cost, grades, subjects, formats, approaches, license }] }, with no header, no per-item id and `formats` instead of `tags`. Add a v1 reader that derives a stable namespaced id (<plugin id>/resource/<slug>). The enabled-join for hiding already fits §4 Disable. The built-in core.json can stay on the internal format. |
| change | file | library::research::parse / load (+ packs/research/core.json) | crates/hearth-core/src/library/research.rs:13-110 | PLUGIN_API §5 studies.json is { studies: [{ title, authors, venue, year, evidence_label, design, categories, summary, url, doi }] }. evidence_label is one of five snake_case values (peer_reviewed_journal, peer_reviewed_conference, government_report, working_paper, advocacy_organization), so the current enum is missing two values and uses display strings. Map the codes to labels in the UI. A v1 reader must derive … |
| change | table | resource / study tables (pack_id) | crates/hearth-core/migrations/0008_integrations.sql:7-13 | PLUGIN_API §4. pack_id already gives ownership, but for plugin rows it points at a synthetic '#resources' sub-pack instead of the plugin id. Point it at the plugin id (source_pack_id semantics) and namespace the ids. Migrate existing '#resources' and '#research' rows in S240. |
| change | file | compliance::packs::parse / upsert as used by plugins | crates/hearth-core/src/compliance/packs.rs:68-190; plugins/mod.rs:183-188 | PLUGIN_API §5 compliance/ and §4. A plugin pack declaring jurisdiction US-TX would overwrite the shipped verified Texas pack and flip it to unverified, which breaks both 'never overwrite' and the CLAUDE.md compliance rule. Plugin jurisdictions need namespaced ids and source_pack_id, must never upsert over built-ins, and must be removed on uninstall and hidden on disable (today neither happens). §5 also allows … |
| change | table | jurisdiction / requirement tables | crates/hearth-core/migrations/0007_compliance.sql:5-10 | PLUGIN_API §4 says rows created from pack definitions carry source_pack_id. Add it (new migration) so plugin compliance can be hidden or removed without touching built-in packs. |
| change | file | books::pack::to_hpack | crates/hearth-core/src/books/pack.rs:159 | PLUGIN_API §3, §2, §5 and §10. It must emit a v1 manifest (api, name, kind content, provides.structure = content/structure/) and put the file at content/structure/<slug>.structure.json. The pack is unsigned, so the install path must treat it as unsigned (override and warning) or the export flow must offer signing. The structure validation (no book text, no answer keys) already meets the §5 no-content rule. |
| change | file | books::pack::from_hpack | crates/hearth-core/src/books/pack.rs:186 | PLUGIN_API §2 and §3. It should reuse the v1 package reader (path checks, size caps, signature) and read provides.structure (a directory of *.structure.json), choosing one or listing many. It must keep accepting legacy structure .hpack files that households already exported. |
| keep | file | books::pack::validate / find_forbidden / import / export | crates/hearth-core/src/books/pack.rs:22-156 | PLUGIN_API §5 structure/*.structure.json says the PROJECT §B8 structure format and the no-content rule apply, which this enforces. The S238 JSON Schema should mirror these rules. The only change belongs to the plugins side: an installed structure pack must be selectable for import rather than validated and dropped. |
| change | table | textbook.structure_pack_id | crates/hearth-core/migrations/0006_books.sql:20; books/pack.rs:109 | PLUGIN_API §4 says rows created from pack definitions carry source_pack_id. This column is misnamed and holds review status. Add a real source pack reference (the plugin id and namespaced structure id) and move review status to its own column in a migration. Update web StructurePage, which reads structurePackId 'review:*'. |
| change | command | structure.importPack / structure.exportPack | crates/hearth-api/src/commands/books.rs:277-320 (registered :349-350) | PLUGIN_API §2, §3 and §10. These follow the from_hpack and to_hpack changes (v1 layout, signature status shown before importing someone else's file). The command names and shapes can stay. |
| keep | table | assessment.source_pack_id + engine::install / remove_from_source / list | crates/hearth-core/migrations/0015_assessments.sql:6; crates/hearth-core/src/assessment/engine.rs:70-160 | PLUGIN_API §4 (source_pack_id, hide on disable, keep and detach on uninstall) is already met. Only the assessment id should be namespaced with the plugin id, and the non-v1 `assessment` provides key needs a decision (§3). |
| change | table | course / unit / lesson (pack-created courses) | crates/hearth-core/migrations/0003_courses.sql:3-14 | PLUGIN_API §4 and §5. Add course.source_pack_id and a namespaced definition key (<plugin id>/course/<key>) in a new migration, and populate subject, grade_band, compliance_subjects and lesson objectives from courses.json. Migrate created_courses from existing pack rows (S240 Check: migration test on a v0.5 fixture DB). |
| replace | table | schedule_block rows from overlays (external_event_id 'pack:<id>:<uid>', source='program') | crates/hearth-core/migrations/0004_schedule.sql:6-14; plugins/mod.rs:204-221 | PLUGIN_API §5 overlay.ics requires a read-only overlay. Move overlay events to a pack-owned overlay table with source_pack_id, rendered by the calendar but never editable or scheduled. Migrate or delete the existing 'pack:%' blocks, and stop using source='program', which means signed program-feed dates. |
| replace | file | Plugin JSON Schemas directory | crates/hearth-core/schemas/plugin/v1/ (missing; only schemas/assessment-pack.schema.json exists) | PLUGIN_API §5 says every content file is validated against a JSON Schema shipped in crates/hearth-core/schemas/plugin/v1/. The manifest, courses, templates, resources, studies, overlay rules, compliance, structure, categories, reports and ai schemas are all new (S237/S238). Reuse the jsonschema setup from ADR-035. |
| change | ui | PluginsPage | web/src/features/plugins/PluginsPage.tsx | PLUGIN_API §10 and §4. Install must open an install screen first, showing the publisher, whether the key is known or unsigned (with an override and warning), and capabilities in plain words with student-data ones highlighted (S251). Uninstall must show the summary of definitions removed and user data kept, then confirm. Updates that add capabilities need a re-approve state. Chips must use v1 provides keys: … |
| change | test | PluginsPage.test.tsx | web/src/features/plugins/PluginsPage.test.tsx | PLUGIN_API §10 and §4. The test must assert the install-screen step (publisher, signature, capabilities), the unsigned warning and override, and the uninstall summary and confirm. The fixture id becomes org.hearth.example.faith with v1 provides keys. |
| change | file | web i18n plugins.* strings | web/src/i18n/en.json:909-928 | PLUGIN_API §5 and §10. Add labels for block_categories, report_layouts and ai_prompts, plus install-screen, signature and uninstall-summary strings. The body text says packs are 'data only: nothing in a pack runs', which is no longer true when a package carries code (§1). 'Compliance (hidden draft)' must allow for maintainer-signed packs (§5). |
| change | ui | CommunityPage shared-pack install | web/src/features/community/CommunityPage.tsx:120-140, 228 (+ CommunityPage.test.tsx:45-97) | PLUGIN_API §10. Installing a shared pack must go through the same install screen (publisher, signature status, capabilities) as a file install. Update the test to match. |
| change | ui | StructurePage share/import .hpack | web/src/features/books/StructurePage.tsx:224-281 (+ StructurePage.test.tsx:50-70) | PLUGIN_API §4 and §2. It must follow the structure_pack_id split (review status moves to its own field) and the v1 .hpack layout. The UI flow can stay. |
| change | fixture | fixtures/packs/example-faith/ (manifest.json, courses.json, overlay.ics, README.md) + example-faith.hpack | fixtures/packs/example-faith/; fixtures/packs/example-faith.hpack | PLUGIN_API §12.1 and §2/§3/§5 (BUILD_PLAN_2 S254). The id becomes org.hearth.example.faith, the manifest becomes v1 (api, name, kind content, authors, description, a provides object), and files move to content/courses.json and content/overlay.ics. Courses gain key, subject, grade_band and compliance_subjects, and lessons gain objectives. Rebuild and sign with SIGNATURE. The overlay content (no VALARM, no attendees) … |
| change | fixture | packs/assessments/demo-math/ (manifest.json, assessment/*.yaml, README.md) + demo-math.hpack | packs/assessments/demo-math/; packs/assessments/demo-math.hpack | PLUGIN_API §3 and §2. The manifest must be v1 with the assessment folder under content/. The `assessment` provides key is not in the v1 list, and since unknown keys fail it would be rejected. Decide on an extension key logged in DECISIONS, or record the conflict, before S237. Rebuild and sign. The YAML content and its schema (ADR-035) can stay. |
| change | test | e2e/assessment.spec.ts pack install | e2e/assessment.spec.ts:12-13 | PLUGIN_API §10. Once installs need a signature or an unsigned override, this call must pass the override or use a signed fixture. Use the rebuilt v1 package. |
| change | test | books::pack test shared_hpack_round_trip_keeps_review_status_and_never_answers | crates/hearth-core/src/books/pack.rs:226 | PLUGIN_API §5 and §10. The no-content and no-answer-key assertions should stay. The install leg must move to the v1 manifest and layout and handle unsigned status. The structure_pack_id assertion changes with the column split. |
| keep | command | hearth-cli pack new-state (compliance scaffolding) | crates/hearth-cli/src/main.rs:31-98; crates/hearth-cli/src/packs.rs | PLUGIN_API §11. `hearth-cli plugin new|validate|test|pack|sign` is a separate new subcommand (S253), and this compliance tool does not conflict with it. The .hpack writer used by plugin pack and plugin sign should become the shared one, replacing plugins::build plus to_hpack. |
| replace | file | ADR-033 (content packs applied and retracted) | docs/DECISIONS.md:176-179 | PLUGIN_API §4 (disable hides, uninstall keeps and detaches, update re-approval) and §10 (maintainer-signed compliance) contradict it. Write a superseding ADR when S240-S242 land. |
| keep | file | Hosted-mode per-household packs (DEFERRED) | docs/DEFERRED.md:18; crates/hearth-core/src/export/scope.rs:5-15 | PLUGIN_API §4 forbids touching another household's data, and blocking pack writes from hosted households is consistent with that. Any new tables (overlay events, plugin compliance with source_pack_id, signature keys) must get export/scope.rs rules, because the scope test fails otherwise. Courses with source_pack_id stay household-scoped. |
| change | file | hearth-codeplugins crate (placement) | crates/hearth-codeplugins/Cargo.toml; crates/hearth-codeplugins/src/lib.rs:1-13 | §6 puts the runtime at `hearth-core::plugins::host`, and §1 says one .hpack can carry content and code together. Keep the Extism dependency set, but merge the crate with the pack installer (hearth-core/src/plugins/mod.rs) behind one installer/manifest. Either move the host to hearth_core::plugins::host or re-export it there and record the deviation in a new ADR. The module docs (lines 1-13) describe the old … |
| replace | type | Manifest | crates/hearth-codeplugins/src/lib.rs:38-54 | §3 requires a different field set: api, id, name (not title), version (SemVer), kind="code" (not "code-plugin"), min_hearth, authors, license, description, provides, code{module, exports, limits{memory_mb, timeout_ms, max_output_kb}}, capabilities, events, ui[{slot, view}], actions[{id, label, confirm}], config_schema, mcp{expose_actions}. `wasm` becomes code.module and `reports` becomes ui slots. Keep … |
| replace | type | ReportDecl | crates/hearth-codeplugins/src/lib.rs:32-36 | §3/§8: reports are now `ui` entries ({slot: "progress.report", view}) rendered through the `run_report` export, and buttons are `actions`. Replace with UiSlotDecl and ActionDecl types. |
| replace | type | Report (plugin output) | crates/hearth-codeplugins/src/lib.rs:88-94 | §6/§8: run_report and render_view return a UI document {ui:"1", title, blocks[]} with block types text, stat, table, chart(bar|line|dot), list, form, button, link and divider. Unknown block types are rejected. A table becomes one block type. |
| change | type | CapabilityView | crates/hearth-codeplugins/src/lib.rs:56-62 | §6 says capabilities that read student work (read:submissions, read:grades, read:progress, read:portfolio) are shown in plain words and highlighted (S251). Add a `sensitive`/`studentData` flag. Keep the plain-words idea. |
| change | type | Inspected | crates/hearth-codeplugins/src/lib.rs:64-74 | §10 (install screen): add publisher, whether the key is known, and signature status (signed, unsigned or tampered). From §3/§7, add the requested events, ui slots, actions, kind (content, code or both) and the provides summary. Use `name` in place of `title`. |
| change | type | PluginView | crates/hearth-codeplugins/src/lib.rs:76-86 | Add per-plugin paused state with a reason (§7 auto-pause after 5 failed deliveries, §10 per-plugin switch), the global kill-switch state, events, ui slots, actions, publisher/signature and config. Drop `reports` in favour of slots. |
| replace | type | READ_ENTITIES / WRITE_ENTITIES / valid_capability | crates/hearth-codeplugins/src/lib.rs:28-29,100-114 | §6 vocabulary: read:{students, schedule, courses, assignments, submissions, grades, reading, textbooks, progress, compliance, portfolio}; draft:{schedule, assignments, lessons, portfolio, messages}; storage; net:<host>; ai:complete; ui:{sidebar, today_card, report, student_tab, assignment_template}; events:<event>. `write:notes` must go entirely (plugins never write directly), and `report` becomes `ui:report`. … |
| change | type | describe() | crates/hearth-codeplugins/src/lib.rs:116-129 | Keep the approach. Extend it to the full §6 vocabulary with student-data wording ("can see your children's grades") and add events:<event>, storage and ai:complete. The net: wording should say host, not domain (§6 net:<host>). |
| replace | type | MAX_PACKAGE (8 MB) and open() | crates/hearth-codeplugins/src/lib.rs:30,135-175 | §2: one `.hpack` layout (manifest.json, icon.svg ≤64 KB with no scripts, content/, plugin.wasm, ui/, SIGNATURE) shared with content packs (S239: 50 MB, reject traversal in every entry). Validate against the v1 schema (§3: SemVer version, supported `api` major). Verify the ed25519 SIGNATURE over all other files and require a guardian override when it is unsigned (§10). The \0asm check and module path check are worth … |
| change | type | inspect() | crates/hearth-codeplugins/src/lib.rs:177-189 | Same role, but it must go through the unified .hpack reader and return the §10 publisher and signature fields plus the §7 events. |
| change | type | Row and row() (DB access) | crates/hearth-codeplugins/src/lib.rs:191-232 | Follows the table changes (limits, paused, failure count, signature, config, source_pack_id/namespacing per §4). view() filters reports on `report`, which becomes `ui:report` plus a slot filter. |
| change | type | install() | crates/hearth-codeplugins/src/lib.rs:234-273 | Keep the partial approval, compile-at-install and audit row. §4 update: a new version with added capabilities must be re-approved before it activates, so it cannot blindly delete and insert. §10: refuse unsigned packages without an override. §6: call hearth_init({api, plugin_id, config}) on install. Content in the same .hpack must be applied with namespaced ids. Bug: code_plugin's PK is `id` alone, so a second … |
| keep | type | list() | crates/hearth-codeplugins/src/lib.rs:275-282 | Adult-only matches §8 (no student-facing slots; students cannot see plugins). Only the returned PluginView shape changes. |
| change | type | set_enabled() | crates/hearth-codeplugins/src/lib.rs:284-294 | §10 per-plugin pause plus a separate global kill switch (S252). §4 disable hides pack-provided definitions. §6 calls hearth_init on enable. The toggle should also be audited and should clear the §7 auto-pause. |
| change | type | uninstall() | crates/hearth-codeplugins/src/lib.rs:296-305 | §4: removes pack-provided definitions and keeps and detaches user data. The guardian sees a summary and confirms first. Also clear the plugin's kv storage and event queue, and handle its pending drafts. |
| change | type | RunOptions | crates/hearth-codeplugins/src/lib.rs:307-320 | §6: the timeout comes from manifest code.limits.timeout_ms capped at 10 s, not a host-wide constant. `today` is replaced by the hearth_now host function with a fake clock (§11 `plugin test`). Keep the injectable http client for tests. |
| replace | type | run_report() | crates/hearth-codeplugins/src/lib.rs:322-367 | §6 exports: `run_report` takes {report, params} and returns a §8 UI document, opened from the progress.report slot (needs ui:report). Add a run_action dispatcher ({action, params} → {ok, message?, drafts?, download?}), plus render_view, on_event and hearth_init. Output is capped by max_output_kb ≤4 MB, not a row count. A paused plugin or the kill switch must block every call. |
| change | type | build() | crates/hearth-codeplugins/src/lib.rs:369-379 | It must write the §2 .hpack layout (plugin.wasm, ui/, content/, icon) so it can back `hearth-cli plugin pack` (§11, S253). Signing comes from `plugin sign`. |
| change | type | HostCtx and require/require_host | crates/hearth-codeplugins/src/host.rs:13-47 | §10: add the plugin id and an audit sink so every host call (plugin, function, capability, time, size) is logged, and S244 wants denials logged too. Add the kv quota (10 MB) and the household tz for hearth_now. §6 net:<host> means only the listed hosts, so subdomain matching should be reconsidered and tightened to match the spec. |
| change | type | host::manifest() | crates/hearth-codeplugins/src/host.rs:49-52 | §6: memory comes from limits.memory_mb capped at 128 MB, and the timeout from timeout_ms capped at 10 s. 'WASI disabled except clocks': with_wasi(false) also removes clocks. Either enable clocks only or document that hearth_now replaces them (ADR). |
| keep | type | host::denied() | crates/hearth-codeplugins/src/host.rs:54-60 | Matches the S244 Check ('missing capability → denied'). It only needs to also write the denial into the §10 host-call audit log. |
| change | type | host::compile() | crates/hearth-codeplugins/src/host.rs:62-73 | Link the §6 host set (hearth_query, hearth_draft, hearth_kv_get/set/delete, hearth_http, hearth_ai_complete, hearth_log, hearth_now). Also check that the declared code.exports exist in the module. |
| replace | type | host fn hearth_read + read() | crates/hearth-codeplugins/src/host.rs:75-81,115-156 | §6 hearth_query takes {entity, filter, fields, limit} and returns {rows:[...]}, gated by read:<entity>, over the full entity list (schedule, submissions, grades, textbooks, progress, compliance, portfolio). It must never return answer keys or community data. The household-scoped SQL can be reused. |
| replace | type | host fn hearth_write + write() | crates/hearth-codeplugins/src/host.rs:83-90,158-171 | §6 'Plugins never write directly': replace with hearth_draft ({entity, op: create|update, data} → {draft_id}), gated by draft:<entity>, landing in the shared Drafts inbox (S245, ai_draft with source=plugin). This direct write currently breaks the hard rule that AI and plug-ins never finalize anything. |
| change | type | host fn hearth_http_get | crates/hearth-codeplugins/src/host.rs:92-113 | §6 hearth_http takes {method, url, headers, body} and returns {status, headers, body}: HTTPS only (the http-to-localhost exception goes against the spec and needs a test-only injection instead), listed hosts only, 5 MB cap. |
| change | type | host::call() | crates/hearth-codeplugins/src/host.rs:173-188 | Per-call instance and no WASI already match §6. Add the max_output_kb (≤4 MB) check on the result, an audit/log entry when a limit aborts the call ('Exceeding a limit aborts the call and logs it'), the new host fns, and missing-export handling for optional exports (on_event, render_view). |
| change | type | Missing host functions: hearth_kv_*, hearth_log, hearth_now, hearth_ai_complete | crates/hearth-codeplugins/src/host.rs (absent) | §6 table: kv get/set/delete (storage, plugin-private, 10 MB), hearth_log (no capability), hearth_now ({utc, household_tz}). hearth_ai_complete is deferred to Phase 22 per S246. Add them to host.rs. |
| change | type | Missing events delivery (on_event) | crates/hearth-codeplugins (absent) | §7: deliver the 12 listed events asynchronously, at least once, in order per plugin, with an idempotency id. Pause after 5 consecutive failures and notify the guardian. Requires manifest `events` plus the events:<event> capability. New code next to the host (S247). |
| change | command | codeplugin.inspect | crates/hearth-api/src/commands/codeplugin.rs:25-28,85 | Should accept .hpack and return the §10 publisher and signature status plus the §7 events. It is likely to merge with pack.inspect/pack.install into one installer, because §1 says one .hpack carries both kinds. |
| change | command | codeplugin.install | crates/hearth-api/src/commands/codeplugin.rs:30-38,86 | Keep the consent record. Add an unsigned-override flag (§10) and the update re-approval flow (§4). Apply bundled content. |
| keep | command | codeplugin.list | crates/hearth-api/src/commands/codeplugin.rs:40-43,87 | The role is correct (no student access per §8). Only the payload shape changes with PluginView. |
| change | command | codeplugin.setEnabled | crates/hearth-api/src/commands/codeplugin.rs:45-56,88 | §10 per-plugin pause/resume semantics (it clears the §7 auto-pause). A separate global kill-switch command is missing (S252). |
| change | command | codeplugin.uninstall | crates/hearth-api/src/commands/codeplugin.rs:58-68,89 | §4 needs an uninstall summary that the guardian confirms (two-step or preview command), with user data kept and detached. |
| replace | command | codeplugin.runReport | crates/hearth-api/src/commands/codeplugin.rs:70-82,90 | §6/§8: run_report({report, params}) returns a UI document for the progress.report slot. Add commands for run_action (§6, S250), render_view (sidebar, today_card and student_tab slots, S249), the host-call audit log listing (§10) and the global kill switch (§10). Plugin config (config_schema) needs a setter that triggers hearth_init. |
| change | test | permission matrix entries for codeplugin.* | crates/hearth-api/src/matrix.rs:249-254 | Must follow any command renames/merges and gain rows for the new action, view, kill-switch and audit commands. Students must stay denied for everything (§8). |
| change | table | migration 0017_code_plugins.sql (code_plugin) | crates/hearth-core/migrations/0017_code_plugins.sql; crates/hearth-core/migrations-postgres/0017_code_plugins.sql; … | Leave 0017 as it is (it is applied) and add a new migration (the postgres version comes from translate). The PK should be (household_id, id) for hosted mode. Add a paused flag/reason and a consecutive-failure count (§7), signature/publisher (§10), config_json (§3 config_schema) and pending-approval capabilities (§4 update). New tables: plugin kv storage (§6, 10 MB quota), a host-call audit log (§10), an event … |
| change | ui | CodePlugins card (list, toggle, run, uninstall) | web/src/features/plugins/CodePlugins.tsx:117-208; mounted in web/src/features/plugins/PluginsPage.tsx:75 | Accept .hpack (§2), so it probably merges with the pack install control. Add the global kill switch and per-plugin pause/paused-reason (§10, S252, in Settings → Plugins). Replace report Run buttons with slot-rendered views and actions (§8, S249-S250). Add an uninstall summary and confirm (§4). |
| change | ui | ApproveDialog | web/src/features/plugins/CodePlugins.tsx:38-88 | Keep the partial-approval checkboxes. Per §10/S251, add the publisher, known/unknown key, signature status (with an unsigned override warning), student-data capabilities highlighted (§6), and the requested events (§7). Add a re-approval mode for updates that add capabilities (§4). |
| replace | ui | ReportTable | web/src/features/plugins/CodePlugins.tsx:90-115 | §8 / S248: a declarative UI-document renderer with the shared UI kit for text, stat, table, chart(bar|line|dot), list, form, button, link (https with confirmation) and divider, rejecting unknown block types. The table can become the `table` block component. |
| change | file | codeplugins.* i18n strings and plugins.css | web/src/i18n/en.json:1075-1090; web/src/features/plugins/plugins.css:1-11 | Add the §10 publisher/signature/override, kill-switch, pause and student-data wording, and the §4 uninstall summary. Drop `run` once reports move to slots. |
| change | test | CodePlugins.test.tsx | web/src/features/plugins/CodePlugins.test.tsx:11-81 | Keep test 1 (the partial grant) and extend it for the S251 fields: publisher, signature, highlighted student-data caps, events. Test 2 must move to a UI document rendered by the S248 renderer and slots. Add kill-switch/pause tests (S252). Mocks use the old capability names (`report`) and must use ui:report etc. |
| change | test | e2e/codeplugin.spec.ts | e2e/codeplugin.spec.ts:7-23 | Switch to the §12 reading-report .hpack, the S251 install screen (signature/publisher), and a progress.report slot rendered as a UI document (table/chart blocks). The labels 'Install code plugin' and 'Run …' will change. |
| change | test | capability_names_and_package_checks | crates/hearth-codeplugins/src/tests.rs:30-52 | Rewrite against the §6 vocabulary (draft:*, ui:*, storage, events:*, never-grantable list) and the v1 manifest/schema rules of §3 (unknown keys, bad id or SemVer). Package checks move to the .hpack reader tests (S239, traversal). |
| change | test | a_plugin_without_a_capability_is_denied | crates/hearth-codeplugins/src/tests.rs:54-102 | Keep the structure. Swap in hearth_query/hearth_draft: the 'note' path must become a draft that lands in the inbox and never a direct note row (§6). Also assert the denial is logged in the host-call audit (§10, S244 Check). |
| change | test | network_only_to_granted_domains | crates/hearth-codeplugins/src/tests.rs:104-144 | §6 hearth_http is HTTPS only with method/headers/body and a 5 MB cap. The test depends on the http-to-localhost exception, so it needs a local TLS server or an injected transport. Keep the no-live-network approach (S246 Check). |
| change | test | runaway_plugins_time_out | crates/hearth-codeplugins/src/tests.rs:146-162 | The S243 Check is the same idea, but the timeout must come from manifest limits.timeout_ms capped at 10 s, not RunOptions. Add memory and output-size limit cases and a check that the abort is logged (§6), plus the kill switch (§10). |
| replace | test | reading_minutes_example_plugin | crates/hearth-codeplugins/src/tests.rs:164-238 | §12 example 2 replaces S226's example with org.hearth.example.reading-report, which returns a UI document for progress.report (S255). The seeded-household totals assertions can carry over. |
| change | test | test helpers probe()/package()/blobs()/opts() | crates/hearth-codeplugins/src/tests.rs:5-28 | Emit a §3 v1 manifest (kind code, code.module/limits/exports, ui, actions) in .hpack layout. |
| change | file | plugins/probe (test plugin source) | plugins/probe/src/lib.rs; plugins/probe/Cargo.toml | Keep the one-probe-per-host-function idea and the spin loop. Re-export as the §6 exports (run_report/run_action/on_event/hearth_init) and import the §6 host fns (hearth_query, hearth_draft, kv, hearth_http, log, now). Add probes for memory and output limits and a recording on_event for S247. |
| replace | file | plugins/reading-minutes (example plugin source) | plugins/reading-minutes/src/lib.rs; plugins/reading-minutes/Cargo.toml; plugins/reading-minutes/manifest.json | §12 example 2: org.hearth.example.reading-report, a weekly reading-minutes progress.report built as a UI document (stat/chart/table plus an export_csv action) with a v1 manifest. The date math in lib.rs can be reused. Use hearth_now in place of input.today. |
| change | fixture | fixtures/plugins/probe.wasm | fixtures/plugins/probe.wasm | Rebuild after the probe moves to the §6 imports and exports. The committed-fixture approach (no wasm target in CI) stays. |
| replace | fixture | fixtures/plugins/reading-minutes.wasm | fixtures/plugins/reading-minutes.wasm | Superseded by the §12 reading-report module (and a spaced-review module for §12 example 3). |
| replace | fixture | plugins/reading-minutes.hplugin | plugins/reading-minutes.hplugin | §2/§10/§12: ship org.hearth.example.reading-report as a signed .hpack. |
| replace | file | plugins/README.md | plugins/README.md | It documents an API that §3/§6 supersede. Rewrite for the v1 manifest, exports, host functions, capability vocabulary, events, UI documents and the §11 developer CLI. The wasm32 build notes can stay. |
| change | file | ADR-040 (WASM code plugins on Extism) | docs/DECISIONS.md:211-214 | Extism, per-call instances and committed fixtures still hold. Memory, timeout, host fns, capabilities and the direct write:notes path are superseded by §6, so add a new ADR that supersedes ADR-040 and mark it superseded rather than rewriting history. |
| keep | file | privacy/consent and blob-retention hooks | crates/hearth-core/src/privacy.rs:33,144; crates/hearth-api/src/commands/codeplugin.rs:34-36 | Matches §10's approval of capabilities and the privacy rules. Only adjust the blob query if the table or column moves when merged with packs. |
| change | file | Docs mentioning .hplugin / old capabilities | README.md:31; docs/RELEASE_NOTES.md:21 | Update for .hpack (§2) and the §6 rule that plugins propose drafts and never add notes directly, when the Phase 20 release notes are written. |

Critic additions and corrections:

| Verdict | Kind | Item | Location | Why (spec section) |
|---|---|---|---|---|
| change | type | plugins::manifest (v1 Manifest, Author, Kind, Limits, Code, UiContribution, Action, Mcp, validate, slot_capability, semver) | crates/hearth-core/src/plugins/manifest.rs (written for S237–S239) | PLUGIN_API §3. This is the replacement for the legacy plugins::Manifest, but it is not committed and it is ahead of the current step (PROGRESS_2 says S234), so it must be committed under S237. Fixes needed: (1) Author.email and UiContribution.title are keys §3 does not define. §3 says unknown keys fail, so drop them or record the extension in an ADR. (2) The schema's capability pattern `events:[a-z_]+\.[a-z_]+` … |
| keep | test | plugins::manifest tests (the_spec_example_is_valid, unknown_keys_fail, bad_ids_and_versions_fail, paths_capabilities_and_cross_field_rules) | crates/hearth-core/src/plugins/manifest.rs:196-295 (written for S237–S239) | These meet the S237 Check (§3: unknown keys, bad ids and versions fail). Add a case for an events:<unknown> capability once the pattern is tightened. |
| change | file | plugins::content (KINDS, against, check_overlay, prompt_front_matter, validate_file, wanted_in_dir) | crates/hearth-core/src/plugins/content.rs (written for S237–S239) | PLUGIN_API §5. (1) It says every file is validated against a JSON Schema shipped in schemas/plugin/v1/, but compliance/ and structure/ have no schema and use Rust parsers only. Add schemas or record the exception in an ADR. (2) KINDS has no `assessment`, so demo-math (provides assessment) can no longer be represented. The extension-key decision is still open. (3) report_layouts reuse the static UI-document schema … |
| change | file | Plugin JSON Schemas directory | crates/hearth-core/schemas/plugin/v1/: manifest, courses, template, resources, studies, categories, ui, ai-prompt .schema.json (written for … | Correction: the directory is not missing. Eight schemas exist in the working tree, uncommitted. Remaining against PLUGIN_API §5: there are no compliance or structure schemas. resources and studies add an optional `key` that §5 does not list; it is a reasonable source for stable namespaced ids (§4), but log it as an ADR. courses.schema requires grading_scheme, while §5 shows it but does not say it is required. … |
| keep | test | plugins::content tests (courses, templates_including_every_built_in, resources_and_studies, overlay, compliance_and_structure, categories_reports_and_prompts) | crates/hearth-core/src/plugins/content.rs:117-198 (written for S237–S239) | Meets the S238 Check (PLUGIN_API §5: one valid and one invalid fixture per schema). Extend it if compliance and structure schemas are added. |
| change | table | assessment.source_pack_id + engine::install / remove_from_source / list | crates/hearth-core/src/assessment/engine.rs:69-160 | Correction: this is change, not keep. PLUGIN_API §4 says two packs can never overwrite each other. install() looks up an existing row by the assessment's own pack.id and overwrites it ON CONFLICT, so a second plugin shipping the same assessment id silently takes over the first plugin's (or a standalone) assessment and rewrites its source_pack_id. The id must be namespaced (<plugin id>/assessment/<id>) and … |
| change | file | assessment::pack::load / MANIFEST (assessment pack inside an .hpack) | crates/hearth-core/src/assessment/pack.rs:11-17,240-290 | PLUGIN_API §2 and §3. In v1 the files live under content/ and are reached only through a provides key, but §3/§5 have no assessment key and content.rs KINDS omits it. Record the extension key or the conflict in DECISIONS, then have the v1 reader pass the provides directory prefix-stripped to load(). The format and validator (ADR-035) can stay. |
| change | test | matrix / registry / isolation entries for pack.* and codeplugin.* | crates/hearth-api/src/registry.rs:138-152 (HOSTED_OPERATOR_ONLY); crates/hearth-api/src/matrix.rs:249-258; … | Correction: this is change, not keep. PLUGIN_API §1 says one .hpack can carry content and code, so the installer becomes one path, but the hosted policy is split today: pack.* is operator-only while codeplugin.install is open to every hosted household and collides on code_plugin's id-only PK. Unify the policy for the merged installer, add rows for the new commands (inspect, uninstallSummary, runAction, renderView, … |
| change | file | Today 'coming up' and block source rules that treat pack overlay dates as program-feed dates | crates/hearth-core/src/today.rs:243-255; crates/hearth-core/src/scheduler/blocks.rs:151; web/src/i18n/en.json:795 (source_program = … | PLUGIN_API §5 says overlay.ics is a read-only overlay, and CLAUDE.md says program dates come only from the signed feed. Plugin overlay dates are currently shown to the guardian as signed program-feed dates. When overlays move to their own pack-owned table, give them a distinct source and label (e.g. 'plugin: <name>') in Today, Week and the i18n strings, and never 'program'. |
| change | table | block_category table + categories module + CategoriesSettings | crates/hearth-core/migrations/0004_schedule.sql:1; crates/hearth-core/src/categories/; web/src/features/settings/CategoriesSettings.tsx | PLUGIN_API §5 categories.json (block_categories) and §4. Pack categories need a namespaced key (<plugin id>/category/<key>) and source_pack_id (new migration), hiding on disable, and keep-and-detach on uninstall, because schedule_block and rhythm_block reference category_id. The settings list must label or lock pack-provided categories. |
| keep | file | programs::verify (ed25519 verify + testkey) as the basis for package signatures | crates/hearth-core/src/programs/verify.rs:45-118; crates/hearth-core/Cargo.toml:17 (ed25519-dalek 3.0.0) | PLUGIN_API §10 needs ed25519 SIGNATURE verification. Reuse the dependency and the testkey pattern (tests sign fixtures and never use real keys) for `hearth-cli plugin sign/verify` and the installer (S242), rather than adding a second crypto stack. Log the reuse in an ADR. |
| change | file | Hearth maintainers' plugin signing key (absent) | (none; compare feeds/public.key and DEFERRED.md:9) | PLUGIN_API §5 compliance/ says plugin compliance packs stay unverified and hidden unless the Hearth maintainers' key signed them, and §10 says the install screen shows whether the key is known. Ship a development maintainer key and a known-publisher key list behind config, and log the key ceremony in DEFERRED.md as was done for the feed key. |
| change | table | audit::record / audit_log | crates/hearth-core/src/audit.rs:12-40; fixtures/schema.snapshot.sql:48 | PLUGIN_API §10 requires an audit log of every host-function call (plugin, function, capability, time, size). The general audit_log has no columns for these and would be flooded per call, so add a dedicated plugin host-call table (with an export/scope.rs rule) or extend this one deliberately. Also audit enable, pause and the kill switch. |
| keep | table | settings::get/set + setting table (kill-switch storage) | crates/hearth-core/src/settings.rs:10-30; crates/hearth-core/src/export/scope.rs:52 (setting scope rule: instr(key, household_id)) | A suitable place for the §10 global kill switch. On a hosted install a truly global switch is operator-only; a per-household switch must put the household id in the key so the scope rule picks it up. |
| change | ui | SettingsPage (no Plugins section) | web/src/features/settings/SettingsPage.tsx; web/src/app/routes.tsx:55 | PLUGIN_API §10 and BUILD_PLAN_2 S252 put the global kill switch and per-plugin pause in Settings → Plugins. That section does not exist and must be added, with tests. |
| keep | ui | /plugins route and nav link | web/src/app/routes.tsx:20,58; web/src/app/GuardianShell.tsx:21; web/src/app/GuardianShell.test.tsx:21,52 | The UI_SPEC guardian shell nav order includes Plugins, and the addendum mockups keep it. PLUGIN_API §8 slots (sidebar pages for plugins) will add plugin routes beside it. |
| change | test | routes.test.tsx (the /plugins case was removed in S207) | web/src/app/routes.test.tsx:11-14 | PLUGIN_API §8 sidebar slot (S249) adds plugin pages under routes. Restore a /plugins case and add one for a plugin sidebar page so routing stays covered. |
| keep | test | e2e a11y sweep of /plugins | e2e/a11y.spec.ts:87 | PLUGIN_API §8 says plugin views must stay accessible. Extend it to the install screen, the uninstall summary and a rendered UI-document page. |
| change | file | Workspace and crate wiring for code plugins | Cargo.toml (exclude = ["plugins"], member crates/hearth-codeplugins); crates/hearth-api/Cargo.toml:13 | PLUGIN_API §6 names hearth-core::plugins::host. If the host moves into hearth-core, the Extism/wasmtime dependency moves with it and should be feature-gated so mobile and other targets of hearth-core are not forced to build it. If it stays a separate crate, record the deviation in an ADR. Keep excluding plugins/ so wasm32 plugin sources stay outside the workspace. |
| keep | file | hearth-core `testkit` feature (testutil, scheduler::testkit) | crates/hearth-core/Cargo.toml (features.testkit); crates/hearth-core/src/lib.rs:41-43; crates/hearth-core/src/scheduler/mod.rs:12-14 | PLUGIN_API §11 `plugin test` runs exports against the fixture household with a fake clock. This feature is the natural source for that fixture. |
| keep | file | .gitattributes binary entries | .gitattributes (*.hpack, *.wasm, *.hplugin binary) | PLUGIN_API §2 uses .hpack and plugin.wasm. Drop *.hplugin once the reading-minutes .hplugin is replaced by a .hpack. |
| keep | file | Plugin PDK lockfiles | plugins/probe/Cargo.lock; plugins/reading-minutes/Cargo.lock | PLUGIN_API §11: the Rust extism-pdk template comes first. Reuse the same pinned PDK version in the `plugin new --kind code` template and the new example plugins. |
| keep | ui | tag-chip style and fileToBase64 helper used by the plugins page | web/src/styles/ui.css:562-568; web/src/lib/download.ts (fileToBase64) | Layout-neutral helpers. PLUGIN_API §8 says plugin UI uses Hearth's own shared kit, so the S248 renderer should reuse them. |
| keep | file | PROJECT.md §8.13 and §B8 plugin descriptions | docs/PROJECT.md:373-381 (and §B8 manifest) | Leave the original spec as written. PLUGIN_API §6 (plugins never write directly; net:<host>) and §3 supersede it, so record the supersession in the new ADR that replaces ADR-033/ADR-040 instead of editing PROJECT.md. |

## Deferred review (S235)

I re-read all 19 items in `docs/DEFERRED.md` against BUILD_PLAN_2.

**Blocking this plan: none.** Each one either already has a mock, fixture or config switch, or BUILD_PLAN_2 itself plans a mock for it.

| DEFERRED item | Effect on this plan |
|---|---|
| Project license | None. Plugin manifests carry their own `license`. |
| Code signing / notarization | None (installers stay unsigned). Separate from plugin package signing (S242), which uses ed25519 keys Hearth controls. |
| Feed signing key ceremony, feed hosting, key custody | None. S242 reuses the ed25519 code and the test-key pattern. A **maintainers' plugin signing key** joins this ceremony: plugin compliance packs (§5) are trusted only when signed by it, so until the ceremony they stay hidden. S242 will log this as a new deferral. |
| Encryption at rest (SQLCipher) | Not blocking. S291 stores AI provider keys in the OS keychain on desktop and encrypts them at rest on servers, without SQLCipher. Partly addressed for secrets only. |
| Google/Microsoft OAuth registrations | None. |
| Docker image build | None. New server routes (`/mcp`) ship in the same image. |
| PostgreSQL repository layer | Not blocking. New migrations are translated by the existing sync test. Repository code stays SQLite. |
| Matrix homeserver, discovery hosting | None. MCP and AI never touch community data (PLUGIN_API §6 "never grantable"). |
| Hosted mode: per-household content packs and calendar accounts | **Partly resolved by S240–S241.** Every pack row gets `source_pack_id` and a namespaced key, so packs can no longer overwrite built-ins or each other. Installing packs on a hosted Hearth stays operator-only. |
| Legal and privacy review for hosted mode | **Extended by S360.** Cloud AI processing of student data needs separate COPPA consent in hosted mode (AI_INTEGRATION §6). S360 adds this to the legal review item. |
| Calibrated item banks | None. |
| Mobile builds | None. Student AI features are web and tablet only (S352). |
| Educator-authored assessment content | None. Assessment packs keep the pre-v1 manifest (see the inventory decisions). |
| Verifying compliance packs beyond Texas | None. Plugin compliance packs stay unverified and hidden (§5). Compliance Q&A (S341) answers only from installed packs. |
| Trademark search, app-store accounts | None. |

New deferrals this plan will need (logged when their steps run): the maintainers' plugin signing key (S242); real AI provider API keys and local model downloads, for evals and tests (S288–S292, S344); the OAuth 2.1 authorization server for hosted MCP (S311); whisper.cpp and Kokoro binaries and models (S346–S347); the legal review of AI data flows (S360).

## Steps


### Phase 19 — Handoff check

- [x] S233 · Confirm the starting point — ccbb533
- [x] S234 · Inventory existing plugin code — 9c4364b
- [x] S235 · Deferred review — 8a3dcb9
- [x] S236 · Phase gate 19 — 707272d

### Phase 20 — Plugin API v1

- [x] S237 · Manifest schema — a141208
- [x] S238 · Content file schemas — 02da323
- [x] S239 · Package reader — e35a002
- [x] S240 · Namespacing — 4c0effe
- [x] S241 · Disable, uninstall, update semantics — 78d2f6d
- [x] S242 · Signing — db5ecc4
- [x] S243 · Host runtime limits — a10df24
- [x] S244 · Host functions: query and draft — 6105093
- [x] S245 · Drafts inbox (shared) — d0160fa
- [x] S246 · Host functions: storage, http, log, now — e51e9ab
- [x] S247 · Events bus — 837a775
- [x] S248 · Declarative UI renderer — a1b2206
- [x] S249 · UI slots — 4d4ccbd
- [x] S250 · Actions — 90d31bf
- [x] S251 · Install screen — b55becf
- [x] S252 · Audit log and kill switch — dc8190b
- [x] S253 · Developer CLI — fe49c63
- [x] S254 · Example: faith pack to v1 — 7051e7f
- [x] S255 · Example: reading report — 70811d7
- [x] S256 · Example: spaced review — 9b6cf9c
- [x] S257 · Plugin docs for developers — bd8bebf
- [x] S258 · Phase gate 20 — 328d39e

### Phase 21 — Progress analytics

- [x] S259 · Event capture: assignments — ac9e7a2
- [x] S260 · Event capture: active time — d467b21
- [x] S261 · Event capture: first-try correctness — e4f6497
- [x] S262 · Event capture: sections and blocks — 5d804fb
- [x] S263 · Analytics module skeleton — 12f7b4e
- [x] S264 · Robust statistics helpers — 9fd74ed
- [x] S265 · Metrics A1–A3 (reading) — 5c9bc37
- [x] S266 · Metrics B1–B3 (textbooks) — 99ff76b
- [x] S267 · Metrics C1–C3 (grades) — 350f043
- [x] S268 · Metrics D1–D2 and E1 — 7e32c18
- [x] S269 · Flag rules — 1360247
- [x] S270 · Flag lifecycle — 85f9949
- [x] S271 · Progress commands — b3c9573
- [x] S272 · Chart library choice — 1cf46cb
- [x] S273 · Progress page shell — cd6ceaa
- [x] S274 · Flag cards — b6918e7
- [x] S275 · Reading charts — 9491751
- [x] S276 · Textbook charts — 79518fe
- [x] S277 · Grade charts — 59ad4b5
- [x] S278 · Habits chart — 101690a
- [x] S279 · Exports — 2b5d071
- [x] S280 · Student progress view — e353af5
- [x] S281 · Today integration — d598a85
- [x] S282 · Plugin slot — 0ed7cd3
- [x] S283 · Seed data for demo — e20cbc9
- [x] S284 · Analytics end-to-end — 2f50562
- [x] S285 · Phase gate 21 and v0.6.0 — cf0acfb

### Phase 22 — Model gateway

- [x] S286 · AI tables — b0f6acb
- [x] S287 · Provider trait — d12ff01
- [x] S288 · Mock provider — 75cda8c
- [x] S289 · OpenAI-compatible adapter — a2d40cb
- [x] S290 · Anthropic adapter — e663914
- [x] S291 · Secrets — 7927af7
- [x] S292 · Capability probe — 3aca0a0
- [x] S293 · Data classes and policy — 62559f2
- [x] S294 · Pseudonymization — 83c7224
- [x] S295 · Router — 0e288e2
- [x] S296 · Validation and repair — e00b709
- [x] S297 · Prompt templates — dd9eb60
- [x] S298 · Cache, budget, log — af93cac
- [x] S299 · Plugin host function `hearth_ai_complete` — 1284d64
- [x] S300 · AI settings screens — cf8f8ef
- [x] S301 · Drafts inbox UI and AI log UI — 6ccbda7
- [x] S302 · Phase gate 22 — 0c08616

### Phase 23 — MCP server

- [x] S303 · Command annotations — 8c32665
- [x] S304 · MCP crate — f46848b
- [x] S305 · Tools from the registry — d3fb461
- [x] S306 · Resources and prompts — 4671f71
- [x] S307 · Draft tools — 2950f63
- [x] S308 · Connections and tokens — a7ae577
- [x] S309 · stdio transport — 5bb38ed
- [x] S310 · Streamable HTTP transport — f804b24
- [x] S311 · Hosted-mode authorization — c775eef
- [x] S312 · Connected AI apps UI — 0a18605
- [x] S313 · AI log for MCP calls — 0ce45f0
- [x] S314 · Conformance — 2de5153
- [x] S315 · Phase gate 23 — 288fd6f

### Phase 24 — Guardian AI features

- [x] S316 · Feature framework — 0976030
- [x] S317 · Weekly progress digest — 6c9800e
- [x] S318 · Flag explainer — fc162d7
- [x] S319 · Struggle playbook — 8cdaccb
- [x] S320 · Mastery gap review — 9c8c9c5
- [x] S321 · Syllabus / scope and sequence — afc84a7
- [x] S322 · Week plan draft — 6d307ba
- [x] S323 · Catch-up plan — d567f29
- [x] S324 · Project planner — 8327a43
- [x] S325 · Unit study builder — 7617617
- [x] S326 · Outing planner — 2a47645
- [x] S327 · Practice sets — 7e1e500
- [x] S328 · Spaced review quizzes — e4df9bf
- [x] S329 · Comprehension questions and narration prompts — 96436af
- [x] S330 · Rubrics — 2aa9f79
- [x] S331 · Leveled text, scaffolds, decodable text — 77f31af
- [x] S332 · Vocabulary and flashcards — b551727
- [x] S333 · Interest-based word problems and printable worksheets — c50de13
- [x] S334 · Writing feedback with suggested score — 132177a
- [x] S335 · Photo answer reading — 4e33e49
- [x] S336 · Handwriting transcription — 98b001c
- [x] S337 · Misconception finder — c9dee45
- [x] S338 · Messages and documents — d469172
- [x] S339 · Report-card comments, portfolio captions, term narrative, transcript descriptions — aec4d89
- [x] S340 · Ask Hearth — 97658da
- [x] S341 · Compliance Q&A and research explainer — d139a1c
- [x] S342 · Resource finder — 1c68dc8
- [x] S343 · Table-of-contents to structure — 41460c6
- [x] S344 · Evals CLI — b8482fe
- [x] S345 · Phase gate 24 and v0.7.0 — a58e8bd

### Phase 25 — Student AI, speech and accessibility

- [x] S346 · Speech-to-text service — 177f091
- [x] S347 · Text-to-speech service — ea89608
- [x] S348 · Narration transcription and voice logging — eee1d82
- [x] S349 · Tutor session model — ee778af
- [x] S350 · Hint tutor — f912a81
- [x] S351 · Writing coach — e951346
- [x] S352 · Read-aloud, word help, practice quiz, dictation — fed226a
- [x] S353 · Guardian transcript viewer — 691bc52
- [x] S354 · Assisted flag in analytics — 75e38e5
- [x] S355 · Accessibility features — 57f6572
- [x] S356 · Student AI authorization sweep — 0d00045
- [x] S357 · Student AI end-to-end — 1a355de
- [x] S358 · Phase gate 25 — 0cfadaf

### Phase 26 — Release

- [x] S359 · Docs — 8d34a76
- [x] S360 · Privacy review notes — 9516ee9
- [x] S361 · Full check — 163f48f
- [x] S362 · Release v0.8.0 — f91f0c5

## Phase gate log

```
Gate: S___  Date: ____
1–10 (IDEA.md): yes/no each
11 works with all AI off: yes/no
12 every AI/plugin output goes through guardian approval: yes/no
13 student data to cloud only where enabled, visible in AI log: yes/no
14 charts/trends/flags computed in code, reproducible, with evidence: yes/no
15 plug-ins only through the documented API and approved capabilities: yes/no
Notes:
```

```
Gate: S236  Date: 2026-11-12
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R27 / non-negotiables: yes
10 everything exportable: yes
11 works with all AI off: yes
12 every AI/plugin output goes through guardian approval: yes
13 student data to cloud only where enabled, visible in AI log: yes
14 charts/trends/flags computed in code, reproducible, with evidence: yes
15 plug-ins only through the documented API and approved capabilities: yes
Notes:
Phase 19 gate (handoff). Nothing new has been built since v0.5.0 except this fix. CHECK_E2E=1 passes at 1753d25 (S233), and scripts/check.sh passes with this commit.
Q12 fix before answering: v0.4 code plugins could write notes directly (`write:notes`). PLUGIN_API §6 says plugins never write, only draft. `write:notes` is no longer grantable, and `hearth_write` refuses every call (test `a_plugin_without_a_capability_is_denied` now also checks that no note is written). `hearth_draft` and the drafts inbox arrive in S244–S245.
Q1–Q10: unchanged since the S232 gate (see docs/PROGRESS.md).
Q11: there is no AI yet, so everything works without it.
Q12: no AI exists; plugins can no longer write anything.
Q13: no AI provider exists, so no student data goes to any model.
Q14: the only chart (external results) is drawn from stored rows in code.
Q15: code plugins reach Hearth only through capability-checked host functions. These are the pre-v1 functions (read, http_get; write now refused). Phase 20 replaces them with the PLUGIN_API §6 set.
```

```
Gate: S258  Date: 2026-11-12
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R27 / non-negotiables: yes
10 everything exportable: yes
11 works with all AI off: yes
12 every AI/plugin output goes through guardian approval: yes
13 student data to cloud only where enabled, visible in AI log: yes
14 charts/trends/flags computed in code, reproducible, with evidence: yes
15 plug-ins only through the documented API and approved capabilities: yes
Notes:
Phase 20 gate (Plugin API v1, S237–S257). CHECK passes with this commit (scripts/check.sh).
Before answering, Q15 was reviewed "with care" by an independent multi-agent pass (4 angles, each finding adversarially verified): 13 distinct problems confirmed (5 claims refuted), all fixed, then a second pass checked each fix and found 4 still open, also fixed (ADR-064): start-up code is fuel-bounded; per-run ceilings on host calls (10,000) and drafts (100 + 100 from output); host calls stop at the deadline; routing headers refused; logged and checked net host are the same; kv quota is one atomic statement; paused plugins never run hearth_init, resume runs it; failed fresh installs leave nothing behind; updates drop grants no longer requested; compliance-capable plugins are guardian-only (co-teachers cannot see compliance); `//host` links refused; download extensions follow the allowed type; assessment packs cannot overwrite each other and can re-adopt what their uninstall kept. hearth_init now runs at install/update/approval/enable/resume (the S257 gap).
Q1: plugins need net:<host> from the guardian to send anything; everything else works offline. Q2: plugin data (storage, events, drafts, call log) is in the household database; nothing leaves without a granted net: host.
Q3: plugin slots, renders and actions are adult-only; students are refused (matrix rows plugin.*, pack.*, draft.*); student_tab params are checked to the household; there are no student-facing slots. Co-teachers lose compliance-capable plugins.
Q4: no student feature changed (plugins show nothing to students). Q5: unchanged; plugin schedule changes are drafts applied through schedule.createBlock/updateBlock. Q6: calendar overlays are read-only and never program dates; plugins cannot write program windows.
Q7: content schemas allow structure only; the examples carry no book text; spaced-review titles use the book title only. Q8: Plugins, install screen and Settings → Plugins have no mockups; they reuse the shell, cards, pills, dialogs and tables (as at the v0.4 gate).
Q9: everything traces to R22 (Plugin API v1, IDEA_ADDENDUM) and PLUGIN_API §1–12. Q10: plugin_install, plugin_definition, plugin_kv, plugin_event, plugin_delivery, plugin_call_log and ai_draft all carry household_id and are in the household export.
Q11: no AI exists yet (hearth_ai_complete refuses until Phase 22); every plugin feature works without AI. Q12: plugins never write: hearth_draft, on_event drafts and action drafts all land pending in the drafts inbox and apply only through draft.accept → the normal command; messages are never sent by Hearth.
Q13: no AI provider exists, so no student data goes to a model. Q14: the reading report adds up minutes in code from stored sessions and shows the table with the chart; plugin charts always render their numbers as a table.
Q15 (with care): plugins reach Hearth only through the documented host functions, exports, slots, actions and events, each checked against the granted capabilities, logged, time-limited and stoppable by pause and the kill switch (see the review above and ADR-050–ADR-064).
```

```
Gate: S285  Date: 2026-11-13
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R27 / non-negotiables: yes
10 everything exportable: yes
11 works with all AI off: yes
12 every AI/plugin output goes through guardian approval: yes
13 student data to cloud only where enabled, visible in AI log: yes
14 charts/trends/flags computed in code, reproducible, with evidence: yes
15 plug-ins only through the documented API and approved capabilities: yes
Notes:
Phase 21 gate (progress analytics, S259–S284). CHECK passes with this commit (scripts/check.sh, with CHECK_E2E=1).
Before answering, Q14 was reviewed "with care" by an independent multi-agent pass, with each finding adversarially verified. It confirmed 27 findings, which come down to 17 distinct problems. 16 are fixed (ADR-083):
- B2 "behind" counted the unfinished current week, so it fired every Monday; now it uses the plan through last week, and break weeks plan nothing.
- Mapped mastery levels counted toward grade flags; a 1-point sd floor let two 95s after eight 100s fire. Now the floor is 5 points.
- The C1 band and the flags used different baselines; now they are one (`flags::grade_baseline`).
- The baseline term was lost between terms; now the last term that started is used.
- Regrades moved a grade's date and re-emitted assignment.graded.
- Reading pace added chapters to pages; titles stated numbers the charts did not draw.
- Unvalidated thresholds (zero counts, NaN) were accepted.
- "4 weeks" began mid-week.
- Heartbeats counted on turned-in work.
- Slow slide gave no numbers; chart tables left out band edges and projections; the habits title used another subject's flag; titles claimed "steady".
- Node edits skipped section history and events; slowdown dates could be NaiveDate::MIN.
- Reading dialogs defaulted to the UTC date.
- The demo seed's graded events were stamped "now".
One is logged in DEFERRED.md: the history of deleted schedule blocks.
The gate also found that the `read:progress` plugin view promised for Phase 21 (ADR-051) was never added. It is added now, guardian-only like compliance.
Q1: Progress is computed on this computer from local records; nothing needs the network. Q2: the new tables (assignment_event, work_time, item_attempt, structure_event, block_status_event, metric_snapshot, progress_flag) are household data, in the household export, and never sent anywhere.
Q3: progress.summary/metric/flags are guardian-only (matrix rows). progress.studentView answers a student only about themselves, and only when the guardian turned it on. It never shows flags, percentiles or siblings. The heartbeat counts only the student's own assignment.
Q4: the student progress page and the active-time heartbeat work in a desktop or tablet browser; no phone is needed. Q5: unchanged; block status history is recorded without changing how the week is edited. Q6: unchanged; no program dates are in Progress.
Q7: textbook charts use structure (section labels, positions) and the guardian's answer-key checks only; no book text. Q8: the Progress page, flag cards, chart cards, Settings → Students options and student progress page follow Progress.dc.html (flags included) and StudentProgress.dc.html (e2e progress.spec.ts, a11y.spec.ts).
Q9: everything traces to R26 (progress graphs and early trends) and R27 (the student view), IDEA_ADDENDUM, and PROGRESS_ANALYTICS §1–7. Q10: every chart table downloads as CSV; metric snapshots and flags are in the household export.
Q11: every chart and flag works with AI off (no AI exists yet; "Explain (AI)" is hidden until Phase 24). Q12: Progress writes nothing on its own: flags are findings shown to the guardian, who dismisses or snoozes them. The plugin progress.report slot goes through the Plugin API v1 boundary.
Q13: no student data goes to any model; there is no provider. Q14 (with care): every number is computed in Rust from stored records by pure functions with unit tests. Each flag carries its numbers, thresholds and rule in words, is reproducible from them, and links to its chart. Every chart has a data table with the numbers it draws. A child is compared only with their own history.
Q15: plugins read Progress only through the documented `read:progress` view (flags in words), with the guardian's grant. Plugins holding it run only for guardians. Their reports appear in the `progress.report` slot through the S258 boundary.
```

```
Gate: S302  Date: 2026-11-13
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R27 / non-negotiables: yes
10 everything exportable: yes
11 works with all AI off: yes
12 every AI/plugin output goes through guardian approval: yes
13 student data to cloud only where enabled, visible in AI log: yes
14 charts/trends/flags computed in code, reproducible, with evidence: yes
15 plug-ins only through the documented API and approved capabilities: yes
Notes:
Phase 22 (AI gateway, S286–S301) was checked by a review workflow: one checker per question group (11, 12, 13, 14–15, 1–10), and an adversarial verifier for each claimed defect.
- 11: With AI off (the default, no provider), startup, migrations, plugins, the web and every non-AI command behave as before. Gateway::new makes no network calls; plugins without ai:complete get a clean refusal.
- 12: The gateway never writes household records. Plugin output reaches the database only as pending drafts. draft.accept is guardian-only, claims atomically, and applies through the normal command (edits revalidated). A failed apply puts the draft back to pending.
- 13: Policy, router, factory locality re-check and adapter guard keep D2 off the cloud unless allowed; D3 never goes. Every gateway path writes an AI-log row.
  - First answer was "no" (confirmed): log rows lost their destination when a provider was removed. Fixed with migration 0037: each row now keeps the provider label and locality.
  - A plugin's D3 request, refused before the gateway, is now logged too as denied_d3_plugin (ADR-101).
- 14: Phase 22 adds no chart, trend or flag. Model output only reaches drafts.
- 15: ai_complete requires the ai:complete grant and the guardian's plugin:<id> switch. The class is floored by the plugin's grants. Uninstalling removes the switch.
- 1–10: Offline and local-first are kept (providers are reached only when configured). ai.* and draft.* are guardian-only, so students are blocked. No book text is stored. Program dates are untouched. The Settings → AI screens follow AISettings.dc.html. New tables are in the export scope; secrets are excluded.
```

```
Gate: S315  Date: 2026-11-13
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R27 / non-negotiables: yes
10 everything exportable: yes
11 works with all AI off: yes
12 every AI/plugin output goes through guardian approval: yes
13 student data to cloud only where enabled, visible in AI log: yes
14 charts/trends/flags computed in code, reproducible, with evidence: yes
15 plug-ins only through the documented API and approved capabilities: yes
Notes:
A review workflow checked Phase 23 (the MCP server, S303–S314). There was one checker per question group (11, 12, 13, 14–15 and 1–10), and an adversarial verifier for each defect a checker claimed.
- 11: With no connection created (the default), the desktop binds no listener and /mcp answers 401/403 without affecting other routes. Migrations 0038/0039 need no rows. Backup, restore and export work with an empty mcp_connection table. No UI command was converted to MCP.
- 12: All six draft tools end in drafts::create (pending, source ai, mcp_app_id set). Their data is built on the server with deny_unknown_fields, and source, rrule and rhythm keys are never taken from the app. hearth_apply_draft is admin scope and only reports the status of a draft the guardian already accepted, for its own connection; it never applies anything. Only the guardian's draft.accept applies, and apps cannot call it.
- 13: Only guardians create connections, and each one acts as its guardian, re-checked on every request. Tokens are hm1_ plus a SHA-256 hash and expire after 90 days. Revocation holds on stdio, HTTP and OAuth. Origin is checked before authentication (403). Scope is enforced twice. Every call and every refusal of a known connection writes an AI-log row (app, mcp:<what>, class), never with arguments or textbook text. A hosted Hearth refuses D2 reads and hm1_ tokens.
  - The checker first answered "no" on two points. Both were refuted: (a) the student summary resource is D1 by ADR-105, since it carries titles and counts, not reading logs or grades. (b) A student's OAuth sign-in names no connection.
  - Hardening anyway: a student's or co-teacher's refused sign-in is now logged for the guardians as `user:<id>` / `mcp:auth` / `denied_not_guardian` (ADR-112).
- 14: The MCP read tools pass through code-computed summaries (analytics::summary, the gradebook, reading stats). No tool or draft can write a chart value, trend, flag or grade; feedback goes to comment.add only.
- 15: Tools are exactly registry.exposed(), and every call goes through Registry::call. The gate refuses annotated commands without a matching MCP caller, and UI commands from apps. Wrapper commands are guardian-only. Plugins cannot reach MCP. Hosted mode refuses static tokens.
- 1–10: The local endpoint is loopback-only and runs only while a stdio connection exists. Nothing is sent until a guardian connects an app. Students are refused everywhere. Nothing needs a phone. Compliance passes feed windows through, and apps cannot add program blocks. The textbook outline is an allow-list with no text or answer key. The Apps tab matches AISettings.dc.html. Tools match AI_INTEGRATION §3. mcp_connection is exported, and imported connections are revoked.
```

```
Gate: S345  Date: 2026-11-14
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R27 / non-negotiables: yes
10 everything exportable: yes
11 works with all AI off: yes
12 every AI/plugin output goes through guardian approval: yes
13 student data to cloud only where enabled, visible in AI log: yes
14 charts/trends/flags computed in code, reproducible, with evidence: yes
15 plug-ins only through the documented API and approved capabilities: yes
Notes:
A review workflow checked Phase 24 (guardian AI features, S316–S344, plus the two drift fixes 442792b and ccda944). There was one checker per question group (11; 12 and 13, each split into two feature halves; 14; 15; 1–10; and the S344 eval deferral) and an adversarial verifier for each defect a checker claimed. Seven defects were confirmed and fixed in this commit; each fix has a regression test and was re-checked by an independent verifier.
- Drift: AI_INTEGRATION §5 listed the family rhythm helper and placement interpretation, but BUILD_PLAN_2 had no step for them. Both are now built with the S316 framework (442792b, ccda944). Every §5 Phase 24 row now has a feature; narration transcription and voice logging are S348.
- 11: Every AI feature is off by default, and its button is hidden while off. The overnight runner does nothing when a feature is off. Migration 0040 adds no AI rows, and export/restore are unchanged. Fixed: rubrics (S330) could only be made by accepting an AI draft. A guardian-only **New rubric** editor on the Gradebook now calls rubric.save, so rubrics work with AI off; its DEFERRED row is removed (ADR-128).
- 12: Every feature writes pending drafts only. Accepting applies through the existing validated commands, and suggested scores never fill a grade. Fixed: portfolio::star took a subjectId from edited draft data without checking its household; it now refuses another household's subject (ADR-041). Fixed: the compliance duty guard let a duty word the pack only denies ("no registration, no testing") permit a sentence asserting it. It is now polarity-aware. A negator denies a duty word only with connectors or duty words between them, so "You cannot skip annual testing." is refused (ADR-140).
- 13: Yes, no defects. D2 goes to cloud only with the feature's allow. D3 is masked or refused, names are pseudonymized, every call and refusal is logged, and other households' ids are refused.
- 14: Numbers, levels, flags and grades come from code. Fixed: syllabus and misconceptions did not flag numbers the model made up in their prose. Both now add "Check numbers" (ADR-119, misconceptions module).
- 15: Yes, no defects. Plug-ins and MCP apps reach AI drafts only through documented capabilities, and ai.run and draft.accept are not plug-in callable.
- 1–10: Fixed: compliance answers labelled dates from the program feed with the pack's verification date. They now carry the feed's last-checked time (item 6).
- S344: the joined-letters login leak check refused ordinary prompts whenever a single-word login ("demo") appeared inside a word ("demographics"). Only logins split by a separator now get a joined-letters entry; word matches are unchanged. The DEFERRED row now states the remaining eval cases that fit only the test household.
- Version 0.7.0, release notes added, tag v0.7.0.
```

```
Gate: S358  Date: 2026-11-14
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R27 / non-negotiables: yes
10 everything exportable: yes
11 works with all AI off: yes
12 every AI/plugin output goes through guardian approval: yes
13 student data to cloud only where enabled, visible in AI log: yes
14 charts/trends/flags computed in code, reproducible, with evidence: yes
15 plug-ins only through the documented API and approved capabilities: yes
Notes:
A review workflow checked Phase 25 (student AI, speech, accessibility, S346–S357). There was one checker per question group (11, 12a speech/guardian, 12b student helpers, 13a tutor, 13b speech, 14, 15, 3, and 1–10), and an adversarial verifier for each defect a checker claimed.
- 11: Student helpers, tutor and speech are off by default. With no binary or model, the speech engines report none. Helper controls, VoiceLog, voice typing, translate and AiAction hide when off. Migrations 0041/0042 insert no rows. Export, backup and restore handle empty speech and tutor tables. The easier display and the device read-aloud fallback need no model.
  - One "no" was refuted: the Progress page now lists courses with first tries (ADR-154). That holds whether AI is on or off, and every card shows an accurate empty state.
- 12: Narration transcription and voice logging only create pending drafts. Voice-log ids come from refs Hearth gave and from local occurrences, and accept re-validates through schedule.* commands; transcription documents apply nothing. Translate and voice typing return text only, and the user saves. Tutor, coach, word help, quiz and dictation write only helper tables (sessions, turns, hints), never grades, mastery, submissions or status. The child adds dictated words herself.
- 13: The helpers are local-only in the UI; cloud is possible only through the API with the guardian's switch and is tested in S356. D3 never leaves the machine and names are pseudonymized. The answer key is read only in tutor/context.rs and keys.rs. Only the selected problem's key reaches the hint prompt (ADR-150); the coach, word help and quiz prompts get none. Checkers block leaked answers, the safe text replaces them, the original is withheld, and the AI log shows blocked_<code>. The tutor is unavailable during assessments, and the busy lock and daily limits hold. Speech runs locally; model downloads are guardian-only, and tests use the fake engine.
  - Two "no" claims were refuted as ADR-150/151/152 design: hint replies are screened only against their own problem's key, and coach replies were not screened at all.
  - Hardening anyway: coach replies are now also blocked when they reveal one of the student's open keys (ADR-151/152). The remaining hint gap is under Noticed.
- 14: The assisted flag and C3 are computed in SQL and code from tutor_hint and item_attempt. Quiz scoring is code. Transcript flags come from the stored checker codes.
- 15: Plug-ins and MCP apps have no path into tutor, student helpers, speech or student audio. New commands are not exposed to MCP or plug-ins.
- 3: S356's sweep holds. A sibling's session gives denied_not_own_work, another household's record is NotFound, and the transcript viewer and speech settings are guardian-only.
- 1–10: One defect was confirmed and fixed (questions 4 and 8). A guardian could turn on Dictation for a younger-mode student (YOUNG_HELPERS and the AISettings mockup), but the younger layout never showed it. YoungToday now has "Speak instead of type" for typed work she can still change. "Add it" saves to her draft through submission.saveDraft, and a failed save keeps the words. AssignmentDetail shows dictation in the young layout too (ADR-152). Otherwise: offline with local speech or AI off; nothing needs a phone, and the E2E runs at tablet size; no textbook text (the quiz is original); the screens match AISettings.dc.html and the student mockups; tutor sessions, turns and settings are exported.
```

```
Gate: S362  Date: 2026-11-14
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R27 / non-negotiables: yes
10 everything exportable: yes
11 works with all AI off: yes
12 every AI/plugin output goes through guardian approval: yes
13 student data to cloud only where enabled, visible in AI log: yes
14 charts/trends/flags computed in code, reproducible, with evidence: yes
15 plug-ins only through the documented API and approved capabilities: yes
Notes:
Final drift checklist before v0.8.0, over the whole product with focus on changes since v0.7.0 (a58e8bd..HEAD). Nine checkers ran (1–2, 3, 4–5, 6–7, 8, 9–10, 11–12, 13, 14–15), and an adversarial verifier ran for each claimed defect. 8 defects were confirmed and 2 refuted. All 8 are fixed in this commit, reviewed, and their review findings repaired.
- 1–2 (no):
  - The weekly library link check ran on its own from first start, with no switch. It is now opt-in: `[library] link_check`, off by default (ADR-159). While it is off, stored results are ignored and the Library header says link checking is off.
  - An offline computer no longer marks every link unreachable. A run where links on two or more hosts all fail is skipped and retried after a day.
  - The checker only requests links the Library shows.
  - PRIVACY_NOTES §4/§9 corrected.
- 3: yes. The S361 student_view additions (term, show_grades, chapters) are the student's own.
- 4–5 (no): Adding blocks from the tray (drag or keyboard), day rhythms, Add block and accepted drafts had no Undo. All now offer Undo through schedule.deleteBlock, and accepted week plans undo through the steps the server returns. On tablet and phone the student helper panel now has the card gap, and the younger layout's Aa options are 56 px.
- 6–7: yes. No hard-coded program dates. Chapter tiles carry titles from the structure only. There is no book text.
- 8 (no → fixed): the two student UI defects above. S361 brought Progress, My progress and AI settings in line with their mockups.
- 9–10: yes. Every Phase 25/26 feature traces to AI_INTEGRATION / IDEA_ADDENDUM. Speech and tutor tables are exported.
- 11–12: yes.
- 13 (no → fixed): PRIVACY_NOTES said word help sends "the word and its sentence" as D0. A lookup with a sentence is D1, and the notes now say so.
- 14–15 (no → fixed): the C2 headline means counted mastery levels mapped to 25–100% as accuracy. They now leave mastery levels out, as the practice_test_gap flag does, and the card never claims there are no quizzes while drawing quiz points.
```

## Noticed (not in the current step)

- S319: The struggle playbook may draft both `smaller_chunks` and `rest` for the same session. Accepting the shorten draft first and then the move works; in the other order the second accept fails and that draft goes back to the inbox (no data is corrupted). A later step could mark the two as alternatives, or rebase the second draft when the first is accepted.
- S329: The student portal never shows comprehension checks. `StudentBooks.tsx` lists the reading entries but not their `checks`, and no web screen calls `reading.submitCheck`. So a check the guardian adds, by hand or by accepting a chapter-questions or narration draft, does not reach the child in the web UI, although the API (`reading.checks`, `reading.submitCheck`, Member) allows it. A later step could show each waiting check with its prompt on the student's Books page and let them answer it.
- S330: The Today mockup's grading card says "rubric attached" (Today.dc.html:153), but the Today page does not show it. Assignments now carry `rubricId` (S330), so a later step could add that note to Today's grading items.
- S331: `leveled_text` has no target record, so `materials::round` can't count discarded runs for it: after a guardian discards an adaptation, asking again with the same passage, level and mode is a cache hit and returns the same text as a new pending draft (changing the level or mode gives a new one). A later step could key a round by the passage's hash (kept only as a hash) so a discard leads to a fresh rewrite.
- S331: The hearth-core test `ai::gateway::tests::ten_concurrent_calls_budget_for_three_sends_three` is timing-dependent: it failed once in the full check (7 `denied_budget` rows expected, line 1384) and passed on the rerun. Each call has a 500 ms deadline, so on a loaded machine a call can time out before it reaches the budget check and is logged with another outcome. A later step could give the calls no deadline (or a much longer one) and rely on the mock's Hang being released, so the count depends only on the budget logic.
- S332: A vocabulary review assignment lists only the words (check-off items); the meanings and examples are in the guardian's `vocabulary` document, which reaches the child only on paper once S333 adds `draft.pdf`. The student portal has no way to show the cards on screen, so a family without a printer reviews the words without their meanings. A later step could show an accepted vocabulary document's cards to its student (read-only) beside the review assignment.
- S332 (review): Dated AI drafts carry `meta.dueDates` (S328 spaced review, S332 vocabulary reviews; materials C16 says "so the inbox shows the dates"), but `DraftsInbox.tsx` never reads it: a review assignment's card shows only its title ("Word review 1 of 4: …"), so the card itself never shows the code-computed due date. A later step could show "Due <date>" on any draft whose `meta.dueDates` is set.
- S333: The pseudonymizer skips a label set whose word already appears before a one- or two-letter word in the request (`pseudo.rs` `taken`, case-insensitive), so the phrase "address the student as" in `practice_set.md`, `spaced_review.md` and `vocabulary.md` moves every label in those requests to "Learner A". It is harmless today, because those prompts carry no name, but their fixture READMEs and materials C1 assume "Student A". S333's templates say "write to the student directly" instead. A later step could make the check ignore lower-case "student", or keep that phrasing out of templates that carry a name.
- S333: PDFs use the standard WinAnsi fonts (`pdf/mod.rs`), so text outside Latin-1 prints as "?": names in other scripts, and math symbols such as √ or π. `draft.pdf` reports these characters and the inbox says which ones. Embedding a Unicode font (for example Noto Sans, under its licence) would fix this for worksheets, cards and the existing transcript and portfolio PDFs.
- S333 (review): When a student's first name is a word another person in the household shares, the pseudonymizer sends it as `[name]` (never restored), so `word_problems` sends `name: "[name]"` and the template invites the model to use it. The mapper refuses any problem or title holding `[name]` (and the worksheet refuses it in its own text), so nothing unrestored reaches the child, but such a household may see repeated refusals. A later step could leave the name out of the prompt (send "the student") when the gateway can't give it a label.
- S333: An accepted worksheet prints only from Settings → AI → Drafts inbox → "Show kept documents". The Gradebook row that asked for it has no link back to print it. A later step could add "Print worksheet" on the assignment's row once an accepted worksheet exists for it (its `targetId` is the assignment).
- S334: A writing feedback draft's suggested score is out of the rubric's total (for example 9 of 12), while the review page's grade form defaults "Out of" to the assignment's points possible (for example 20), and `GradeInput` has no per-criterion rubric breakdown. The guardian converts the score by hand. A later step could let the grade form score with the attached rubric (level per line, total out of the rubric's maximum), still set only by the guardian.
- S334: The drafts inbox's feedback card (from writing feedback or a connected app) shows the assignment's title but has no link back to the submission's review page (`/review/:id`), so a guardian reading "Suggested score: 9 of 12" cannot open the work from there. A later step could link a `feedback` draft to `/review/<targetId>`.
- RESOLVED in the S345 gate. Family rhythm helper landed in commit 442792b; Placement interpretation lands in the commit "S345: Phase gate 24 — Placement interpretation (drift fix)". Correction to the original note: `placement_explainer` was already a key in features.rs (with a registry row) but had no module, so the gap was the missing feature module, prompt, schemas and fixtures, not the key. Original note: DRIFT (found 2026-11-13, fix before gate S345 closes): AI_INTEGRATION §5 lists two Phase 24 features that BUILD_PLAN_2 has no step for, and R25 in IDEA_ADDENDUM requires the §5 uses: **Family rhythm helper** (§5.1, `rhythm_helper`, D1; the key is already in features.rs) and **Placement interpretation** (§5.4, D2; explains placement results from the assessment engine in parent terms; not in features.rs yet). Build both with the S316 framework as part of phase gate 24, before tagging v0.7.0. Narration transcription and voice activity logging (also in §5) are covered by S348 in Phase 25.
  - Rhythm helper half: built in the S345 gate (ADR-144). `crates/hearth-api/src/ai_features/rhythm_helper.rs` (13 tests), `packs/ai/prompts/rhythm_helper.md` and its schemas, `fixtures/ai/features/rhythm_helper/` (reply, README, eval case), one `command_for` row `("rhythms","create") → rhythm.create` (`commands/drafts.rs`: `command_for_maps_rhythms`, `a_rhythm_draft_applies_through_rhythm_create`), `proposals::rhythm_create`, core `rhythms::check` (`check_refuses_what_create_refuses`), "Suggest a day rhythm (AI)" in the week planner's Plan with AI card (`PlanWithAi.tsx`, `PlanDialog.tsx` `RhythmFields`; 3 tests in `PlanWithAi.test.tsx`) and the inbox's `RhythmDetails` (`DraftsInbox.tsx`; 1 test in `AiInboxLog.test.tsx`). Two DEFERRED rows (prompt review; D3 detection in typed rhythm notes).
  - Placement interpretation half: built in the S345 gate (ADR-145). `crates/hearth-api/src/ai_features/placement_explainer.rs` (11 tests, one on an adaptive check), `packs/ai/prompts/placement_explainer.md` and its schemas, `fixtures/ai/features/placement_explainer/` (reply, README, eval case), core `report::SECURE_AT`/`DEVELOPING_AT` and `Report.placement_rule`/`grade_band` (asserted in `skills_profile_pending_items_and_placement` and `placement_rule_and_fallbacks`), "Explain this placement (AI)" in the report page's Placement card (`Checks.tsx`; 1 test in `Checks.test.tsx`) and "Explain (AI)" on each scored row of the Results table (`AssessmentsPage.tsx`; 1 test in `AssessmentsPage.test.tsx`). No new command, table, migration or `command_for` row; accepting the document writes nothing. One DEFERRED row (real-model and educator review).
- S345 (rhythm helper): `week_plan` sends the household's rhythm titles (week_plan.rs, the "Rhythms" section of `build`) in co-teacher runs, while `rhythm.list` is guardian-only (matrix.rs `rhythm.list` `[A, D, D, D]`). The same titles reach co-teachers as stamped blocks through `schedule.listRange`, so the exposure is small, but the two rules differ.
- S345 (rhythm helper): `rhythms::validate` (scheduler/rhythms.rs) does not check that a lane's student id belongs to the household, so `rhythm.create` and `rhythm.update` store any id string. `apply` stamps through `blocks::insert`, whose `validate` refuses a student from outside the household ("Unknown student"), so nothing foreign reaches `block_lane`; but `apply` then fails partway, with the earlier blocks already stamped, because it runs no transaction. The rhythm helper's own lanes come from refs and are safe.
- S345 (rhythm helper): Plugin uninstall keeps a pack category only when a `schedule_block` uses it (plugins/install.rs, the pack-category cleanup); it ignores `rhythm_block.category_id`. Foreign keys are on (db/mod.rs), so uninstalling a plugin whose category any rhythm uses fails on the foreign key. This holds for any rhythm, AI-drafted or not. Not fixed here.
- S345 (placement interpretation): The DRIFT bullet above says `placement_explainer` is "not in features.rs yet". It was already there (features.rs, D2, small, guardian, phase 24), so the drift fix only built the feature.
- S345 (placement interpretation): Outside results' attached score reports are not read by the placement explainer (it explains the typed scale score and percentile only). Reading them would be a separate vision feature over a child's record (D2 photos) that AI_INTEGRATION §5 does not list.
- S345 (placement interpretation): `<AiAction>` has no visually hidden suffix, so the Results table's per-row "Explain (AI)" buttons share one accessible name (the Delete buttons carry the test and date). A later step could add an `srLabel` prop.
- S345 (placement interpretation): `assessment.report` returns pending items' prompts, rubrics and the child's short-text responses to any adult. That is needed for scoring, but nothing AI-side may use it (the placement explainer refuses unfinished checks and never reads `pending`).
- S345 (placement interpretation): The gateway masks every word of the household's name (three letters or more and not a stop word, `ai::pseudo` household terms) everywhere in a request, prompt keys and template rules included. The test kit and the demo seed are both "Demo Homeschool", so a prompt key `"demo"` and the rule text "only a demo" reached the model as `"[name]"`; the placement explainer now sends `notForPlacement` and its prompt avoids the word. Any household whose name contains an ordinary word (for example "Check", "Test" or "Reading") would have that word masked in every prompt in the same way. A later step could leave template text and JSON keys unmasked and mask only the data.
- RESOLVED at phase gate 24 (S345): a login that is one run of letters no longer gets the joined-letters check (`a_one_word_login_inside_another_word_does_not_block`); against the demo household `research_explainer` now reaches the model and makes its draft, and fails only on the "Parent" warning (on its output key "forParents"). Original note: S344: Against the demo household, the research explainer case (`hearth-cli ai eval research_explainer`) is stopped with `blocked_pii` before any model call ("Hearth stopped this AI request because it still contained private details"), although the same case passes on the test household. The cause is the leak scan's joined-letters check (`ai::pseudo` `joined`): the demo guardian's login `demo` (four letters or more, so it is scanned with spaces and punctuation removed) is found inside "demographics" in the first study's text (`packs/research/core.json`). So any household whose login is part of an ordinary word would have requests containing that word refused. A later step could match a login only at word boundaries, or only when it is longer. Also against the demo household: the guardian's name "Demo Parent" makes "Parent" a name term, so a draft keeping the template placeholder "[PARENT NAME]" gets the `possible_real_name` warning (`message_draft`, `compliance_letter`).
- S344: `scripts/check.sh` does not run `hearth-cli ai eval all`; the hearth-api test `evals_pass_against_the_mock` already runs every case on the mock. A later step could add the CLI run to the release checklist, next to the real-provider run in DEFERRED.
- S346: `settings::set_feature` now stores no cloud allowance for an `ENGINE_ONLY` key (speech.md correction 5). `ENGINE_ONLY` stays empty until S347, so no test covers this rule yet. S347 can add one with `read_aloud`.
- S346: `HttpSource` (speech model downloads) follows redirects, because Hugging Face's `resolve` URLs redirect to its CDN. It does so over HTTPS only. Until a maintainer pins the catalog's SHA-256s (DEFERRED), the files are checked by ggml magic and size only.
- S348: "Tell what happened" recordings (YoungToday, `reading_entry` attachments) have no player on the guardian side, so "A grown-up will listen later" has nowhere to listen. The server accepts them for narration transcription (test N3), but no screen offers "Transcribe (AI)" for them. A small player with "Transcribe (AI)" on the Books → Reading entry row is a candidate drift fix for gate 25 (speech.md §8).
- S349: Settings → AI lists no student helper in the Features tab (ADR-149, D4), so a household switch for a helper that is off (set through `ai.feature.set`, or turned off before the first student switch-on) can't be turned back on from any screen: the student's switch never changes an existing household row. The Students tab shows "Turned off for the whole household, so it stays off." on such a row and offers nothing else. A later step could add a "Turn on for the household" button there (a local-only `ai.feature.set`), or let the first switch-on of a student turn an off household row back on.
- S349: The guardian's off-switches for helpers (`tutor.setOff`, a course or an assignment) have no screen until S353's Conversations page ("Where helpers are off"); the assignment builder and the gradebook don't offer them.
- S349: The Students tab's "Read conversations (n)" link goes to `/settings/ai/conversations`, which S353 builds; until then it lands on "Page not found". It shows only once a student has a conversation, which needs S350's hint tutor, so the gap is S350 to S353 (the release tag comes after S358).
- S348: The pseudonymizer masks the test Kit co-teacher's display name "Co" inside "Co-op" (the category label reaches the model as "Teacher B-op"), because a hyphen is a word boundary. Harmless (the label is only context and is restored in answers), and it comes from the Kit's two-letter name, but a short adult display name would do the same in a real household. A later step could skip names under three letters inside hyphenated words.
- S348: `ai_features::run::finish` gives every draft of a group the first draft's `data.title` (or the feature label) as `meta.summary` when the mapper sets none. Voice logging sets its summary on every draft itself; a later step could make `finish` use the first draft's own `meta.summary` for the group.

- S234/S237: Plugin API v1 has no `assessment` content kind; assessment packs keep the pre-v1 manifest. Proposal for v1.1: add `assessments` (directory of assessment packs) to `provides`.
- S238: PLUGIN_API §5 says report layouts "read from approved data" but defines no binding; v1 layouts are static UI documents and data-driven reports come from code plugins (`run_report`). A v1.1 binding (entity, fields, filter, needing `read:` capabilities) would let content packs ship live reports.
- S241: On a hosted Hearth, `pack.install` stays operator-only, because pack definitions are shared catalogs. Once code plugins move to `pack.*` (S243), a hosted household cannot install a code plugin itself. Allowing code-only packages (no `provides`) per household would fix that, but it is outside S241.
- S244: `read:progress` is in the capability vocabulary but has no `hearth_query` view yet; it is added with the progress analytics (Phase 21, S259+). Until then a query for `progress` fails with "progress cannot be read". Added at the S285 gate (guardian-only, ADR-083).
- S247: `hearth_http` checks the URL's host name against `net:<host>` but does not check where it resolves; a listed public name that resolves to a private address would be reached. Consider refusing private and loopback addresses outside tests (v1.1 hardening).
- S253: `books::pack` round-trip test was flaky (it looked for "42" in an export whose random ids can contain "42"); the planted answer is now distinctive.
- S255: Pre-v1 `.hplugin` code plugins a household installed (table `code_plugin`) stay in the database and exports but no longer run (ADR-062). The v0.6.0 release notes should say so.
- S257: §6 says `hearth_init` runs at install, enable and config change, but install and `set_enabled` did not call it, and there is no config UI for `config_schema`. Fixed at the S258 gate (init at install, update, approval, enable and resume, with `config_schema` defaults); the config screen is in DEFERRED.md.
- S258: Residual plugin network notes (not defects in the boundary, policy calls for later): `hearth_http` honours the system proxy environment variables (an extra hop; HTTPS still goes to the checked host); manifests may grant IP literals such as `net:10.0.0.5`, and no address is checked against private ranges. Database host calls are bounded by the SQLite busy timeout (5 s), not by the plugin's deadline.
- S272: Every D3 module (d3-scale 4.0.3, d3-shape 3.2.1, d3-array 3.2.5, d3-format 3.1.3, d3-interpolate 3.0.2, d3-time 3.1.1, d3-time-format 4.1.1, d3-path 3.1.1, d3-color 3.1.1) got a new patch release on 2026-11-03 within ~3 hours, after years without one. Not adopted; Hearth pins the long-standing versions with `overrides` (ADR-078). A maintainer should check those releases before upgrading.
- S285: `block_status_event` rows go with their block when a block is deleted (ON DELETE CASCADE), so the D1 adherence history for deleted blocks is lost. Snapshotting deleted blocks' history is in DEFERRED.md.
- S285: The builder's start date and the gradebook's "today" still default to the UTC date (`toISOString`), which is tomorrow in the evening in the Americas. The reading dialogs now use `useHouseholdToday()`; the other two should too.
- S303: The `hearth_move_block` input schema names the duration field `newDurationMin`, while `schedule.moveOccurrence` reads `newDuration`. The S307 handler builds `data` on the server (correction A2) and must map this field.
- S305: `hearth_read_reading_log` returns each book's `minutes`, `pagesRead` and `chaptersRead` across all of its sessions, while `sessions` is filtered to the requested range. An app may misread the totals as range totals; consider range-scoped totals or a clearer field name.
- S307: `schedule.createBlock` and `schedule.updateBlock` (`blocks::validate`) don't check that a block's `lessonId` or `assignmentId` belongs to the household (`assignment_id` has no foreign key; `lesson_id` only requires the lesson to exist). The MCP schedule draft tool checks both itself; the UI commands could too, which matters on a multi-household server.
- S307: The AI inbox shows an app's assignments draft by its field names (`textbookId, nodeIds, …`) rather than a readable summary, and an update draft that changes neither title nor start shows identical Before and After text. Cosmetic; worth a friendlier summary later.
- S307: The draft's `mcpAppName` ("From <app>") is not tested yet, because no `mcp_connection` rows exist before S308's table rebuild. S308's tests should cover it.
- S308: `export.json` carries each connection's `token_hash`. It is a SHA-256 of a 256-bit token and every imported connection is revoked, so it is harmless, but the column could be left out of exports. The S307 note on `mcpAppName` is now covered by `mcp::connections::tests::a_draft_names_the_app_that_proposed_it`.
- S309: `server.mcpInfo` returns `exists` (whether `hearth-mcp` is next to Hearth's executable; it isn't until S362 bundles it). S312's connected-apps screen should show an `mcpNotInstalled` hint instead of the launch snippet when `exists` is false, and the `stdioNotice` line under the stdio snippet (Critique A7, C6).
- S309: The local MCP endpoint is synced after `mcp.connection.create`/`revoke` only when they come through the desktop window. A stdio connection created from a browser on the household server (LAN) starts the endpoint at the next hourly check or restart; the household server could call the same sync. Also, after a crash the stale endpoint file names a port another local process could later take, and the handshake sends the token before the desktop proves who it is; a per-run nonce in the (per-user) endpoint file that the desktop sends first would close that.
- S310: The desktop's household-server mode serves plain HTTP on the LAN, so an AI app's `POST /mcp` bearer token (like the guardian's session cookie) crosses the home network unencrypted. HTTPS for the household server, or a note on the connected-apps screen, would close it.
- S310: `[mcp] allowed_origins` only lets through clients that send an `Origin` without enforcing CORS (for example some desktop apps built on web tech). A browser page on an allowed origin still cannot call `/mcp`: its CORS preflight (`OPTIONS`, no `Authorization`) gets 401 from the bearer guard, and no response carries `Access-Control-Allow-Origin`. If browser-based AI apps are ever meant to connect, `/mcp` needs a CORS layer for the allowed origins that answers preflights before the guard.
- S311: Sign-in connections (`transport = 'oauth'`, no token) are returned by `mcp.connection.list` and can be revoked like any other. S312's connected-apps screen should label them as signed-in apps (no token or setup snippet to show). Their scope never widens after creation (ADR-110): a guardian who wants an app to have more access revokes it and the app signs in again.
- S312: If the guardian closes the create-connection dialog while the create call is still running, the connection is still created but its token is never shown. It lists as "never used" and can be revoked, so nothing leaks; disabling close while creating (or revoking on close) would tidy it.
- S316: The drafts inbox still edits a draft as JSON (`Fields (JSON)`). For document and message drafts (syllabi, letters, digests from Phase 24) a plain text box for `body` would be friendlier; the framework now keeps the edited text (FC2), so only the dialog would change.
- S316: `FlagCards` keeps its old `aiEnabled`/`onExplain` props (unused by `ProgressPage`); S318 replaces them with `<AiAction feature="flag_explainer">`. `ai/settings.rs`'s test that no template is available breaks at the first shipped template and must change in S317 (framework correction F).
- S317: The digest's textbook standing (done so far, planned through last week, behind) is the Progress page's as of today, even when `weekOf` names an earlier week; only `doneThisWeek`, reading, grades and planned time are that week's. A per-week burn-up snapshot would let an older digest state the standing at the time.
- S317: A household with more than 8 active students gets a digest of the first 8 (the input schema's limit). Splitting into two drafts would cover the rest.
- S317: Flags are listed as the Progress page shows them today (at most 3 per child), not the flags that were open during an earlier `weekOf`.
- S317: The Today digest card shows the newest pending digest only; once it is accepted or discarded the card offers to write a new one, even for the same week (a second run stores a second draft; D2 is never cached).
- S318: The pseudonymizer skips a label set when the text to send already looks like one, case-insensitively (`(?i)\b(Student|Parent|Teacher|Household)\s+[a-z]{1,2}\b`), so plain template wording such as "the parent in plain words" or "a student is…" switches every name to "Learner A". Fixture answers written with "Student A" then come back unrestored (with "Check names"). The flag explainer's template was reworded; a shared test that no shipped template body matches any label set's pattern would catch this for the later steps, or the check could look only for a capital label letter.
- S318: `lifecycle::list` (used for the explainer's "other open flags") also re-activates flags whose snooze has run out, as the Progress page does on every view. That is the flag lifecycle's own housekeeping, not an AI change, but it means an explainer run can be the moment an expired snooze is cleared.
- S318: When "Explain (AI)" finishes, its "Draft ready… Open the drafts inbox" line sits inside the flag card's button row (AiAction renders it under its own button), so on a wide card the line sits between "Explain (AI)" and "Snooze". Cosmetic; an AiAction `status` slot outside the row would tidy it.
- S318: Every flag card's "Explain (AI)" button has the same accessible name, while "Snooze" and "Dismiss" add the flag's title in visually hidden text. `<AiAction>` has no way to add a hidden suffix to its label; an optional `srLabel` (or `aria-describedby`) prop would let screen-reader users tell the cards' explain buttons apart.
- S319: For textbook and course flags the playbook finds a session to shorten or move only when the block is linked to one of the child's assignments in that course. A course block linked only to a lesson, or not linked at all (like the fixture household's "Math" block), is not found, so "Smaller chunks" and "A short break" are not offered for it. Matching by the student's category or by a lesson in the course would find more sessions.
- S319: Accepted review assignments use category "Practice". Once the guardian grades one, it counts as a practice item in the C charts and in `practice_test_gap`, like any practice the guardian adds by hand; review work could get its own category if those charts should leave it out.
- S319: A flag whose textbook or course has since been deleted makes the playbook answer NotFound ("textbook"/"course not found") rather than "nothing to draft"; the flag itself is resolved at the next nightly check.
- S321: The gateway's text normalization (`ai::pseudo::normalize`) folds typographic dashes and backticks to ASCII in everything sent, so a fenced JSON placeholder reaches the model as `'''json … '''` rather than a Markdown code fence, and "Nov 16–20" as "Nov 16-20". Harmless for the mock; worth checking against real models in the S344 evals (an exemption for the fences the template renderer itself writes would keep them intact).
- S321: The textbook card's pace slider runs 2 to 6 while a textbook's pace may be 1 to 14; the syllabus uses the slider's value, so a book saved at pace 8 is planned at 6 once the slider is touched. The slider range is the mockup's; a wider range or a typed pace would match the stored one.
- S321: A very large book (hundreds of sections with long titles) could push the syllabus document's `weeks` data near the 256 KB draft limit. `create_all` refuses it with an error rather than failing silently; a cap on titles per week (or a shorter week entry) would let such books still get a syllabus.
- S322: The week plan's changes are not checked for overlaps with what is already planned or with each other (the prompt asks the model to avoid them; the planner's conflict markers show any after accept). A code-side overlap warning on the draft (a `meta.warnings` code with an inbox string) would catch a careless answer before accept.
- S322: "Plan with AI" drafts for the week on screen when it is ahead; browsing more than eight weeks ahead and pressing it gets the server's "Pick a week no more than 8 weeks ahead". Disabling the button (the `disabled` prop) for such weeks would say so before the click.
- S323: The catch-up plan's "caught up by" date is when the behind sections are done at the chosen extra sessions a week; it assumes the regular weekly work on later sections carries on alongside (the plan assigns only the behind sections). The burn-up keeps adding planned sections each week, so the B2 chart reaches zero behind only if that regular work also keeps pace. Saying so in the plan document, or offering an option that pauses new sections, would make the date's meaning plain.
- S323: The catch-up plan offers the school days of the term that contains today, while the plan starts next Monday. If a new term with different school days begins in between, the offered days follow the old term (the dates still match what `assignments.generateCommit` produces). Reading the term that contains the start date would follow the new one.
- S324: The project planner sends only the idea and the calendar (Settings → AI promises "Project idea and calendar only"), so the model never sees what is already planned in the range and its sessions can land on existing blocks (the planner shows the overlap after accept). A code-side check against `conflicts::all_occurrences` (a `meta.warnings` code, or refusing a session that overlaps a block in any chosen student's lane) would catch it before accept.
- S324: The gateway masks any household member's name wherever it appears as a word, so in the test household (co-teacher "Co") the shared "Co-op" category reaches the model as "Teacher B-op" (restored in the answer). A real family member whose name is also a common word or a label part (June, Rose, Mark) is masked the same way in titles and labels; harmless for the drafts, but it can confuse a model.
- S324: A project may start today, and today's day ref is offered like any other, so a session the model puts earlier today (or two sessions it puts at overlapping times) becomes a block in the past (or an overlap) once accepted. The guardian sees the times in the draft; refusing a start before now and sessions that overlap each other in the mapper would catch it before accept.
- S325: The unit study sends at most 8 of the chosen students' courses (the first student's first, by title) and each course's latest 12 units; a family with more courses gets no unit links for the rest, silently. Saying so in the dialog, or letting the guardian pick the courses, would make it plain.
- S325: The server accepts any household book for a unit study (title and authors only), while the dialog lists only reading books; a textbook's title would work too if a later screen offers it.
- S325: When a unit-linked activity goes to two or more students, the drafts inbox shows one line per lesson draft with the same title ("Scale a ship") and no student, so the guardian can't tell them apart before accepting. Showing the student's name on `lessons`/`create` draft lines (or a per-draft `meta.summary` the inbox reads for non-batch drafts) would make it plain.
- S326: The outing planner drafts one portfolio page per student with the same caption, and the drafts inbox shows each page's caption with no student (as with S325's lesson drafts), so the guardian can't tell whose page is whose before accepting. Showing the student's name on `portfolio`/`create` draft lines would make it plain.
- S326: `portfolio.star` accepts any `onDate`, so a page for an outing still ahead can be filed before the outing if the guardian accepts it early; the inbox says "For after the outing on …" but accept doesn't refuse it (planning C16 chose no new accept rule). Hiding the Accept button until `meta.afterDate` has passed, or refusing a future-dated AI note page, would close it.
- S327: The drafts inbox shows an `assignments`/`create` draft by its title only, so a practice set's problems are readable before accepting only on the answer sheet's "Show text" (which lists each problem with its answer) or in the Edit dialog's JSON. Showing an assignment draft's item labels under "Show text" would make the set itself plain.
- S327: `round` counts only discarded runs (materials C8), so asking for practice on a section again after accepting a set is the same prompt, a cache hit, and (the accepted drafts no longer pending) stores the same problems again as new drafts. A guardian who wants more practice after accepting gets a duplicate set until they discard one. Counting accepted runs too for `practice_set` (but not for S329's chapter prompts) would give fresh material.
- S327: The answer sheet is a document draft the guardian can read, edit and copy, but it can't be printed until S333's `draft.pdf`.
- S328: The drafts inbox doesn't show a spaced review quiz's `meta.sections` and `meta.spacing` (which sections are in it and the interval that made each due), so the guardian sees only the quiz's title and the answer sheet. A line such as "Reviews 1.1 (7 days after done), 1.2 (2 days)" on the draft would make the schedule visible.
- S328: Nothing records that a section's review was given, so the same sections stay due for the whole 7-day window. Asking again the same week is the same prompt; while the quiz is pending it is a cache hit returning it, but after it is accepted the cache hit stores the same quiz again as new drafts (as with S327's practice sets). Recording the review (or counting accepted runs in `round`) would move the schedule on.
- S328: The quiz is due on the next school day after the day it was drafted; if the guardian accepts it later, the due date can already be past (materials C16 keeps it editable and never re-dates it silently).
- S334 (review): The writing feedback input schema caps a rubric level's points at 1,000,000, but `rubric.save` sets no upper limit, so a rubric with a larger level fails the gateway's input check (an `invalid_input` refusal, not a draft). Capping points in `rubric.save` to match would keep the two consistent.
- S334 (review): A connected-app (MCP) feedback draft with a suggested score but no points possible shows no score line in the drafts inbox; only the writing feedback path always has a total from the rubric.
- S334 (review): The quote check's `norm` does not apply Unicode NFC normalization (`hearth-api` has no `unicode-normalization` dependency), so a quote whose accents are composed differently from the work (rare in browser-typed text) gets a false `quote_not_in_work` warning.
- S335 (review): The review page's "Read answers from photos (AI)" sends only `{submissionId}`, and a submission with more than 6 readable photos is refused ("Pick at most 6 photos"), but the page has no way to pick photos (`attachmentIds`), so such work can't be read at all. A photo picker on the answers card (or reading the first 6 and warning) would close the gap.
- S335 (review): `submission.recordAnswers` gives the result to attempt 1 when it is still `unchecked`. For work that was returned and turned in again with the problem still blank, attempt 1 belongs to the first turn-in, so the paper answer from the second turn-in is counted as the first try. Updating the latest unchecked attempt of the current turn-in would be more exact.
- S336: A transcription that comes back as plain text (the framework's `fallback: text` path) never reaches the feature's mapper, so it has no `meta.unclear` count and the inbox shows no "Unclear words" pill even when the text has `[?]`. A framework hook that lets a fallback feature add meta to its plain document (as `check_plain_text` lets it refuse one) would count them there too.
- S336: The review page's "Transcribe (AI)" buttons, one per photo, all have the same accessible name (as with S318's "Explain (AI)"), so screen-reader users can't tell which photo each one is for; the same `srLabel` prop on `<AiAction>` (for example "… page 2.jpg") would fix both.
- S336: A transcription is kept as a document in the drafts inbox only; the review page doesn't show it next to its photo, so after accepting, the guardian finds the text under Settings → AI → Drafts inbox (or in the export). Showing kept transcriptions (`data.attachmentId`) under the photo on the review page would put the text where the work is.
- S337: The review page shows "Look for a pattern (AI)" whenever this work has a wrong answer, but the run needs at least 2 wrong answers across the section's turned-in work, so with only one it refuses after the click ("Hearth needs at least 2 wrong answers in …"). Sending the section's wrong-answer count with `submission.get` (or a small read) would let the page hide the button instead.
- S337: A kept misconception note lives only in the drafts inbox (and the export); the review page and the Progress page's B3 map don't show it next to the section it is about.
- S338: The pseudonymizer masks a household member's name inside a hyphenated word: the test Kit's co-teacher is named and logs in as "Co", so "co-op" in a prompt was sent as "Teacher B-op" and "co-op" in an answer raised `possible_real_name`. The S338 agenda tests rename her; masking could treat a hyphenated compound ("co-op") as one word, or skip one- and two-letter names that are common word parts.
- S338: A template that puts a label word before a one- or two-letter word ("the student it is about", "Refer to the student by") silently moves the pseudonymizer to its second label set ("Learner A"), so fixtures written with "Student A" stop restoring. A test over `prompts::BUILTIN` that the first label set stays free in every template body would catch it.
- S338: "Write it in my words (AI)" on the Compliance page, like "View letter", covers every previously enrolled student in one letter; there is no per-student letter picker on the page, although `compliance_letter` and `compliance.generateDocument` both take a `studentId`.
- S339: Report comments a connected app drafts (`hearth_draft_report_comments`) carry only `comments [{courseId, body}]`, which the drafts inbox doesn't show, so the guardian sees only the title before accepting. Hearth's own report comments add `sections` for "Show text"; showing `comments` in the inbox (by course title) would cover both.
- S339: There is still no way to edit a portfolio caption by hand (only a quick note's caption is written, and starring again now fills an empty one). A caption field on the portfolio grid would let the guardian change an AI caption after accepting it.
- S339: "Caption samples (AI)" shows only when some starred submission has no caption; a photo attached to turned-in work is also captioned when the button runs, but an uncaptioned photo alone doesn't show the button (the page can't tell a submission's photo from a note's).
- S339: A caption draft is applied through `portfolio.star`, so if the guardian removes the sample from the portfolio while the draft waits, accepting the draft stars it again (with the caption). Accepting a `portfolio`/`caption` draft could check that the item (`targetId`) is still starred first.
- S339: With "All terms" picked on the portfolio page, "Caption samples (AI)" shows for uncaptioned work in any term, but the run covers only the current term (`terms::pick`), so it can refuse with "Every work sample this term already has a caption". Showing the button only for the picked (or current) term's items would match.
- S340: Ask Hearth cuts every tool list at 40 entries (`truncated: true`), so "how many assignments are overdue this term?" over a long list can only answer "at least 40". A code-computed count, like `hearth_time_totals` for hours, would answer it from the records.
- S340: The design's test household has Eli's "Section 4.3" in `todo`, but the kit's draft submission moves it to `in_progress` (`submissions::get_or_create_draft`); the S340 tests ask for `in_progress`.
- S340: The AI log shows each of Ask Hearth's tool turns as its own `ask_hearth` row but not which tool it called, so the guardian can't see which records a lookup read except through the draft's citations. A tool name on the log row would show it.
- S340: `MAX_LOOKUPS` caps Ask Hearth's tool turns (6), not the tool calls in one turn: a model that asks for many lookups at once runs them all, and each result (up to 24 KB) goes back in the next request, which can outgrow a small local model's context. A per-turn cap (refusing the extra calls as tool errors) would bound it.
- S341: The research explainer runs once per study per prompt version and household (D0, cacheable): after the guardian discards an explanation, "Explain (AI)" on the same study is a cache hit and returns the same text as a new pending draft (the same gap as S331's leveled text).
- S342: The shipped resource pack (`packs/resources/core.json`) sets no `grades` value on any resource; grade levels live only in tags ("K–12", "Elementary", "Multi-grade"), and "Let’s Go Learn" has none, so any grade filter (the resource finder's, and the MCP `hearth_search_library` tool's) leaves it out. Grade labels in the pack would fix it.
- S342: The resource finder's links, names and costs are code's, but each pick's "why" and the closing note are the model's own sentences and are not scanned: a model that writes a URL or a price there puts it in the draft (the guardian still reviews it before anything happens). A check that refuses or strips URLs and `$` amounts in the model's text would close it.
- S343: `pack::import` (`structure.importPack`) deletes a textbook's nodes and inserts the new ones without a transaction, and the new `onlyIfEmpty` check runs just before it: a failure part-way through an import leaves a partial structure, and a quick entry landing between the check and the delete would be replaced. One transaction around the check, the delete and the inserts would close both.
- S343: The last entries of a structure read from a contents page get no last page (nothing after them says where they end), although the book record may know its page count (`book.pages`). Using it as the end of the final entries would fill those ranges.
- S346: The speech model download dialog still offers a model that is already downloading; the server refuses with a Conflict that the dialog shows. Leaving the downloading model out of the list (or marking it "Downloading") would avoid the error.
- S346: A failed speech model download keeps its error in `speech.status` until the guardian retries; a "Dismiss" on the SpeechCard (or clearing it after a set time) would clear it.
- S346: A speech draft's source line reads "On this computer · whisper.cpp on this Hearth" because it reuses the `drafts.local` key; a speech-specific key would read better.
- S346: The SpeechCard "Remove" button deletes a downloaded model without asking (like provider Remove in AI settings); a confirmation would prevent removing a large model by mistake.
- S347: An imported Kokoro folder can't be removed from Settings: `speech.model.remove` removes only whisper.cpp model files, and the design has no remove for voice folders. A later step could let `speech.model.remove` (or a `speech.voice.remove`) delete an installed folder under `<models>/kokoro`, refused on a hosted server like the rest.
- S347: `speech.status` measures each Kokoro folder's size by walking it, on every call. While a whisper.cpp download runs, the Speech card polls every second, so the walk repeats every second too (`espeak-ng-data` has a few hundred files). Keeping the size beside the folder at import, as the `.sha256` sidecar does for models, would avoid it.
- S347: "Try it" on the Speech card plays the clip after the `speech.voice.try` request returns, outside the click's user gesture, so iPad Safari may refuse to play it (the student read-aloud primes its element in the click; this button doesn't). Priming an element in the click, as `useReadAloud` does, would fix it.
- S347: `speech.available` answers `{read: false, listen: false}` for every student until S352. When S352 puts `word_help` and `dictation` behind the student gate, it must compute both from the gate (switches, younger mode, engine ready) so they agree with `helper.status` (overview speech.md correction 7).
- S347: A Kokoro folder with no `voices.txt` gets v0.19's 11 English speaker names by id. sherpa-onnx's multi-language v1.0 folder orders its 53 speakers differently, so without a `voices.txt` its voice labels (and `af_sarah` as the default) point at other speakers. Shipping a `voices.txt` with the bundled folder (S362), or telling v1.0 apart by its `lexicon-us-en.txt` and using its own list, would fix the names.
- S347: A speech engine call whose request is dropped while it waits (the browser leaves the page during a long read) keeps its `started` row in the AI log, as model calls do. A guard that marks the row `cancelled` on drop would close it for both.
- S350: tutor.md correction 8's `concurrent_first_asks` (two `tutor::ask` calls joined on a fresh day: one session, one Conflict, one model request) isn't built, because `MockProvider` has no reply that waits a set time (`Hang` waits for the whole 60 s deadline), so the two asks can't be made to overlap reliably. The paths it covers are tested apart: S349's `concurrent_first_opens_make_one_session` (one session from two opens) and S350's `busy_session_refuses_a_second_ask` (a locked session refuses with Conflict and appends nothing); the cap and the minutes are also checked again under the lock. A `MockReply::Delay(ms, reply)` would let a later step add it.
- S350: With S349's servability rule (gate step 6 counts only models the student's policy allows), a cloud model without the guardian's allowance, or any cloud model on a hosted Hearth, makes the hint tutor unavailable before the gateway: the log says `denied_not_available`, not the gateway's `denied_cloud_not_allowed` / `denied_hosted_consent` (tutor.md S350 test 8). The gateway's own refusals stay as the backstop for a setting changed between the gate and the call. The AI log label "Refused: helper not set up" may read oddly to a guardian who has a cloud model but didn't allow it for student work; a later step could log the policy's reason when every candidate was refused by policy.
- S350 review: `safe::hint` skips a safe hint that contains a text key, so for a key that is an everyday word ("first", "table") the safe hints come in a different order than for other keys. A student who compares the order across problems could guess that the key is a word of the skipped hint. It is a narrow signal; always skipping to `FALLBACK` for such keys, or wording safe hints with no content words, would close it.
- S351: `plain_work` keeps list items as lines but drops their numbers, so a numbered-list draft's "sentences" are its items. The coach's checker treats each line as a sentence, which is the safe direction for the echo and boundary rules.
- S351: The coach's echo rule compares words, not meaning: a rewrite that keeps the student's ideas in new words ("The thunder shook our windows" for "It was very loud") passes when it is one sentence plus a question. The prompt forbids it, the guardian reads every reply, and a meaning check would need a model, while the checkers are code only (ADR-150, ADR-151).
- S351: `tutor.status` doesn't check the draft (too short or too long), so "Ask the writing coach" shows for an empty draft and the refusal comes back in the panel ("Write a little first, then ask the coach."). Passing the saved word count to status would let the button say so up front.
- S351 review: the coach reads the last *saved* draft. Asking right after typing can reach the server before the editor's blur save lands, and in Safari a button press doesn't blur the editor, which leaves the 3 s autosave; the coach may then read the save before. Having `TypedEditor` expose a flush that `HelperPanel` awaits before `tutor.ask` would close it.
- S352: Word help's card shows under the helper row on every portal page (word help is portal-level), not in the assignment page's one-panel slot, so a word card and a hint or quiz panel can be open at once. Folding word help into `AssignmentDetail`'s `open` state on assignment pages would keep one panel at a time there.
- S352: The student's Kokoro read-aloud adds one `read_aloud` turn per piece the web reads (`useReadAloud` splits long text into 400-character pieces, one `speech.speak` each), so reading a long page aloud fills the day session (30 student turns, then a new session) with pieces. One turn per "Hear it" would need the web to say which pieces belong together.
- S352: "Hear it" in the helper row shows only while word help can run (a probed model on this computer), because both are behind the one Read-aloud switch and `helper.status` lists a helper only when it can run. The device voice needs no model; S355's `showReadAloud` preference shows the button without it.
- S352: The younger layout's "What's this word?" works on the current task's steps only; the day tiles and the story card are not tappable for word help.
- S352: Dictation adds the words at the editor's caret when the caret is in it, else at the end of the last line; nothing shows where the words will go before "Add it".
- S358 (gate 25 fix): the younger layout now offers dictation on typed work (ADR-152). With no editor on screen there, "Add it" appends the words to the end of the saved draft, and the child can't see or change the typed text in that layout; only "You said: …" and "Added to your work!" show (a failed save keeps "You said: …" with the error for another "Add it"). `helper.dictate`'s `reading_note` field has no sender (no student-writable reading note exists).
- S352: A practice quiz the student leaves half-done counts its minutes like the others, but it is ended only when the next quiz on that work starts, an answer comes after 30 idle minutes, or the day changes; until then the guardian's list shows it as open.
- S352 review: `helper.quiz.start` checks the 10-a-day quiz count before it takes the session lock, so two starts at the same moment could make an 11th quiz that day. Counting again under the lock, as the tutor does with its cap, would close it.
- S352 review: `helper.flag`'s "at least one helper on" check counts a helper that younger-student mode has turned off, so a younger student whose only enabled helper is hidden by that mode can still send a flag.
- S352 review: the AI log label `aiLog.outcome_denied_daily_count` reads "Refused: daily uses used", following the existing labels' pattern; "Refused: daily limit reached" would read better.
- S352 commit: the first full check run failed with os error 1455 (Windows paging file too small) while linking hearth-mcp tests, a memory problem, not a code one; the rerun with `CARGO_BUILD_JOBS=4` passed. Later steps may need the same limit on this machine.
- S353: The Conversations page shows the newest 200 sessions at most (`tutor.sessions` caps `limit` at 200) and has no "show older"; a household using the helpers daily for a year needs the student or assignment filter to reach older ones. A `before` cursor on `tutor.sessions` would page it.
- S353: `tutor.sessions` works out `helperOff` with one `tutor_off` query per listed session (up to 200 small queries per list); one `LEFT JOIN tutor_off` in the list query would make it one.
- S354: C3 counts every first try the student ever made (`grades::load` reads `item_attempt` with no date), and since S354 `progress.summary` lists each course with first tries, so a course whose only attempts are from an earlier term now appears in the course picker with an empty C1 ("no grades yet") for the chosen range. Filtering first tries by the range (or the term, as the grade flags do) would keep C3 and the picker to the period shown.
- S354: `tutorUsed` follows the per-student hint-tutor switch only (`policy::student_enabled`), not the household switch, so C3 also shows while the guardian has the hint tutor off for the household but still on for the student (where no hint can be asked).
- S355: Hearth has no way to delete a student (only `student.archive`), so `a11y::delete_student` has no caller yet; household delete removes a student's reading preferences through `export/scope.rs` (the key holds the household id). A later step that adds student deletion should call it.
- S355: The drafts inbox's "Edit, then accept" dialog edits a draft's fields as JSON, so voice typing is not offered there (design S355.5 listed "message drafts edit"); it is on the review comment, Quick capture's note and AI compose's "What's it about?". A later step that gives message drafts a plain text editor could add the microphone to it.
- S355: Read-aloud on a translated guardian page still picks an English on-device voice (`useReadAloud` asks for `en`), so a Spanish page is read with an English voice. A later step could pass the page's `lang` to `pickLocal` when `main` has one.
- S355: Like S333's note, any template that contains a label word before a capital letter ("Student A") moves every label in its request to the next set; `translate.md` avoids naming a label for that reason.
- S355: The student portal's phone layout (`phone-head`) has no "Aa" reading-options button (the design puts it only in the desktop/tablet bar and the younger header), so a student on a phone can't change her own display or Hear it button; her guardian can, in Settings → Students.
- S356: With a cloud model and no allowance, a student helper is refused by the gate as `denied_not_available` (not servable for her), so the AI log row doesn't say the cloud was the reason; only a call that passes the gate and then carries a higher class (word help's page sentence, D1) logs the gateway's `denied_cloud_not_allowed`. A gate outcome naming the cloud when the only route is a cloud model without an allowance would tell the guardian why.
- S356: Word help on a cloud model the guardian chose for it (D0) passes the gate, but a page sentence makes the call D1; without a D1 allowance the gateway refuses that call, so the same word is explained without the sentence and gets "The helper can't answer right now" with it. Dropping the sentence (and sending the D0 call) when the policy refuses D1 would keep word help working there.
- S357: The student's My work page lists only overdue work, work due today and work due by Sunday (`MyWork.tsx` `groupWork`). Work whose first due day is next week (for example a section generated on a Saturday for Monday to Friday) is not listed there at all until the week turns, so a child can't start it early from My work. A later step could add a "Coming up" section for open work due after this week.
- S357: `e2e/global-setup.ts` builds `web/dist` only when the folder is missing, so a stale bundle from an earlier build can hide web changes from the Playwright suite (pre-existing; the S357 design left `global-setup.ts` unchanged). Rebuilding when any file under `web/src` is newer than `web/dist/index.html` would keep the e2e run honest.
- S358: Hint replies are screened only against the selected problem's key (ADR-150), so a hint thread for one problem can still state another open problem's answer if the student types that problem in.
- ADR-160 (DNS rebinding fix): the S247 and S258 notes on `hearth_http` and private addresses are closed for a hosted Hearth: there it reaches public internet addresses only (guarded resolver, literal addresses refused), from `hearth_init` too. On a desktop or self-hosted Hearth a guardian-approved `net:` grant may still name a private address or a name that resolves to one, by design (the household's own network). Also checked: CalDAV (`calendar/caldav.rs`, follows redirects) is operator-only on a hosted Hearth (`HOSTED_OPERATOR_ONLY`), and Open Library (`books/openlibrary.rs`) and the program feed use fixed hosts, so none is a household-driven request to the server's network; they keep their ordinary clients. Each hosted client still honours the system proxy settings, under which the proxy does the name lookups (PRIVACY_NOTES §7).
