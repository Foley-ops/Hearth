# PROGRESS

Update after every step: tick the box, add the commit hash. At each phase gate, fill in the drift checklist from `IDEA.md` §7.

**Current step:** none: all 232 steps are complete (v0.5.0).

## Steps


### Phase 0 — Repository and tooling

- [x] S001 · Initialize the repository — a00f638
- [x] S002 · Create the working logs — 35c20c1
- [x] S003 · Cargo workspace — b004a38
- [x] S004 · Rust lint setup — 17255d3
- [x] S005 · Web app scaffold — 1ccba45
- [x] S006 · Web lint and test tooling — 18755e3
- [x] S007 · One command for all checks — 399862a
- [x] S008 · Continuous integration — 5ce330c
- [x] S009 · Logging — 0d50bd9
- [x] S010 · Design tokens and fonts in the web app — 4dd047a
- [x] S011 · Fixtures folder — 1d9a10b
- [x] S012 · Phase gate 0 — a409e75

### Phase 1 — Core foundations and storage

- [x] S013 · Error type — 3a0b05d
- [x] S014 · Typed IDs — 13fd33f
- [x] S015 · Time helpers — a767e0d
- [x] S016 · Database pool and migrations runner — b0ba1c9
- [x] S017 · Migration 0001 core — 193a640
- [x] S018 · Migration 0002 people — f9cd2d9
- [x] S019 · Migration 0003 courses — 3785ace
- [x] S020 · Migration 0004 schedule — 393dde7
- [x] S021 · Migration 0005 work — e0c0ea3
- [x] S022 · Migration 0006 books — 94a9395
- [x] S023 · Migration 0007 compliance — 16733e6
- [x] S024 · Migration 0008 integrations — a40fe68
- [x] S025 · Schema snapshot test — 1f9c041
- [x] S026 · Household repository — 381b1ef
- [x] S027 · Students and derived age — b2e6e64
- [x] S028 · Terms and breaks — 57ebf44
- [x] S029 · Blob store — 84cdfa1
- [x] S030 · Audit log — 9b34a50
- [x] S031 · Phase gate 1 — 0135d23

### Phase 2 — Authentication and the command API

- [x] S032 · Password and PIN hashing — d9d8edc
- [x] S033 · Sessions — abff9ec
- [x] S034 · Actor and authorization helpers — 8532619
- [x] S035 · PIN lockout — 9ca9283
- [x] S036 · Command registry — cda4674
- [x] S037 · Auth commands — 99a8723
- [x] S038 · Household and student commands — 017e13e
- [x] S039 · API test harness and authorization matrix — 9b12937
- [x] S040 · Server: API route — 9af4c35
- [x] S041 · Server: static web and SPA fallback — 6a7b836
- [x] S042 · Server: uploads — 71d8a5d
- [x] S043 · Configuration loading — e10c5a2
- [x] S044 · Health endpoint and server binary — c63c3d8
- [x] S045 · CLI basics and demo seed — b8fefed
- [x] S046 · Phase gate 2 — 07d52cf

### Phase 3 — Desktop shell and household server

- [x] S047 · Tauri app scaffold — 8de97cc
- [x] S048 · Desktop data directory and startup — 04b06f3
- [x] S049 · Desktop IPC bridge — 8549d85
- [x] S050 · Web API client — 09084eb
- [x] S051 · Server as an embeddable library — b546d73
- [x] S052 · Household-server toggle — 54040b5
- [x] S053 · mDNS (optional) — 496b9eb
- [x] S054 · Desktop packaging smoke test — 7baad40
- [x] S055 · Phase gate 3 — 2e64980

### Phase 4 — Web foundation (guardian shell, setup, settings)

- [x] S056 · Router and placeholder pages — 5c4db67
- [x] S057 · Shared UI kit — 0b9825a
- [x] S058 · Guardian app shell — d3270a8
- [x] S059 · First-run setup wizard — 0e36587
- [x] S060 · Login and student sign-in — 4ae8d06
- [x] S061 · Settings: students — 9c9ea46
- [x] S062 · Settings: terms and breaks — 6c7114e
- [x] S063 · Default block categories — f09cd9f
- [x] S064 · Errors, toasts, offline indicator — ee953e5
- [x] S065 · End-to-end harness — 415e136
- [x] S066 · Phase gate 4 — 7fcc360

### Phase 5 — Scheduler and the week planner

- [x] S067 · Block CRUD — 61b72f3
- [x] S068 · Recurrence expansion — b9f28bc
- [x] S069 · Move with scope — 53f026f
- [x] S070 · Per-occurrence status — 4a9eadc
- [x] S071 · Conflict detection — 75ecd40
- [x] S072 · Shift unfinished forward — c3dae00
- [x] S073 · Day rhythms — c513a14
- [x] S074 · Totals — 84ac2e2
- [x] S075 · Schedule and rhythm commands — 66a67b1
- [x] S076 · Week grid layout — 4d69cd2
- [x] S077 · Render blocks — c8b9f64
- [x] S078 · Drag to move — 874b156
- [x] S079 · Drag to resize — 8b08e98
- [x] S080 · Recurring scope dialog — 8b3040e
- [x] S081 · Keyboard alternative — c9e856b
- [x] S082 · Unscheduled tray — 1664d2a
- [x] S083 · Status cycling — 25a5c61
- [x] S084 · Shift forward button — 75e3fe3
- [x] S085 · Day rhythms panel — 417fe48
- [x] S086 · Totals panel — 0954f26
- [x] S087 · Add block dialog — 495ddc8
- [x] S088 · Day and Month views — 48e72aa
- [x] S089 · Week planner end-to-end — 15c117e
- [x] S090 · Phase gate 5 — 8acba85

