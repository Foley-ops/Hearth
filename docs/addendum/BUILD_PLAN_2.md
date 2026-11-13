# BUILD PLAN 2 — plugins, progress analytics, AI and MCP

Start this plan only after `docs/BUILD_PLAN.md` is complete (S232 done, v0.5.0 tagged). Same rules as BUILD_PLAN.md ("Rules for every step"), plus:

- Read `docs/addendum/IDEA_ADDENDUM.md` before S233 and at every phase gate. Answer IDEA.md questions 1–10 **and** addendum questions 11–15.
- Specs: `PLUGIN_API.md` (Phase 20), `PROGRESS_ANALYTICS.md` (Phase 21), `AI_INTEGRATION.md` (Phases 22–25). Mockups: `docs/design/mockups/Progress.dc.html`, `StudentProgress.dc.html`, `AISettings.dc.html`.
- Track progress in `docs/addendum/PROGRESS_2.md`.
- Tests never call a real model or the live network. Use the mock model provider (S288) and fixtures.

---

## Phase 19 — Handoff check

### S233 · Confirm the starting point
**Do:** Verify `v0.5.0` exists, `scripts/check.sh` passes with `CHECK_E2E=1`, and `docs/PROGRESS.md` shows S232 done. Copy `docs/addendum/` files into place if not already there.
**Check:** All checks pass; note the commit hash in PROGRESS_2.md.

### S234 · Inventory existing plugin code
**Do:** List what S205–S207 and S225–S226 built (types, files, commands, tests) in PROGRESS_2.md under "Plugin inventory", and mark each item "keep", "change" or "replace" against `PLUGIN_API.md`.
**Check:** Inventory written.

### S235 · Deferred review
**Do:** Re-read `docs/DEFERRED.md`; mark items that block this plan (none should) and items this plan resolves.
**Check:** Notes written.

### S236 · Phase gate 19
**Do:** Read `IDEA_ADDENDUM.md`; answer questions 1–15.
**Check:** All yes.

---

## Phase 20 — Plugin API v1

### S237 · Manifest schema
**Do:** Add `crates/hearth-core/schemas/plugin/v1/manifest.schema.json` from PLUGIN_API §3; validator rejects unknown keys, bad ids and versions.
**Check:** Schema tests with valid and invalid fixtures.

### S238 · Content file schemas
**Do:** Add schemas for every `provides` file in §5.
**Check:** One valid and one invalid fixture per schema.

### S239 · Package reader
**Do:** Read `.hpack` zips with the §2 layout; size limits (50 MB package, 64 KB icon); reject path traversal.
**Check:** Tests include a zip with `../` paths (rejected).

### S240 · Namespacing
**Do:** Prefix every pack-provided id with the plugin id; add `source_pack_id` where missing; migrate existing pack data.
**Check:** Migration test on a v0.5 fixture DB.

### S241 · Disable, uninstall, update semantics
**Do:** Implement §4 exactly, including the uninstall summary and capability re-approval on update.
**Check:** Tests for each path; user data survives uninstall.

### S242 · Signing
**Do:** `hearth-cli plugin sign/verify`; installer verifies `SIGNATURE`; unsigned requires override.
**Check:** Tests: tampered file fails verification.

### S243 · Host runtime limits
**Do:** Conform the Extism host to §6: per-call instance, WASI off except clocks, limits from manifest capped by host maxima.
**Check:** Tests: a module that loops forever is stopped at the timeout.

### S244 · Host functions: query and draft
**Do:** Implement `hearth_query` and `hearth_draft` with capability checks; drafts go to the drafts inbox (S245).
**Check:** Tests: missing capability → denied and logged.

### S245 · Drafts inbox (shared)
**Do:** Core `draft` service and table (use `ai_draft` from AI_INTEGRATION §8, with `source` = `plugin` or `ai`); accept applies through normal commands; discard; list.
**Check:** Tests: accepting a schedule draft creates the block.

