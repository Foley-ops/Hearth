# PROGRESS 2 (addendum)

Update after every step: tick the box, add the commit hash. At each phase gate, answer IDEA.md questions 1–10 and IDEA_ADDENDUM.md questions 11–15.

**Current step:** S233

## Starting point (S233)

v0.5.0 = `2a06d69` (S232 done in docs/PROGRESS.md). Addendum docs committed in `1753d25`. At `1753d25`, `CHECK_E2E=1 scripts/check.sh` passes: 214 Rust tests, 153 component tests, 14 Playwright specs.

## Plugin inventory (S234)

(fill in)

## Steps


### Phase 19 — Handoff check

- [ ] S233 · Confirm the starting point
- [ ] S234 · Inventory existing plugin code
- [ ] S235 · Deferred review
- [ ] S236 · Phase gate 19

### Phase 20 — Plugin API v1

- [ ] S237 · Manifest schema
- [ ] S238 · Content file schemas
- [ ] S239 · Package reader
- [ ] S240 · Namespacing
- [ ] S241 · Disable, uninstall, update semantics
- [ ] S242 · Signing
- [ ] S243 · Host runtime limits
- [ ] S244 · Host functions: query and draft
- [ ] S245 · Drafts inbox (shared)
- [ ] S246 · Host functions: storage, http, log, now
- [ ] S247 · Events bus
- [ ] S248 · Declarative UI renderer
- [ ] S249 · UI slots
- [ ] S250 · Actions
- [ ] S251 · Install screen
- [ ] S252 · Audit log and kill switch
- [ ] S253 · Developer CLI
- [ ] S254 · Example: faith pack to v1
- [ ] S255 · Example: reading report
- [ ] S256 · Example: spaced review
- [ ] S257 · Plugin docs for developers
- [ ] S258 · Phase gate 20

### Phase 21 — Progress analytics

- [ ] S259 · Event capture: assignments
- [ ] S260 · Event capture: active time
- [ ] S261 · Event capture: first-try correctness
- [ ] S262 · Event capture: sections and blocks
- [ ] S263 · Analytics module skeleton
- [ ] S264 · Robust statistics helpers
- [ ] S265 · Metrics A1–A3 (reading)
- [ ] S266 · Metrics B1–B3 (textbooks)
- [ ] S267 · Metrics C1–C3 (grades)
- [ ] S268 · Metrics D1–D2 and E1
- [ ] S269 · Flag rules
- [ ] S270 · Flag lifecycle
- [ ] S271 · Progress commands
- [ ] S272 · Chart library choice
- [ ] S273 · Progress page shell
- [ ] S274 · Flag cards
- [ ] S275 · Reading charts
- [ ] S276 · Textbook charts
- [ ] S277 · Grade charts
- [ ] S278 · Habits chart
- [ ] S279 · Exports
- [ ] S280 · Student progress view
- [ ] S281 · Today integration
- [ ] S282 · Plugin slot
- [ ] S283 · Seed data for demo
- [ ] S284 · Analytics end-to-end
- [ ] S285 · Phase gate 21 and v0.6.0

### Phase 22 — Model gateway

- [ ] S286 · AI tables
- [ ] S287 · Provider trait
- [ ] S288 · Mock provider
- [ ] S289 · OpenAI-compatible adapter
- [ ] S290 · Anthropic adapter
- [ ] S291 · Secrets
- [ ] S292 · Capability probe
- [ ] S293 · Data classes and policy
- [ ] S294 · Pseudonymization
- [ ] S295 · Router
- [ ] S296 · Validation and repair
- [ ] S297 · Prompt templates
- [ ] S298 · Cache, budget, log
- [ ] S299 · Plugin host function `hearth_ai_complete`
- [ ] S300 · AI settings screens
- [ ] S301 · Drafts inbox UI and AI log UI
- [ ] S302 · Phase gate 22

### Phase 23 — MCP server

- [ ] S303 · Command annotations
- [ ] S304 · MCP crate
- [ ] S305 · Tools from the registry
- [ ] S306 · Resources and prompts
- [ ] S307 · Draft tools
- [ ] S308 · Connections and tokens
- [ ] S309 · stdio transport
- [ ] S310 · Streamable HTTP transport
- [ ] S311 · Hosted-mode authorization
- [ ] S312 · Connected AI apps UI
- [ ] S313 · AI log for MCP calls
- [ ] S314 · Conformance
- [ ] S315 · Phase gate 23

### Phase 24 — Guardian AI features

- [ ] S316 · Feature framework
- [ ] S317 · Weekly progress digest
- [ ] S318 · Flag explainer
- [ ] S319 · Struggle playbook
- [ ] S320 · Mastery gap review
- [ ] S321 · Syllabus / scope and sequence
- [ ] S322 · Week plan draft
- [ ] S323 · Catch-up plan
- [ ] S324 · Project planner
- [ ] S325 · Unit study builder
- [ ] S326 · Outing planner
- [ ] S327 · Practice sets
- [ ] S328 · Spaced review quizzes
- [ ] S329 · Comprehension questions and narration prompts
- [ ] S330 · Rubrics
- [ ] S331 · Leveled text, scaffolds, decodable text
- [ ] S332 · Vocabulary and flashcards
- [ ] S333 · Interest-based word problems and printable worksheets
- [ ] S334 · Writing feedback with suggested score
- [ ] S335 · Photo answer reading
- [ ] S336 · Handwriting transcription
- [ ] S337 · Misconception finder
- [ ] S338 · Messages and documents
- [ ] S339 · Report-card comments, portfolio captions, term narrative, transcript descriptions
- [ ] S340 · Ask Hearth
- [ ] S341 · Compliance Q&A and research explainer
- [ ] S342 · Resource finder
- [ ] S343 · Table-of-contents to structure
- [ ] S344 · Evals CLI
- [ ] S345 · Phase gate 24 and v0.7.0

### Phase 25 — Student AI, speech and accessibility

- [ ] S346 · Speech-to-text service
- [ ] S347 · Text-to-speech service
- [ ] S348 · Narration transcription and voice logging
- [ ] S349 · Tutor session model
- [ ] S350 · Hint tutor
- [ ] S351 · Writing coach
- [ ] S352 · Read-aloud, word help, practice quiz, dictation
- [ ] S353 · Guardian transcript viewer
- [ ] S354 · Assisted flag in analytics
- [ ] S355 · Accessibility features
- [ ] S356 · Student AI authorization sweep
- [ ] S357 · Student AI end-to-end
- [ ] S358 · Phase gate 25

### Phase 26 — Release

- [ ] S359 · Docs
- [ ] S360 · Privacy review notes
- [ ] S361 · Full check
- [ ] S362 · Release v0.8.0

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

## Noticed (not in the current step)