### Phase 6 — Courses, lessons and the gradebook

- [x] S091 · Subjects and courses — d01c58c
- [x] S092 · Units and lessons — 2c57df2
- [x] S093 · Manual assignments — 218a0ba
- [x] S094 · Grade math — 2927edd
- [x] S095 · Course, lesson, assignment and grade commands — 84ebc17
- [x] S096 · Gradebook page — 2e42019
- [x] S097 · Lessons page — e7e7ea0
- [x] S098 · Course editor — 5c2685b
- [x] S099 · Grading queue component — d2ed6b4
- [x] S100 · Gradebook end-to-end — 812cf47
- [x] S101 · Phase gate 6 — e1e1a05

### Phase 7 — Books: reading log and textbooks

- [x] S102 · Books and ISBN handling — c342302
- [x] S103 · Open Library lookup — 0adb77f
- [x] S104 · Reading log — 23aa166
- [x] S105 · Comprehension checks — 4060d2d
- [x] S106 · Textbooks — 61aa1c5
- [x] S107 · Structure trees — bd191d9
- [x] S108 · Structure pack import/export — 8bb0f01
- [x] S109 · Progress and projected finish — f80ae57
- [x] S110 · Book commands — c92f7ff
- [x] S111 · Books page: textbooks tab — e64c995
- [x] S112 · Add book dialog — 5111a1b
- [x] S113 · Structure editor — 84f9526
- [x] S114 · Books page: reading log tab — 244f2d0
- [x] S115 · Demo seed: books — 0cdf2d9
- [x] S116 · Phase gate 7 — ce5fa9b

### Phase 8 — Assignment builder

- [x] S117 · Template loader — fd38fce
- [x] S118 · Generate preview — 4d4a206
- [x] S119 · Pacing — bd63ede
- [x] S120 · Place into the schedule — 7f314e5
- [x] S121 · Answer keys — eaadb12
- [x] S122 · Answer normalization — 3c3f145
- [x] S123 · Auto-check on submit — ce981dd
- [x] S124 · Self-check flow — 7b6fbb0
- [x] S125 · Builder commands — 1702c2c
- [x] S126 · Assignment builder page — 6e14b83
- [x] S127 · Answer key entry — 73c4f26
- [x] S128 · Builder end-to-end — 2d66c70
- [x] S129 · Phase gate 8 — 913d7a9

### Phase 9 — Student portal and submissions

- [x] S130 · Student shell and layout selection — 722431f
- [x] S131 · Student Today — 49fe9d3
- [x] S132 · Student assignment list — 4908699
- [x] S133 · Assignment detail, desktop — 0eb13d4
- [x] S134 · Typed work editor — 8ea26e2
- [x] S135 · Uploads from browser and tablet — e1dbadd
- [x] S136 · Audio narration — 29e0cac
- [x] S137 · Younger-student tablet layout — eb33c83
- [x] S138 · Phone layout — ea21b62
- [x] S139 · Student books — 0016176
- [x] S140 · Student grades and portfolio — 6c18c67
- [x] S141 · Guardian submission review — 99eb636
- [x] S142 · Kiosk mode — 40039a2
- [x] S143 · Student authorization sweep — 253915f
- [x] S144 · Student portal end-to-end — 4dbfcfd
- [x] S145 · Phase gate 9 — cc3ce18

### Phase 10 — Compliance and program windows (client side)

- [x] S146 · Compliance pack loader — 82959a2
- [x] S147 · Texas pack — 2fd6416
- [x] S148 · Evaluation — b8295e8
- [x] S149 · Subject coverage — 2c7827d
- [x] S150 · Documents — f88a5ce
- [x] S151 · Feed signature verification — 74c3fd0
- [x] S152 · Feed client — b6f9ca1
- [x] S153 · Window state helpers — f2ab70d
- [x] S154 · Follow a window — 36ad04f
- [x] S155 · Feed polling job — 0ab7ca7
- [x] S156 · Compliance commands — a5bace5
- [x] S157 · Compliance page — e943705
- [x] S158 · Evidence on tasks — 9e55d35
- [x] S159 · Feed fixtures for UI and e2e — 8547f96
- [x] S160 · Compliance end-to-end — ef7889e
- [x] S161 · Phase gate 10 — 4960772

### Phase 11 — Program-feed watcher (service side)