### S246 · Host functions: storage, http, log, now
**Do:** Implement the remaining host functions from §6 (`hearth_ai_complete` comes in Phase 22).
**Check:** Tests: `net:` only reaches listed hosts (local test server).

### S247 · Events bus
**Do:** Emit the §7 events from core services; deliver to subscribed plugins asynchronously, at least once, ordered per plugin, with pause after 5 failures.
**Check:** Tests with a recording plugin fixture.

### S248 · Declarative UI renderer
**Do:** Web components that render UI documents (§8) with the shared UI kit; reject unknown block types.
**Check:** Component tests for every block type; axe passes.

### S249 · UI slots
**Do:** Wire slots: plugin sidebar page, Today card, Progress report (after Phase 21, stub now), guardian student tab.
**Check:** Component tests with a fixture plugin.

### S250 · Actions
**Do:** Plugin actions as buttons with optional confirm; results as toast, drafts or download.
**Check:** Component and core tests.

### S251 · Install screen
**Do:** Shows publisher, signature status, capabilities in plain words (student-data capabilities highlighted), and requested events.
**Check:** Component test.

### S252 · Audit log and kill switch
**Do:** Log every host call; global kill switch and per-plugin pause in Settings → Plugins.
**Check:** Tests.

### S253 · Developer CLI
**Do:** `hearth-cli plugin new|validate|test|pack|sign` per §11 with a Rust PDK template.
**Check:** `plugin new` → `pack` → install round trip in a test.

### S254 · Example: faith pack to v1
**Do:** Bring `org.hearth.example.faith` to the v1 manifest and schemas.
**Check:** Validates and installs.

### S255 · Example: reading report
**Do:** Replace S226's example with `org.hearth.example.reading-report` per §12.
**Check:** Installs; report renders from the fixture household.

### S256 · Example: spaced review
**Do:** `org.hearth.example.spaced-review` per §12, using `hearth_draft`.
**Check:** Finishing a section creates two pending review drafts.

### S257 · Plugin docs for developers
**Do:** `docs/PLUGIN_DEVELOPERS.md` generated from PLUGIN_API.md plus the CLI walkthrough.
**Check:** File exists.

### S258 · Phase gate 20
**Do:** Answer questions 1–15 (15 with care).
**Check:** All yes.

---

## Phase 21 — Progress analytics

### S259 · Event capture: assignments
**Do:** Migration for `assignment_event`; record opened, started, submitted, graded, returned.
**Check:** Tests.

### S260 · Event capture: active time
**Do:** `work_time` table; portal heartbeat every 30 s while visible with input in the last 2 minutes; server aggregates per day.
**Check:** Component test with fake timers; core aggregation test.

### S261 · Event capture: first-try correctness
**Do:** `item_attempt` with `attempt_no` and `assisted`; written by auto-check.
**Check:** Tests.

### S262 · Event capture: sections and blocks
**Do:** `structure_event` and `block_status_event`.
**Check:** Tests.

### S263 · Analytics module skeleton
**Do:** `hearth-core/src/analytics/` with pure functions over plain structs; `metric_snapshot` cache table.
**Check:** Compiles; one trivial test.

### S264 · Robust statistics helpers
**Do:** Median, MAD, percentile, rolling median, EWMA, one-sided CUSUM, Theil–Sen slope with a bootstrap 90% interval (seeded RNG).
**Check:** Table tests against hand-computed values.

### S265 · Metrics A1–A3 (reading)
**Do:** Per PROGRESS_ANALYTICS §3.
**Check:** Fixture tests.

### S266 · Metrics B1–B3 (textbooks)
**Do:** Per §3, including the burn-up projection interval.
**Check:** Fixture tests.

### S267 · Metrics C1–C3 (grades)
**Do:** Per §3; mastery mapped to percent only for plotting.
**Check:** Fixture tests.

### S268 · Metrics D1–D2 and E1
**Do:** Per §3.
**Check:** Fixture tests.

### S269 · Flag rules
**Do:** Every rule in §4 with defaults stored per household; each flag stores the rule, numbers and thresholds used.
**Check:** For each rule: fires, does not fire, insufficient data.