- [x] S162 · Watcher crate — 2d9af28
- [x] S163 · Fetcher and snapshots — f958d5d
- [x] S164 · Date extraction — 4399afd
- [x] S165 · Diff to pending — 9b5aae2
- [x] S166 · Keys — 441caa4
- [x] S167 · Approve, sign, verify — 6665d92
- [x] S168 · Projections — 09239f0
- [x] S169 · Pipeline test — f689dc4
- [x] S170 · Operations guide — ee56d8e
- [x] S171 · Phase gate 11 — 952b604

### Phase 12 — Portfolio, PDFs and export

- [x] S172 · Portfolio core — f517def
- [x] S173 · PDF engine — f08e796
- [x] S174 · Portfolio PDF — 4dc9f3e
- [x] S175 · Other PDFs — a3ec7f3
- [x] S176 · Attendance and hours — 45ef722
- [x] S177 · JSON export and import — 3211bab
- [x] S178 · CSV export — 1cfb46a
- [x] S179 · Portfolio and export UI — 5c9e9ab
- [x] S180 · Phase gate 12 — 3f7c1d9

### Phase 13 — Today dashboard and calendar output

- [x] S181 · ICS output — 7829a7a
- [x] S182 · ICS route — 620832e
- [x] S183 · Today aggregate — 948877c
- [x] S184 · Today page — a4b4570
- [x] S185 · Quick capture — 5137516
- [x] S186 · Phase gate 13 — cd7400c

### Phase 14 — Backup, quality and the v0.1 release

- [x] S187 · Automatic backups — 12ef4b2
- [x] S188 · Backup settings UI — 1b79228
- [x] S189 · Encryption at rest (optional) — 5c872e1
- [x] S190 · Accessibility sweep — 5146f6d
- [x] S191 · Performance check — 9ce390f
- [x] S192 · Desktop installers — fd84099
- [x] S193 · User guide — ac480bf
- [x] S194 · v0.1 release gate — e7e876e

### Phase 15 — v0.2: calendars, library, plugins

- [x] S195 · Calendar sync engine — 584b7cc
- [x] S196 · Google adapter — 592046b
- [x] S197 · Microsoft adapter — 7abaa44
- [x] S198 · CalDAV adapter — 88ba6b6
- [x] S199 · Calendar settings and ghost blocks — 1c7722a
- [x] S200 · Resource directory pack — 62d1714
- [x] S201 · Link checker — 23a4976
- [x] S202 · Library: materials — d9bf5b5
- [x] S203 · Research pack and maintainer tool — ab34676
- [x] S204 · Library: research — 2f635f1
- [x] S205 · Content-pack plugins — 34d1163
- [x] S206 · Example faith-studies pack — 6a0cf94
- [x] S207 · Plugins page — 319abff
- [x] S208 · Draft state packs — 92e2992
- [x] S209 · v0.2 gate — ef509eb

### Phase 16 — v0.3: self-hosting and assessment

- [x] S210 · Docker image — cd2933e
- [x] S211 · PostgreSQL support — 7adbe85
- [x] S212 · External results — 76f8daf
- [x] S213 · Assessment pack format — 2d23836
- [x] S214 · Fixed-form and branching delivery — 619b863
- [x] S215 · Scoring and placement report — 7b21b2e
- [x] S216 · Demo assessment pack — 651b009
- [x] S217 · Transcript PDF — d07a8d6
- [x] S218 · Shareable structure packs — 7510d30
- [x] S219 · v0.3 gate — 1adea22

### Phase 17 — v0.4: community and code plugins

- [x] S220 · Community client — abe0836
- [x] S221 · Discovery service — 3ce4a52
- [x] S222 · Community UI — 6154102
- [x] S223 · Student exclusion — 042df54
- [x] S224 · Moderation — 8d13029
- [x] S225 · WASM code plugins — d663581
- [x] S226 · Example code plugin — 9d709ea
- [x] S227 · v0.4 gate — 06dd56a

### Phase 18 — v0.5: hosted mode, adaptive testing, mobile

- [x] S228 · Multi-tenant hosted mode — 9653be8
- [x] S229 · Privacy controls — cebfd2d
- [x] S230 · Adaptive assessment — cc27f9f
- [x] S231 · Mobile builds — 5ffd9f3
- [x] S232 · Final release — dc68198

## Final summary (v0.5.0, 2026-11-12)

All 232 build steps are done; `CHECK_E2E=1 scripts/check.sh` passes at the v0.5.0 tag: 214 Rust tests, 153 component tests (64 files, each with an axe check where it renders a screen) and 14 Playwright specs (accessibility at desktop, tablet and phone sizes; planner drag and drop; builder; gradebook; student portal; compliance feed states; assessments; community exclusion; code plugins; performance).

### What was built

- **Planning.** Week planner with a lane per student and a together lane, drag/resize with undo and a keyboard path, RRULE repeats (this/following/all), day rhythms, breaks and shifting, life blocks, conflicts, month and day views, the Unscheduled tray; Today dashboard; ICS feeds; two-way Google/Microsoft/CalDAV sync (adapters tested against mocks).
- **Teaching and records.** Courses with five grading schemes, lessons board, gradebook, report cards, attendance, portfolio with starred samples and PDF, transcript by school year with PDF, external test results with a progress chart, full JSON/CSV export and import, automatic backups with restore preview.
- **Books.** Reading log with comprehension checks; textbook shelf with structure only (never book text), pace projections; the assignment builder from structure with templates and a private answer key; shareable structure packs with a review status (answer keys refused).
- **Student portal.** PIN sign-in, desktop/tablet/phone/younger layouts, typed work, photos, audio narration, self-check and auto-check, grades when allowed, kiosk student window; placement checks one section (or, adaptively, one question) at a time. Students see only their own work: the authorization matrix covers every command for own student and sibling.
- **Compliance.** Verified, source-cited Texas pack with tasks, the withdrawal letter and subject coverage; the Texas Education Freedom Account window from the signed program feed (projected → announced → open → closed, with sources and last-checked times); the feed watcher and signing tools; five non-Texas drafts hidden until verified.
- **Assessment.** External results; educator-authored assessment packs (YAML + JSON Schema) with five item types, branching, parent scoring, skills profile and placement; a demo pack labeled "Demo only, not for placement"; Rasch/2PL adaptive delivery for packs that ship calibration.
- **Library and plugins.** Resource directory with weekly link checks; research library with honest evidence labels; data-only content packs; WASM code plugins with guardian-approved capabilities and the "Reading minutes by week" example.
- **Community (guardians only).** Matrix-based groups, direct messages, local events with "Add to calendar", sharing lesson plans and packs, report/block/moderators/take-down, new-account limits and a code of conduct; students get 403 on every community page and command; a separate discovery service that only takes county or metro areas.
- **Deployment.** Windows desktop installer (unsigned), household server for tablets, self-hosted server, Dockerfile and compose, a Postgres schema checked in CI, and hosted multi-household mode with per-household isolation (suite over every command), tenant blob folders, sign-in codes, consent records, full export and deletion.

### What is in DEFERRED.md (needs a person)

Project license; code signing and notarization; the feed signing key ceremony, feed hosting and key custody; encryption at rest (SQLCipher); Google and Microsoft OAuth registrations; building the Docker image (no Docker here); the PostgreSQL repository layer (schema only); a Matrix homeserver; hosting the discovery service; per-household content packs and calendar accounts in hosted mode; legal and privacy review for hosted mode; calibrated item banks; mobile builds (no Android/Apple tooling here); educator-authored assessment content; verifying compliance packs beyond Texas; a trademark search; app-store and developer accounts. Each has a mock, fixture or configuration switch so the product runs without it.

### Releases

| Tag | Step | Theme |
|---|---|---|
| `v0.1.0` | S194 | MVP: planner, teaching, books, builder, student portal, Texas compliance, desktop app |
| `v0.2.0` | S209 | Calendar sync, library, content packs |
| `v0.3.0` | S219 | Docker/Postgres self-hosting, external results, placement checks, transcript, shared structures |
| `v0.4.0` | S227 | Parent community with moderation, discovery service, WASM code plugins |
| `v0.5.0` | S232 | Hosted multi-household mode, privacy controls, adaptive assessment (mobile deferred) |

## Phase gate log

Copy this block for each gate.

```
Gate: S0xx  Date: ____
1 offline ok: yes/no
2 data local unless guardian enabled sync: yes/no
3 students blocked from siblings/guardian data: yes/no
4 every student feature works in browser + tablet, no phone: yes/no
5 schedule changes by drag and drop, undoable: yes/no
6 program dates from feed/pack with source + last checked: yes/no
7 no textbook text or problems stored or shipped: yes/no
8 screens match mockups: yes/no
9 every feature traces to R1–R21 / non-negotiables: yes/no
10 everything exportable: yes/no
Notes:
```

```
Gate: S012  Date: 2026-11-12
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R21 / non-negotiables: yes
10 everything exportable: yes
Notes: Re-read IDEA.md. Only tooling exists (workspace, web scaffold, tokens, CI, fixtures); nothing networked, no data, no screens yet, so each question holds trivially. Fonts are bundled locally (no CDN).
```

```
Gate: S031  Date: 2026-11-12
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R21 / non-negotiables: yes
10 everything exportable: yes
Notes: Re-read IDEA.md. Core storage only: SQLite file in the data dir, blobs on local disk, no network code. Student age is derived from birthdate (R1). Audit log records every mutation (non-negotiable 10, visible/reversible). No UI yet, so 4/5/8 hold trivially; export arrives in Phase 12 and the schema is plain SQLite (exportable).
```

```
Gate: S046  Date: 2026-11-12
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R21 / non-negotiables: yes
10 everything exportable: yes
Notes: Re-read IDEA.md. Server binds 127.0.0.1 by default; no outbound network calls exist. Authorization is enforced in core/registry (students see only themselves in student.list; matrix test covers every command as guardian, co-teacher, own student, sibling). Session cookies HttpOnly+SameSite=Strict, CSRF on all mutating commands. Uploads sniffed by content. No UI yet (4/5/8 trivially hold). Seed dates computed from today.
```

```
Gate: S055  Date: 2026-11-12
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R21 / non-negotiables: yes
10 everything exportable: yes
Notes: Re-read IDEA.md. Desktop app runs the core in-process (self-deployable, offline). Household server is off by default and only listens when the guardian turns it on (persisted setting); mDNS is opt-in at build time. IPC and HTTP share one registry, so student restrictions apply identically. NSIS installer builds unsigned (signing deferred). No screens yet.
```