### S270 · Flag lifecycle
**Do:** Nightly job and on-demand compute; dismiss and snooze; max three active per student shown.
**Check:** Tests.

### S271 · Progress commands
**Do:** `progress.summary`, `progress.metric`, `progress.flags`, `progress.dismissFlag`, `progress.settings.get/set` (guardian); `progress.studentView` (student, when enabled).
**Check:** Authorization matrix updated and passing.

### S272 · Chart library choice
**Do:** Pick one small charting library; record the ADR; wrap it in `LineChart`, `BarChart`, `DotTimeline`, `Heatmap`, `BurnUp` that take tokens and always render a data table.
**Check:** Component tests with axe.

### S273 · Progress page shell
**Do:** `/progress` with nav item between Gradebook and Books; student toggle; range picker; layout per `Progress.dc.html`.
**Check:** Component test.

### S274 · Flag cards
**Do:** Finding, numbers, open chart, dismiss, snooze; "Explain" hidden until AI is on.
**Check:** Component test.

### S275 · Reading charts
**Do:** A1 and A2 cards with "What am I looking at?" text.
**Check:** Component tests with fixtures.

### S276 · Textbook charts
**Do:** B1 (book picker), B2, B3 cards.
**Check:** Component tests.

### S277 · Grade charts
**Do:** C1 (course picker, category shapes, EWMA, band), C2, C3 (shown only once the tutor exists).
**Check:** Component tests.

### S278 · Habits chart
**Do:** D1 card.
**Check:** Component test.

### S279 · Exports
**Do:** CSV per chart; include selected charts in the portfolio PDF.
**Check:** Tests.

### S280 · Student progress view
**Do:** `/student/progress` per §6 and `StudentProgress.dc.html`; younger-student variant; guardian toggles in Settings → Students.
**Check:** Component tests; hidden when disabled.

### S281 · Today integration
**Do:** Top flag per student appears in Today's "Needs you".
**Check:** Component test.

### S282 · Plugin slot
**Do:** Enable the `progress.report` slot from S249.
**Check:** Reading-report plugin renders on /progress.

### S283 · Seed data for demo
**Do:** Extend `seed --demo` with a term of realistic history so every chart and at least three flags show.
**Check:** Seed runs; `/progress` shows three flags for the demo.

### S284 · Analytics end-to-end
**Do:** E2E: open /progress, switch student, dismiss a flag, export CSV.
**Check:** Playwright passes.

### S285 · Phase gate 21 and v0.6.0
**Do:** Answer 1–15 (14 with care); tag `v0.6.0`.
**Check:** All yes; tag exists.

---

## Phase 22 — Model gateway

### S286 · AI tables
**Do:** Migration with the tables in AI_INTEGRATION §8.
**Check:** Migration test.

### S287 · Provider trait
**Do:** `ai::Provider` trait: chat (streaming), structured output, tool calls, image input; error types.
**Check:** Compiles; doc tests.

### S288 · Mock provider
**Do:** Deterministic mock that returns fixtures by prompt key, can simulate invalid JSON, timeouts and refusals.
**Check:** Tests.

### S289 · OpenAI-compatible adapter
**Do:** Chat Completions with streaming, tools, JSON-schema response format, images; base URL configurable.
**Check:** Tests against a local fake server replaying recorded responses.

### S290 · Anthropic adapter
**Do:** Messages API with streaming, tools, structured output, images.
**Check:** Tests against a local fake server.

### S291 · Secrets
**Do:** Store API keys in the OS keychain on desktop and encrypted at rest on servers; never in config files or logs.
**Check:** Test: the key never appears in logs or exports.

### S292 · Capability probe
**Do:** For each configured model: tool call, JSON-schema output, image input, context length; store in `ai_model.caps_json`.
**Check:** Tests with the mock provider simulating each capability missing.

### S293 · Data classes and policy
**Do:** Feature registry with data class, tier, required caps; policy check per AI_INTEGRATION §2 (D3 never to cloud).
**Check:** Table tests of allow/deny.

### S294 · Pseudonymization
**Do:** Replace names with "Student A/B", birthdates with ages; scan free text for household names and addresses; reverse-map in outputs.
**Check:** Tests: no real name reaches the mock provider.

### S295 · Router
**Do:** Choose provider per §4.2 with fallbacks; streaming to the UI.
**Check:** Tests.

### S296 · Validation and repair
**Do:** Validate outputs against JSON Schema; one repair retry with the error; fallback per feature.
**Check:** Tests with mock invalid JSON.

### S297 · Prompt templates
**Do:** Loader for `packs/ai/prompts/*.md` (front matter + body) with input/output schemas; versioning.
**Check:** Tests.

### S298 · Cache, budget, log
**Do:** `ai_cache` by input hash; monthly budget per cloud provider; `ai_call_log` for every call.
**Check:** Tests: budget exceeded → `Unavailable` with a clear message.

### S299 · Plugin host function `hearth_ai_complete`
**Do:** Implement per PLUGIN_API §6 through the router and policy.
**Check:** Tests: plugin without `ai:complete` is denied.

### S300 · AI settings screens
**Do:** Settings → AI: Providers, Features, Students, Connected AI apps (MCP list stub until Phase 23), per `AISettings.dc.html`.
**Check:** Component tests.

### S301 · Drafts inbox UI and AI log UI
**Do:** Inbox with Accept / Edit / Discard and provenance; AI log with filters and export.
**Check:** Component tests.

### S302 · Phase gate 22
**Do:** Answer 1–15 (11–13 with care).
**Check:** All yes.

---

## Phase 23 — MCP server

### S303 · Command annotations
**Do:** Add the `mcp` annotation to the command macro; annotate commands per AI_INTEGRATION §3.4.
**Check:** Test lists exposed commands and their schemas.

### S304 · MCP crate
**Do:** `crates/hearth-mcp` using `rmcp` (pinned) behind an internal trait; target protocol 2026-07-28; answer 2025-11-25 clients where the SDK allows. Record versions in DECISIONS.md.
**Check:** Builds.

### S305 · Tools from the registry
**Do:** Generate `tools/list` (deterministic order) and `tools/call` from annotations; map errors to tool execution errors.
**Check:** Tests call each read tool against the fixture household.

### S306 · Resources and prompts
**Do:** Resources and prompts from §3.4.
**Check:** Tests.

### S307 · Draft tools
**Do:** Draft-scope tools create drafts in the inbox; never apply.
**Check:** Tests: a draft tool never changes live data.

### S308 · Connections and tokens
**Do:** `mcp_connection` create/revoke; token hashing; scopes `read`, `draft`, `admin`; expiry.
**Check:** Tests: revoked or expired tokens rejected; students cannot create connections.

### S309 · stdio transport
**Do:** `hearth-mcp --household <id>` binary connecting to the running desktop app over a local socket with a connection token.
**Check:** Integration test with the SDK's client over stdio.

### S310 · Streamable HTTP transport
**Do:** Stateless `POST /mcp` on the server with bearer auth and Origin validation (403 on bad origin).
**Check:** Integration test with the SDK's HTTP client.

### S311 · Hosted-mode authorization
**Do:** OAuth 2.1 per the MCP authorization spec for the hosted mode; behind config; log the authorization-server setup in DEFERRED.md.
**Check:** Tests with a local test authorization server.

### S312 · Connected AI apps UI
**Do:** Create connection (shows token or setup snippet once), scope picker, last used, revoke.
**Check:** Component test.

### S313 · AI log for MCP calls
**Do:** Every MCP call logged with app, tool, data class, outcome.
**Check:** Test.

### S314 · Conformance
**Do:** Run the SDK/inspector conformance checks available for 2026-07-28 in CI (offline).
**Check:** Passes or gaps logged in DEFERRED.md.

### S315 · Phase gate 23
**Do:** Answer 1–15.
**Check:** All yes.

---

## Phase 24 — Guardian AI features