```
Gate: S066  Date: 2026-11-12
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R21 / non-negotiables: yes
10 everything exportable: yes
Notes: Re-read IDEA.md; compared the shell with the Today/Main mockup sidebars: wordmark, household name, nine nav links in order with the active tint, Students list with colored initials and 'age · grade', 'Open student portal', live mode/backup footer; stacks below 760px. Setup lists only verified jurisdictions (Texas). Student sign-in is tiles + PIN keypad with lockout. API errors toast; offline banner appears when the household server is unreachable. Settings for students/terms/categories exist; export arrives in Phase 12. E2E harness runs against the real server.
```

```
Gate: S090  Date: 2026-11-12
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R21 / non-negotiables: yes
10 everything exportable: yes
Notes: Compared /week with Main.dc.html: header (term · week N, Week of …), Prev/This week/Next, Day|Week|Month with dark selected segment, Shift unfinished forward, Add block; legend and hint text; grid with day/lane heads, 30-min 34px rows from household day start to end, Today pill and tinted column; blocks with category tints, time line at ≥1 h, Plan/Now/Done pill, Overlap chip, dashed read-only external blocks; aside Unscheduled / Day rhythms / This week, as scheduled. Drag (dnd-kit), resize, keyboard path with aria-live, recurring scope dialog, and Undo on every move (fixed before this gate so Q5 is yes). All local; no network.
```

```
Gate: S101  Date: 2026-11-12
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R21 / non-negotiables: yes
10 everything exportable: yes
Notes: Courses, lessons, assignments and the gradebook are local SQLite data. Students: course/lesson/assignment lists are pinned to their own id; gradebook.course is refused for a sibling and hidden when can_see_grades is off (matrix rows cover every new command for guardian, co-teacher, own student and sibling). Gradebook matches Gradebook.dc.html (student pills, course cards with averages, assignments table with status chips and score inputs, blank-not-zero note, lessons side panel). Lessons board drags between columns with button alternatives. No program dates involved.
```

```
Gate: S116  Date: 2026-11-12
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R21 / non-negotiables: yes
10 everything exportable: yes
Notes: Compared /books with Books.dc.html: eyebrow, Books, Textbooks | Reading log tabs, 'Add a book · scan ISBN'; textbook cards with spine, student/course chips, 'In use since', publisher/authors/pages/ISBN, companions, 'Build assignments', chapter strip (done/current/todo), sections-done count, 2–6 pace slider, projected finish '(breaks included)', 'Up next on the shelf'; dashed 'has no textbook yet' card; Textbook shelf with In use/Finished/Queued pills and the structure-only note; reading log cards. Q7 checked with care: structure packs reject text/problem_text/content/solution/body anywhere (tested); exports omit answer keys (tested); the demo seed stores chapter numbers only (titles blank) and public-domain reading titles; Open Library fixtures hold metadata only. ISBN lookup is the only network call and falls back to manual entry.
```

```
Gate: S129  Date: 2026-11-12
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R21 / non-negotiables: yes
10 everything exportable: yes
Notes: Compared /books/textbooks/:id/builder with AssignmentBuilder.dc.html: Back to Books, book toggle pills, template chips (all seven), structure panel with Done/Building/Next units and the structure-only note, form title, step checklist, range box with hint, 'How the student answers' and 'Grading' pills with the explanation sentence, Mon–Fri day toggles, plan sentence, 'Generate and schedule' and the green '… added to the week planner · view' link, 'What Eli sees' preview with numbered steps, problem rows, '+ n more' and the note. Added: Start on date, private answer-key grid. Q7: assignments reference problems by number/page only; the answer key is guardian-only (matrix: students denied) and never exported in structure packs. Q5: generated blocks are ordinary blocks (draggable, undoable). Q3: students cannot read keys, previews or generate.
```

```
Gate: S145  Date: 2026-11-12
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R21 / non-negotiables: yes
10 everything exportable: yes
Notes: Layouts vs mockups: StudentWeb (desktop tabs Today/Assignments/Books/My grades/Portfolio), StudentTablet (young: Hi + Hear it + Done for now, My day tiles ≥76px, Now card with numbered steps, Take a photo / I did it at 88px, Story time with Tell what happened), KidPortal (phone header + Switch, Today with 'n of m done', bottom tabs Today / My work / Reading). Q3 checked with care: matrix rows for every student command as own/sibling, new unfiltered-list leak test (found and fixed course.list sibling ids + textbook.list shelf), sibling attachment download 403 over HTTP, kiosk window cannot sign out or run guardian commands. Q4: student e2e passes at 820×1180 touch; recorder and photo fall back to file inputs on desktop; no feature needs a phone.
```