Each feature step: write its prompt template and schemas, its context builder (minimal records), its UI entry point, fixtures for the mock provider, and a test that the output lands in the drafts inbox. Feature keys match AI_INTEGRATION §5.

### S316 · Feature framework
**Do:** Shared `AiFeature` trait (key, class, tier, caps, context builder, template, output → draft mapper) and a UI "AI action" button component that appears only when the feature is enabled.
**Check:** Tests with a dummy feature.

### S317 · Weekly progress digest
**Do:** From `progress.summary` and flags; overnight job; Today card link.
**Check:** Fixture test.

### S318 · Flag explainer
**Do:** "Explain" on flag cards.
**Check:** Fixture test.

### S319 · Struggle playbook
**Do:** Suggestions tied to the flag type (retrieval practice, spacing, smaller chunks, representation change, placement check, rest); each suggestion can become a draft assignment or schedule change.
**Check:** Fixture test.

### S320 · Mastery gap review
**Do:** From B3 weak sections → review plan draft.
**Check:** Fixture test.

### S321 · Syllabus / scope and sequence
**Do:** From textbook structure + term + pace → syllabus draft (document + optional schedule draft).
**Check:** Fixture test.

### S322 · Week plan draft
**Do:** Proposes next week's blocks as a diff on the week planner.
**Check:** Fixture test; accepting applies the diff.

### S323 · Catch-up plan
**Do:** From "behind plan" flag → spread-out plan draft.
**Check:** Fixture test.

### S324 · Project planner
**Do:** Idea → milestones, materials, subject mapping, scheduled blocks (draft).
**Check:** Fixture test.

### S325 · Unit study builder
**Do:** Theme or book → cross-subject unit draft.
**Check:** Fixture test.

### S326 · Outing planner
**Do:** Outing → goals, prep reading, narration prompt, portfolio page draft.
**Check:** Fixture test.

### S327 · Practice sets
**Do:** Original practice "like section X" with a check that no generated item matches stored structure titles or known book text (none is stored; check against the request only).
**Check:** Fixture test.

### S328 · Spaced review quizzes
**Do:** Mixed review from past sections on a spacing schedule.
**Check:** Fixture test.

### S329 · Comprehension questions and narration prompts
**Do:** Per book chapter; cached by input hash.
**Check:** Fixture test; second request hits the cache.

### S330 · Rubrics
**Do:** Rubric draft for an assignment; saved as reusable.
**Check:** Fixture test.

### S331 · Leveled text, scaffolds, decodable text
**Do:** Three features sharing a text-transform framework.
**Check:** Fixture tests.

### S332 · Vocabulary and flashcards
**Do:** With spaced-review scheduling.
**Check:** Fixture test.

### S333 · Interest-based word problems and printable worksheets
**Do:** Interests set by the guardian per student; printable PDF.
**Check:** Fixture tests.

### S334 · Writing feedback with suggested score
**Do:** Rubric-aligned comments with evidence quotes and per-criterion suggested scores; the grade field stays empty until the guardian sets it.
**Check:** Fixture test; grade never auto-filled.

### S335 · Photo answer reading
**Do:** Vision feature: extract final answers with confidence; low confidence → guardian.
**Check:** Fixture test with sample images.

### S336 · Handwriting transcription
**Do:** Vision feature: page → text for review.
**Check:** Fixture test.

### S337 · Misconception finder
**Do:** From wrong answers in a section → named pattern with examples.
**Check:** Fixture test.

### S338 · Messages and documents
**Do:** Email/message drafts; compliance letter drafts (pack templates only); co-op agendas.
**Check:** Fixture tests; compliance draft refuses to add requirements not in the pack.

### S339 · Report-card comments, portfolio captions, term narrative, transcript descriptions
**Do:** Four features sharing context builders.
**Check:** Fixture tests.

### S340 · Ask Hearth
**Do:** Q&A over the household's data using read tools in-process; answers cite records.
**Check:** Fixture test with tool calls through the mock.