```
Gate: S161  Date: 2026-11-12
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R21 / non-negotiables: yes
10 everything exportable: yes
Notes: Q6 checked with care: program dates appear only in the signed feed (fixtures/feeds for tests); a sweep of web/src and non-test Rust found no hard-coded program dates (only doc comments and test data). The compliance pack refuses literal dates in a requirement window (only { feed: … }). The window card shows every source with its checked time, the feed version and 'signature verified', and on a failed check keeps the last verified state and shows the error (e2e). Q8: Compliance page follows Compliance.dc.html (header line, filter pills, green banner with TEA/THSC links, window card with pill/headline/sub/timeline/legend/sources/actions/history, requirement cards with coverage table and gap, letter preview). Full e2e suite passes (gradebook spec now uses its own course name; the demo seed already has Math 5).
```

```
Gate: S171  Date: 2026-11-12
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R21 / non-negotiables: yes
10 everything exportable: yes
Notes: Phase 11 is maintainer tooling (hearth-feedwatch, hearth-cli feed …); installs never run it. Q1/Q2: an install only downloads the public signed feed (no household data is sent; sync is off unless feeds.url is set) and works offline with its last verified state. Q6: dates enter the feed only through a reviewed pending proposal approved by a named maintainer, then signed; projections are labeled estimates with their basis. Q7: the watcher stores snapshots of program pages only, never textbook content. Q10: the feed itself is open JSON. Secret-key guard test runs in check.sh.
```

```
Gate: S180  Date: 2026-11-12
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R21 / non-negotiables: yes
10 everything exportable: yes
Notes: Q10 checked with care: export.json writes every table (generic over sqlite_master, so new tables are included automatically) except migration bookkeeping and sign-in sessions, plus every attachment blob; the round-trip test imports into a fresh install and re-exports identically except timestamps; export.csv writes one RFC 4180 file per table; portfolio, withdrawal-letter and report-card PDFs; the program feed is open JSON. Import restores only into a fresh install (setup page) after a preview. Q3: portfolio star/unstar/nudges/PDF are adult-only, students list only their own (matrix). Q7: exports contain the guardian's answer keys and textbook structure only, never textbook text. Full e2e suite passes (7).
```

```
Gate: S186  Date: 2026-11-12
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R21 / non-negotiables: yes
10 everything exportable: yes
Notes: Q1/Q2: ICS feeds are served by this install (LAN in household mode) at secret-token URLs; nothing is sent anywhere. Q3: today.summary, note.* and calendar.* are adult/guardian-only (matrix); student ICS feeds contain only that student's lane plus the together lane; a rotated token stops the old URL. Q6: 'Needs you' program items come from feed-synced windows. Q8: Today follows Today.dc.html (term line, quick actions, student cards with Now/Next and progress, Needs you with tags and actions, Compliance card, Coming up, Reading this term). Q10: notes are a table, so the generic export includes them. Full e2e suite passes (7).
```

```
Gate: S194  Date: 2026-11-12
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R21 / non-negotiables: yes
10 everything exportable: yes
Notes: v0.1 release gate. CHECK_E2E=1 scripts/check.sh passes: fmt, clippy -D warnings, all Rust tests, web lint/typecheck, 129 component tests, 11 Playwright specs (first-run, week, gradebook, builder, student portal on tablet, compliance windows, a11y on 3 viewports, perf). MVP screens vs mockups: Today (Today.dc.html), Week planner day/week/month (Main.dc.html), Gradebook, Books (textbooks + reading log), Assignment builder, Compliance, Student portal desktop (StudentWeb), younger-student tablet (StudentTablet) and phone (KidPortal) all follow their mockups in layout, wording and behavior; Library is v0.2. Q1 offline: yes (feeds/calendar off by default). Q2 local data: yes. Q3 sibling/guardian isolation: matrix + leak test + sibling download test. Q4 browser + tablet, no phone needed: yes (tablet e2e; household server screen added). Q5 drag + undo + keyboard: yes (tray keyboard path added). Q6 program dates from the signed feed with sources and last-checked: yes. Q7 no textbook text: yes. Q8 mockups: yes. Q9 traceable to R1–R21: yes (notes, backups, ICS, portfolio under R-export/R21/R3). Q10 exportable: yes. Installer: target/release/bundle/nsis/Hearth_0.1.0_x64-setup.exe (unsigned). Release notes: docs/RELEASE_NOTES.md.
```

```
Gate: S209  Date: 2026-11-12
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R21 / non-negotiables: yes
10 everything exportable: yes
Notes: v0.2 gate. CHECK_E2E=1 scripts/check.sh passes (Rust tests incl. calendar adapters against mocked HTTP and a CalDAV fixture responder, plugins, library, link checker; 134 component tests; 11 Playwright specs incl. a11y on desktop/tablet/phone over /library, /plugins and /settings/calendars). Q1/Q2: calendar sync and link checks only run when a guardian connects an account or opens the library's packs; OAuth providers are 'Not configured' without an app registration, so nothing is attempted; tokens and app passwords stay local and are excluded from exports. Q3: calendar, pack and library commands are guardian/adult only (matrix). Q6: overlay dates from packs are labeled with the pack; program windows still come only from the signed feed. Q7: structure files in packs are validated (text keys refused). Q8: Library follows Library.dc.html (header line, tabs, search, subject chips, cards with cost pill/tags/link status/Add to a course/Open; research categories with counts, Peer-reviewed only, evidence and design chips, empty-category message). Q9: R3 two-way calendars, library and plugins are in PROJECT's v0.2 row. Q10: new tables (course_resource) export via the generic exporter; compliance drafts and packs are files. Versions bumped to 0.2.0.
```