### S341 · Compliance Q&A and research explainer
**Do:** Pack-grounded answers with citations; "not in the pack" otherwise. Plain-language study summaries.
**Check:** Fixture tests.

### S342 · Resource finder
**Do:** Search the materials directory by topic, grade and budget.
**Check:** Fixture test.

### S343 · Table-of-contents to structure
**Do:** Vision feature producing a structure draft (structure only).
**Check:** Fixture test; output passes the structure-pack no-content check.

### S344 · Evals CLI
**Do:** `hearth-cli ai eval <feature> --provider <id>` using golden fixtures; reports schema validity and rubric checks. Never runs in CI against real providers.
**Check:** Runs against the mock.

### S345 · Phase gate 24 and v0.7.0
**Do:** Answer 1–15; tag `v0.7.0`.
**Check:** All yes; tag exists.

---

## Phase 25 — Student AI, speech and accessibility

### S346 · Speech-to-text service
**Do:** whisper.cpp integration behind a `Stt` trait (sidecar binary on desktop; optional on server); model download is a guardian action.
**Check:** Test with a short fixture audio file (skipped with a DEFERRED note if the binary cannot be built in CI).

### S347 · Text-to-speech service
**Do:** Kokoro behind a `Tts` trait, browser speech synthesis fallback.
**Check:** Test with the fallback; optional local test.

### S348 · Narration transcription and voice logging
**Do:** Transcribe narrations to text drafts; voice activity log → proposed done blocks.
**Check:** Fixture tests.

### S349 · Tutor session model
**Do:** `tutor_session` table; per-student settings; daily minute caps; no tutor during assessments.
**Check:** Tests.

### S350 · Hint tutor
**Do:** Hint-only prompt with the answer key supplied privately; output checker blocks messages containing the final answer (normalized compare from S122); hint cap per problem.
**Check:** Tests: mock returns the answer → blocked and replaced with a safe hint.

### S351 · Writing coach
**Do:** Question-only coaching; checker blocks rewrites longer than one sentence of the student's text.
**Check:** Tests.

### S352 · Read-aloud, word help, practice quiz, dictation
**Do:** Student features in the web and tablet portals per AI_INTEGRATION §5.7.
**Check:** Component tests at tablet and desktop viewports.

### S353 · Guardian transcript viewer
**Do:** Every tutor session readable by the guardian; flags on blocked outputs.
**Check:** Component test.

### S354 · Assisted flag in analytics
**Do:** Mark `item_attempt.assisted`; enable C3 and the crutch-pattern flag.
**Check:** Fixture test.

### S355 · Accessibility features
**Do:** Read-aloud for any page, dictation, dyslexia-friendly display, translation of guardian-facing pages.
**Check:** Component tests; axe passes.

### S356 · Student AI authorization sweep
**Do:** Matrix: students reach only their own tutor sessions and enabled features; never MCP, never drafts, never other students.
**Check:** Matrix passes.

### S357 · Student AI end-to-end
**Do:** E2E at tablet viewport with the mock: ask for help, get a hint, try to extract the answer (blocked), finish; guardian sees the transcript.
**Check:** Playwright passes.

### S358 · Phase gate 25
**Do:** Answer 1–15 (12 and 13 with care).
**Check:** All yes.

---

## Phase 26 — Release

### S359 · Docs
**Do:** Update USER_GUIDE.md (Progress, AI, plugins, connecting an AI app), PLUGIN_DEVELOPERS.md, and FEED_OPERATIONS.md if touched.
**Check:** Files updated.

### S360 · Privacy review notes
**Do:** `docs/PRIVACY_NOTES.md`: data classes, what leaves the machine per feature, hosted-mode consent flows; add legal review to DEFERRED.md.
**Check:** File exists.

### S361 · Full check
**Do:** `CHECK_E2E=1 scripts/check.sh`; compare new screens with their mockups.
**Check:** All pass.

### S362 · Release v0.8.0
**Do:** Final drift checklist 1–15; release notes; tag `v0.8.0`; final summary in PROGRESS_2.md.
**Check:** Tag exists.