> Correction (final drift pass before v0.8.0): the Q1/Q2 note above was wrong about link checks. They ran on their own from first start, with no switch. They are now off unless `[library] link_check` is on, skip a run when no site answers (offline), and check only links the Library shows (ADR-159).

```
Gate: S219  Date: 2026-11-12
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R21 / non-negotiables: yes
10 everything exportable: yes
Notes: v0.3 gate. CHECK_E2E=1 scripts/check.sh passes (Rust incl. assessment pack schema/semantic validation, branching engine, skills profile/placement, demo pack end to end, transcript PDF, structure .hpack round trip with answer keys absent, Postgres schema sync; component tests; 12 Playwright specs incl. a new assessment.spec at tablet size and a11y over /assessments and /transcript). Q1/Q2: nothing new leaves the machine; Docker and Postgres are opt-in self-hosting. Q3: students see only their own attempts (matrix rows with $ELI_ATTEMPT; sibling gets 403; attachment ownership checked for assessment uploads); answers, rubrics and reports are adult-only. Q4: the check-in screen runs in the browser/tablet portal. Q7: structure packs refuse book-text and answer-key keys; assessment items are pack-authored (demo pack is the project's own fictional text). Q8: no mockups exist for Assessments, the report or Transcript; they reuse the existing page header, cards, pills and tables. Q9: R9 (testing for progress/placement, v0.3 fixed-form) and v0.3 row (Docker, assessment phase B, transcript PDFs, structure packs with review). Q10: new tables export via the generic exporter; packs are files. Postgres repository layer and educator content are in DEFERRED. Versions bumped to 0.3.0.
```

```
Gate: S227  Date: 2026-11-12
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R21 / non-negotiables: yes
10 everything exportable: yes
Notes: v0.4 gate. CHECK_E2E=1 scripts/check.sh passes (Rust incl. community client against an in-process mock homeserver, discovery service with no-precise-location and rate-limit tests, moderation, code-plugin host with capability denial/timeouts/net allow-list and the reading-minutes example; component tests; 14 Playwright specs incl. community.spec and codeplugin.spec). Q3 checked with care: (a) students never reach the community: the registry refuses every community.* command for student actors regardless of its role (registry test iterates all community commands), the server answers 403 on /community, /community/ and /community/* for student sessions, the student shell has no Community link, and community.spec verifies 403 on all 19 commands and four paths as Eli; (b) siblings/guardian data: code plugins run as the household but codeplugin.list/runReport are adult-only and install/enable/uninstall guardian-only (matrix), plugin reads are household-scoped and capability-checked; (c) discovery describes children only as age bands and refuses per-child fields. Q1/Q2: community traffic happens only after a guardian configures a homeserver and signs in; plugin network access only to domains the guardian approved; the community session and first-seen date stay local and are excluded from exports. Q7: shared packs reuse the structure/text guards. Q8: Community and the code-plugin section have no mockups; they reuse the shell, cards, pills and tables (the Community nav item is from Main.dc.html). Q9: R10 (community, v0.4) and PROJECT 8.13/8.14. Q10: code_plugin rows export; the Matrix side lives on the homeserver by design. Versions bumped to 0.4.0.
```

```
Gate: S232  Date: 2026-11-12
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R21 / non-negotiables: yes
10 everything exportable: yes
Notes: Final gate (full checklist). CHECK_E2E=1 scripts/check.sh passes: 214 Rust tests, 153 component tests, 14 Playwright specs. Q1: every feature works offline; networked features (calendar sync, community, discovery, plugin net access, feed sync) are off until a guardian or operator configures them. Q2: data stays on the machine (or on the household's own hosted server) unless a guardian turns on sync, the community or a plugin's network grant; community sessions stay local and are never exported. Q3: the authorization matrix (every command x guardian/co-teacher/own student/sibling), the unfiltered-list leak test, the registry-level community refusal for students (all community.* commands and /community pages, also in e2e), and the hosted isolation suite (every command as another household's guardian and student, no returned ids, no changed rows) all pass. Q4: every student feature (work, books, grades, portfolio, placement checks) runs in the desktop browser and at tablet size (e2e at 820x1180); no phone is required and no mobile app is needed. Q5: planner drag/drop with undo unchanged (week.spec). Q6: program dates only from the signed feed; compliance dates from the verified pack, each with source and last-checked time. Q7: textbooks keep structure only; structure packs refuse book-text and answer-key keys; assessment items are pack-authored and the bundled demo is the project's own fictional text. Q8: approved screens unchanged and matching their mockups; later screens without mockups (assessments, transcript, community, privacy, code plugins) reuse the same shell, cards, pills and tables. Q9: R1-R21 covered or deferred with a reason (R9 adaptive needs calibrated banks; mobile apps deferred, tablets use the portal). Q10: household export covers every table by scope rule (enforced by test), with files; deletion uses the same rules. Versions bumped to 0.5.0.
```

## Noticed (not in the current step)

- S072/S082: added `schedule.unscheduled` (tray query) — not listed in §B4 but required by the tray in S082.
- S090: every block move/resize now offers Undo in its toast (drift question 5); "this and following" undo moves the new series back rather than re-merging the two series.
- S139: `textbook.list` with no filter returned the whole household shelf to a student; core now pins students to their own shelf (test in textbooks.rs).
- S140: added a read-only `portfolio.list` ahead of S172 so the student portfolio view has data; starring and nudges stay in S172.
- S143: `course.list` showed a student every enrolled sibling and a sibling's linked textbook id; students now get only their own id and textbook. An "unfiltered lists never leak a sibling" test guards this.
- S148: added migration 0010 (`student.previously_enrolled`, `student.homeschool_start`): the Texas withdrawal-letter trigger needs to know which students left a public school, and the letter needs the start date. Not in §B3.
- S157: added migration 0011 (`jurisdiction.summary`, `jurisdiction.sources_json`) and an optional `summary` in compliance packs, so the compliance banner sentence and its source links come from the pack instead of the UI.
- S175: added `grade.reportCard` (not in §B4) for the report-card PDF, and `format: "pdf"` on `compliance.generateDocument`. S174 added `portfolio.buildPdf`; all return `{ fileName, mime, dataBase64 }`. The attendance summary used by these PDFs (S176) was written in S174 because the portfolio PDF needs it.
- S179: the first-run setup page has a "Restore from a Hearth export instead" panel, so `import.apply` (fresh installs only) is reachable from the UI; sidebar student rows open that student's portfolio.
- S185: added migration 0012 (`note` table) and `note.create` / `note.list` (not in §B3/§B4) so "Add a note or photo" has somewhere to keep a note that is not starred; note photos attach with owner type `note`. S183/S184 added `today.summary`.
- S188: backup destination and retention can be changed in Settings → Backup (`backup.configure`, not in §B4); they are stored in the settings table and override `[backup]` in the config file.
- S191 performance (e2e/perf.spec.ts, demo household + a third student + 39 recurring weekday blocks; Windows 11 dev machine, debug server build, Chromium): 247 blocks on the week view; first render 133 ms from navigation (budget 1 s); drag drop → server-confirmed move 22 ms (budget 150 ms). CI writes the same numbers to `e2e/test-results/perf.json`.
- S193: Settings → Household server had no screen (the S040s built only the `server.*` commands), so children could not be pointed at a tablet without editing settings by hand. Added a small section (status, port, Turn on/off, the address to open) so the user guide and drift question 4 hold.
- S199: Settings → Calendars also lists the read-only ICS feed links (with copy and rotate), which v0.1 served but never showed. Calendar commands beyond §B4: `calendar.providers`, `calendar.remoteCalendars`, `calendar.links`, `calendar.addLink`, `calendar.removeLink`. Calendar tokens and CalDAV app passwords are kept out of exports.
- S202: "Add to a course" stores the link in a new `course_resource` table (migration 0013, not in §B3) via `library.addToCourse`; cards show which courses use a resource.
- Week planner sync note ("Google Calendar synced …") and the external legend item appear only once calendars are connected (S199).
- There is no UI for creating a one-off manual assignment (the API `assignment.create` exists; the builder covers textbook work). The Gradebook mockup shows none, so none was added; e2e creates them through the API.
- Books mockup shows publisher links ("Publisher’s free videos…", placement-test link) and a per-book placement line; Hearth has no per-book link data yet, so the links row shows "Edit structure" and "Up next on the shelf". Publisher links could come from a structure/resource pack later.
- S128: the builder's "Pace and schedule" has a "Start on" date (defaults to today) so pacing can begin on a chosen day; not in the mockup but needed to pace around breaks.
- S216: The demo assessment pack is written by the project, not an educator, and says so in its title, notice and author line; every screen that shows it carries "Demo only, not for placement". Uninstalling a content pack keeps assessments a student has already taken (detached from the pack) so their records survive. Real placement content stays an educator task (DEFERRED: educator content).
- S217: Transcript lines live in a new `transcript_entry` table (migration 0016). "Add this year’s courses" copies each course with its gradebook average and 0 credits; the guardian sets final grades and credits (Hearth never assigns credits). School years run August–July ("2026–27").
- S218: Structure packs carry `review_status` (unreviewed | self_checked | community_reviewed | verified). A household export may only claim unreviewed or self_checked; the higher two are for curated packs. "Share as pack" writes an `.hpack` (provides structure) that imports on the structure page or installs from Plugins. Keys named answer/answers/answer_key are refused anywhere in a pack, like book-text keys. Local edits after an import do not reset the review label (noted for later).
- S222: Community is guardian-only and hidden from the nav unless `[community] homeserver` is set. Local events and shared lesson plans/packs travel as ordinary Matrix text messages with an `org.hearth` payload (other clients just see the text); "Add to calendar" makes a household appointment block, "Install pack" runs the normal pack install. Shared packs are limited to ~48 KB (one Matrix event). Publishing or searching discovery profiles from the app is not in S222; the `hearth-discovery` service (S221) exists but has no Hearth UI yet.
