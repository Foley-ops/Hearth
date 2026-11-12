# BUILD PLAN — small steps, start to finish

This plan builds Hearth from an empty repository to the v0.5 release with no human involvement. Read `CLAUDE.md` for the working rules. `IDEA.md` is the north star; `PROJECT.md` (Part A design, Part B implementation reference §B1–§B13) holds the details each step points to; `design/UI_SPEC.md` and `design/mockups/` define the screens.

## Rules for every step

1. Do steps in order. One step at a time.
2. Each step has **Do** (what to build) and **Check** (how you prove it works). Do not start the next step until the Check passes and `scripts/check.sh` passes (from S007 on).
3. Commit after each step: `S###: <title>`. Tick the step in `docs/PROGRESS.md`.
4. Stay inside the step. If you notice something else that needs doing, note it in `docs/PROGRESS.md` under "Noticed" and keep going; it is either a later step or it isn't needed.
5. Use the wording, layout and behavior from the mockups. Do not invent new screens or features.
6. If a step needs something only a person can provide (credentials, accounts, signing, legal or educator content), build it behind config with a mock, write an entry in `docs/DEFERRED.md`, and continue.
7. Three failed attempts at a Check: shrink the step to the minimum that passes its Check, log the gap in `docs/DEFERRED.md`, continue.
8. Tests never use the live network.
9. At every **Phase gate**: re-read `docs/IDEA.md`, answer its drift checklist in `docs/PROGRESS.md`, fix any "no" before continuing.

---

## Phase 0 — Repository and tooling

### S001 · Initialize the repository
**Do:** `git init` (skip if this folder is already a repository). Add `.gitignore` for Rust (`/target`), Node (`node_modules`, `web/dist`), OS files, `/data`, `*.sk`, `.env`. Keep the docs exactly as delivered. Commit.
**Check:** `git log` shows one commit; `git status` is clean.

### S002 · Create the working logs
**Do:** Create `docs/DECISIONS.md` (heading + ADR template: title, date, decision, reason), `docs/DEFERRED.md` (heading + table: item, why it needs a person, where the mock lives), and confirm `docs/PROGRESS.md` exists.
**Check:** The three files exist and are committed.

### S003 · Cargo workspace
**Do:** Root `Cargo.toml` workspace with members `crates/hearth-core`, `crates/hearth-api`, `crates/hearth-server`, `crates/hearth-cli` (library crates except server and cli, which are lib+bin). Each has a trivial `lib.rs`/`main.rs`.
**Check:** `cargo build --workspace` succeeds.

### S004 · Rust lint setup
**Do:** Add `rustfmt.toml` (edition default) and workspace lints (`clippy::all` warn; CI runs with `-D warnings`). Record toolchain version in `DECISIONS.md`.
**Check:** `cargo fmt --all --check` and `cargo clippy --workspace -- -D warnings` pass.

### S005 · Web app scaffold
**Do:** Create `web/` with Vite + React + TypeScript template. Enable `strict` in `tsconfig`. Remove template demo content; render "Hearth" on `/`.
**Check:** `npm --prefix web run build` succeeds.

### S006 · Web lint and test tooling
**Do:** Add ESLint, Prettier, Vitest, Testing Library, jsdom, axe-core. Add scripts `lint`, `typecheck` (`tsc --noEmit`), `test`. Write one passing test for the root component.
**Check:** `npm --prefix web run lint && npm --prefix web run typecheck && npm --prefix web test -- --run` pass.

### S007 · One command for all checks
**Do:** `scripts/check.sh` runs: cargo fmt check, clippy `-D warnings`, `cargo test --workspace`, web lint, typecheck, unit tests. Exit non-zero on any failure.
**Check:** `bash scripts/check.sh` exits 0.

### S008 · Continuous integration
**Do:** `.github/workflows/ci.yml` installs Rust stable + Node LTS and runs `scripts/check.sh` on push and pull request.
**Check:** The YAML parses (`python3 -c "import yaml,sys;yaml.safe_load(open('.github/workflows/ci.yml'))"`).

### S009 · Logging
**Do:** In `hearth-core`, add `telemetry::init(level)` using `tracing` + `tracing-subscriber` (logs to stderr; no remote telemetry ever).
**Check:** A unit test calls `init` twice without panicking.

### S010 · Design tokens and fonts in the web app
**Do:** Create `web/src/styles/tokens.css` with CSS variables from `docs/design/tokens.json`. Install `@fontsource/inter` and `@fontsource/space-grotesk`; import them locally (no Google Fonts at runtime). Set body font and background from tokens.
**Check:** `npm --prefix web run build` passes; the built CSS contains `--color-ground`; no `fonts.googleapis.com` string in `web/dist`.

### S011 · Fixtures folder
**Do:** Create `fixtures/README.md` describing subfolders: `households/`, `feeds/`, `html/`, `packs/`, `structure/`, `uploads/`. Add a tiny PNG and a tiny PDF under `fixtures/uploads/`.
**Check:** Files exist and are committed.

### S012 · Phase gate 0
**Do:** Re-read `docs/IDEA.md`. Record the drift checklist in `docs/PROGRESS.md` (answers apply to what exists so far).
**Check:** Gate entry written; every answer is yes.

---

## Phase 1 — Core foundations and storage

### S013 · Error type
**Do:** `hearth-core/src/error.rs`: `CoreError` enum (`NotFound`, `Forbidden`, `Invalid{field, message}`, `Conflict`, `Unavailable`, `Internal`) with `code()` strings from §B4; `pub type CoreResult<T>`.
**Check:** Unit test maps each variant to its code.

### S014 · Typed IDs
**Do:** `ids.rs`: macro producing ULID-backed newtypes (`HouseholdId`, `StudentId`, …) with `new()`, `Display`, `FromStr`, serde as string.
**Check:** Unit test: round-trip through string and JSON.

### S015 · Time helpers
**Do:** `time.rs`: UTC now, parse/format ISO-8601, household time-zone conversion, `local_date(utc, tz)`, `add_school_days`. Record the time library choice in `DECISIONS.md`.
**Check:** Unit tests include a DST transition in `America/Chicago`.

### S016 · Database pool and migrations runner
**Do:** `db/mod.rs`: open SQLite at `<data_dir>/hearth.db` with WAL and foreign keys on; run `sqlx` migrations from `crates/hearth-core/migrations`. Provide `open_in_memory()` for tests.
**Check:** Test opens an in-memory DB and reads `PRAGMA foreign_keys` = 1.

### S017 · Migration 0001 core
**Do:** Add `0001_core.sql` exactly as §B3 (household, setting, audit_log).
**Check:** Migration test passes on a fresh DB.

### S018 · Migration 0002 people
**Do:** Add `0002_people.sql` from §B3 (student, app_user, session, term, term_break).
**Check:** Migration test passes; inserting an `app_user` with an unknown role fails.

### S019 · Migration 0003 courses
**Do:** Add `0003_courses.sql` from §B3.
**Check:** Migration test passes.

### S020 · Migration 0004 schedule
**Do:** Add `0004_schedule.sql` from §B3.
**Check:** Migration test passes; `duration_min = 0` insert fails.

### S021 · Migration 0005 work
**Do:** Add `0005_work.sql` from §B3.
**Check:** Migration test passes.

### S022 · Migration 0006 books
**Do:** Add `0006_books.sql` from §B3.
**Check:** Migration test passes.

### S023 · Migration 0007 compliance
**Do:** Add `0007_compliance.sql` from §B3.
**Check:** Migration test passes.

### S024 · Migration 0008 integrations
**Do:** Add `0008_integrations.sql` from §B3.
**Check:** Migration test passes.

### S025 · Schema snapshot test
**Do:** Test that dumps `sqlite_master` (sorted) after all migrations and compares to `fixtures/schema.snapshot.sql`; generate the snapshot once.
**Check:** Snapshot test passes; changing a migration without updating the snapshot fails the test.

### S026 · Household repository
**Do:** `household/`: create, get, update (name, timezone, jurisdiction, day start/end). Validate timezone names.
**Check:** Unit tests for create/get/update and invalid timezone → `Invalid`.

### S027 · Students and derived age
**Do:** `students/`: create, list, update, archive. `age_on(birthdate, date)` and `age_today(tz)`. Never store age.
**Check:** Tests: age on the day before, on and after a birthday; archived students excluded from default list.

### S028 · Terms and breaks
**Do:** `terms/`: CRUD for terms and breaks; `is_school_day(date)` using term range, school-day set and breaks; `school_days_between(a,b)`.
**Check:** Tests with a term containing a one-week break.

### S029 · Blob store
**Do:** `blobs/`: content-addressed storage at `<data_dir>/blobs/<first2>/<sha256>`; `put(bytes) -> hash`, `get(hash)`, `exists`, `gc(referenced_hashes)`.
**Check:** Tests: same bytes → same hash, stored once; gc deletes unreferenced only.

### S030 · Audit log
**Do:** `audit::record(actor, action, target, detail)`. Add a helper used by every mutating service from here on.
**Check:** Test: a student create writes one audit row.

### S031 · Phase gate 1
**Do:** Re-read `IDEA.md`; record the drift checklist.
**Check:** Gate entry written; all yes.

---

## Phase 2 — Authentication and the command API

### S032 · Password and PIN hashing
**Do:** `auth/hash.rs`: argon2id `hash(secret)` / `verify(secret, hash)`; PINs must be 4–6 digits.
**Check:** Tests: verify succeeds/fails correctly; 3-digit PIN rejected.

### S033 · Sessions
**Do:** `auth/session.rs`: create (256-bit random id, CSRF token, 30-day expiry for guardians, 12-hour for students), validate, revoke, purge expired.
**Check:** Tests: expired session rejected; revoked session rejected.

### S034 · Actor and authorization helpers
**Do:** `auth/actor.rs`: `Actor {user_id, role, household_id, student_id}`; `require_guardian`, `require_member`, `require_student_scope(student_id)` per §B5.
**Check:** Tests: student actor fails `require_guardian` and passes scope only for its own id.

### S035 · PIN lockout
**Do:** Track failed PIN attempts per student; 5 failures → locked 5 minutes.
**Check:** Test: sixth attempt within the window returns `Forbidden` even with the right PIN.

### S036 · Command registry
**Do:** `hearth-api`: `Registry` mapping command name → async handler `(Ctx, serde_json::Value) -> CoreResult<Value>` plus declared minimum role. Unknown command → `NotFound`.
**Check:** Test registers a dummy command and calls it.

### S037 · Auth commands
**Do:** `auth.status`, `auth.setupGuardian` (only when no guardian exists; creates household + guardian), `auth.login`, `auth.loginStudentPin`, `auth.logout`, `auth.me`.
**Check:** Tests: second `setupGuardian` returns `Conflict`; login wrong password → `Forbidden`.

### S038 · Household and student commands
**Do:** `household.get/update`, `student.list/create/update/setPin/archive` with roles from §B4. Student role: `student.list` returns only self.
**Check:** Tests for each command.

### S039 · API test harness and authorization matrix
**Do:** Test helper `call(registry, actor, command, json)`. Table-driven test that, for every registered command, runs it as guardian, own student and sibling student and asserts the expected allow/deny. The table must grow with every new command (fail if a command is missing from the table).
**Check:** Matrix test passes and fails when a command is added without a row.

### S040 · Server: API route
**Do:** `hearth-server` lib: Axum router `POST /api/:command` → registry. Session cookie per §B5. Require `X-CSRF-Token` on all commands except `auth.status`, `auth.setupGuardian`, `auth.login`, `auth.loginStudentPin`. Map errors to HTTP codes per §B4.
**Check:** Integration test with a random port: setup → login → `student.create` with CSRF succeeds, without CSRF returns 403.

### S041 · Server: static web and SPA fallback
**Do:** Serve `web/dist` at `/`; unknown non-API paths return `index.html`.
**Check:** Integration test: `GET /week` returns the index HTML.

### S042 · Server: uploads
**Do:** `POST /api/upload` multipart → blob store → `attachment` row. Enforce `max_upload_mb`. Allow image/jpeg, image/png, image/webp, image/heic, application/pdf, audio/webm, audio/mp4, audio/mpeg, text/plain. Sniff content type from bytes.
**Check:** Test uploads `fixtures/uploads/tiny.png`; rejects an `.exe` disguised as `.png`.

### S043 · Configuration loading
**Do:** `config.rs`: read `hearth.toml` (§B11) with env overrides `HEARTH_<SECTION>_<KEY>`; write `hearth.example.toml` at repo root.
**Check:** Test: env var overrides file value.

### S044 · Health endpoint and server binary
**Do:** `GET /healthz` returns `{"ok":true,"version":…}`. `hearth-server` binary: `--config`, runs migrations, starts server.
**Check:** Integration test hits `/healthz`.

### S045 · CLI basics and demo seed
**Do:** `hearth-cli migrate --data-dir`, `hearth-cli seed --demo`: household "Demo Homeschool" in US-TX, America/Chicago; students "Eli" (born 11 years ago, 5th grade, blue) and "June" (born 6 years ago, 1st grade, orange); a fall term with a Thanksgiving-week break. (Categories, rhythms and books are added to the seed in later steps.)
**Check:** Running seed on a fresh dir then `student.list` via the API returns two students.

### S046 · Phase gate 2
**Do:** Re-read `IDEA.md`; record the drift checklist.
**Check:** All yes.

---

## Phase 3 — Desktop shell and household server

### S047 · Tauri app scaffold
**Do:** Create `crates/hearth-desktop` as a Tauri 2 app (src-tauri inside it) that loads the Vite dev server in dev and `web/dist` in release. Add to workspace.
**Check:** `cargo build -p hearth-desktop` succeeds.

### S048 · Desktop data directory and startup
**Do:** On launch, resolve the OS app-data dir, create it, open the DB, run migrations, load config from the app config dir.
**Check:** Unit test of the path/startup function with a temp dir.

### S049 · Desktop IPC bridge
**Do:** One Tauri command `invoke_api(command, payload)` that routes into the `hearth-api` registry using the desktop's current session.
**Check:** Rust test calls the bridge function directly with `auth.status`.

### S050 · Web API client
**Do:** `web/src/api/call.ts`: `call(command, payload)` uses Tauri `invoke('invoke_api', …)` when running inside Tauri, else `fetch('/api/'+command)` with credentials and the CSRF header. Typed error class from §B4. `useCommand`/`useMutationCommand` hooks with TanStack Query.
**Check:** Vitest tests both transports with mocks.

### S051 · Server as an embeddable library
**Do:** Expose `hearth_server::start(config, pool) -> Handle` and `Handle::stop()`.
**Check:** Test starts and stops the server twice on random ports.

### S052 · Household-server toggle
**Do:** Desktop commands `server.status`, `server.enableHousehold {port}`, `server.disableHousehold`: start/stop the embedded server bound to the LAN interface; return the URL(s). Persist the setting.
**Check:** Rust test enables on a random port, `GET /healthz` works, disable stops it.

### S053 · mDNS (optional)
**Do:** Behind feature `mdns`, advertise `hearth.local` while household mode is on. Failure logs a warning and never blocks.
**Check:** Builds with and without the feature.

### S054 · Desktop packaging smoke test
**Do:** Try `cargo tauri build --debug` (or the npm Tauri CLI) for the host OS. If bundling needs signing or missing system packages, record in `DEFERRED.md` and make sure the debug binary builds.
**Check:** Either the bundle or the debug binary is produced.

### S055 · Phase gate 3
**Do:** Re-read `IDEA.md`; record the drift checklist.
**Check:** All yes.

---

## Phase 4 — Web foundation (guardian shell, setup, settings)

### S056 · Router and placeholder pages
**Do:** React Router with every route in §B6; each page renders its title.
**Check:** Vitest renders each route.

### S057 · Shared UI kit
**Do:** `components/`: Button (primary, secondary), Pill, Chip, Card, SegmentedControl, Tabs, Field (label + input + error), ProgressBar, EmptyState, Dialog, Toast. Styled only with tokens. 44px minimum touch targets.
**Check:** Component tests with axe pass for each.

### S058 · Guardian app shell
**Do:** Sidebar exactly as the mockups: "Hearth", household name, nav (Today, Week planner, Lessons, Gradebook, Books, Compliance, Library, Community, Plugins), students list with color, "Open student portal", status footer ("Desktop mode · data stored on this computer · last backup …"). Stacks above content below 760px.
**Check:** Component test asserts nav order and labels; axe passes.

### S059 · First-run setup wizard
**Do:** `/setup`: guardian name, login, password; household name; jurisdiction (only verified packs: Texas); time zone (default from the browser). Calls `auth.setupGuardian`. Redirects to `/today`.
**Check:** Component test with mocked API.

### S060 · Login and student sign-in
**Do:** `/login` with guardian form and a "Student sign-in" panel: pick a student tile, enter PIN on a large keypad.
**Check:** Component tests for both paths, including lockout message.

### S061 · Settings: students
**Do:** List, add, edit: name, birthdate (shows computed age), grade label, color (palette), simplified mode, can see grades, can self-mark, set PIN.
**Check:** Component test adds a student and shows the age.

### S062 · Settings: terms and breaks
**Do:** Term editor with school days and breaks.
**Check:** Component test.

### S063 · Default block categories
**Do:** On household setup, seed categories: one academic category per student (student's color tint), Together, Life skills & outdoor, Meals, Appointment, Co-op. Settings page to edit labels, colors and compliance-subject mapping.
Extend `seed --demo` so the demo household gets these categories.
**Check:** Core test: new household has the defaults; new student adds its academic category.

### S064 · Errors, toasts, offline indicator
**Do:** Global error boundary; API errors become toasts; an offline indicator when the server is unreachable (household mode).
**Check:** Component test shows a toast on a mocked 422.

### S065 · End-to-end harness
**Do:** Playwright config that builds the web app, starts `hearth-server` with a temp data dir, and runs `e2e/`. First test: setup wizard → add two students → both appear in the sidebar.
**Check:** `npx playwright test` passes headless. Add e2e to `scripts/check.sh` behind `CHECK_E2E=1` and enable it in CI.

### S066 · Phase gate 4
**Do:** Re-read `IDEA.md`; compare the shell to `design/mockups/Today.dc.html` sidebar; record the drift checklist.
**Check:** All yes.

---

## Phase 5 — Scheduler and the week planner

### S067 · Block CRUD
**Do:** `scheduler/blocks.rs`: create/update/delete blocks with lanes (student ids and/or the together lane). Validate category belongs to the household; together-lane blocks may not also list students.
**Check:** Unit tests.

### S068 · Recurrence expansion
**Do:** `scheduler/expand.rs`: expand blocks (RRULE) plus exceptions into occurrences for `[from, to)` in the household time zone. Occurrence = block id, occurrence start, start, duration, lanes, status, source.
**Check:** Tests: weekly rule across a DST change keeps local 8:00; cancelled exception removes one; moved exception relocates one.

### S069 · Move with scope
**Do:** `move_occurrence(scope)`: `this` → `moved` exception; `following` → end original with UNTIL, create a new block from the new start; `all` → update the base block's time.
**Check:** Tests for each scope on a weekly block.

### S070 · Per-occurrence status
**Do:** Status on single blocks is a column; on recurring blocks it is a `status` exception per occurrence. `set_status(occurrence, status)`.
**Check:** Tests: marking Tuesday done does not mark Wednesday.

### S071 · Conflict detection
**Do:** `conflicts(from, to)`: overlapping occurrences sharing a lane (the together lane counts for every student; external events count for their student or all).
**Check:** Tests reproduce the mockup's Thursday case: dentist (external, June) overlaps Park time (together).

### S072 · Shift unfinished forward
**Do:** `shift_forward(course or student, from_date)`: unfinished lesson- or assignment-linked occurrences move to the next slot of the same course pattern on a school day; later ones cascade; pinned blocks never move; breaks skipped.
**Check:** Fixture week test: one unfinished Tuesday lesson pushes the rest forward by one slot and skips a break day.

### S073 · Day rhythms
**Do:** `rhythms/`: CRUD; `apply(rhythm, dates, students)` creates blocks with an idempotency key so re-applying the same date does not duplicate.
**Check:** Tests: applying twice yields one set of blocks.

### S074 · Totals
**Do:** `totals(from, to)`: hours per student per category kind (own academic, together, life & outdoor, meals), counting only non-external occurrences; also "done of total".
**Check:** Tests against a fixture week.

### S075 · Schedule and rhythm commands
**Do:** Register `schedule.*` and `rhythm.*` commands from §B4 with roles; student reads own lanes + together lane and may set status on own occurrences only when `can_self_mark`.
**Check:** Authorization matrix updated and passing.

### S076 · Week grid layout
**Do:** `/week`: header ("Fall term · week N", "Week of …"), Prev / This week / Next, Day/Week/Month segmented control, legend row and hint text as in `Main.dc.html`. Grid: time column, 5 day columns × one lane per student, 30-minute rows from household day start to day end, today column tinted.
**Check:** Component test renders lanes for two students and 14 rows for 8:00–15:00.

### S077 · Render blocks
**Do:** Place occurrences by lane and time; together-lane blocks span all student lanes of that day. Show title, time range when ≥ 2 slots, status pill (Plan / Now / Done) and an "Overlap" chip from the conflicts API. External events: dashed outline, read-only.
**Check:** Component test with fixture occurrences.

### S078 · Drag to move
**Do:** dnd-kit: drag a block to another day/time. Student blocks keep their lane; together blocks keep spanning. Optimistic update, rollback and toast on error. Recurring blocks open the scope dialog (S080) before saving.
**Check:** Component test simulates a drag and asserts `schedule.moveOccurrence` payload.

### S079 · Drag to resize
**Do:** Drag the bottom edge to change duration in 30-minute steps.
**Check:** Component test.

### S080 · Recurring scope dialog
**Do:** Dialog: "Only this one", "This and following", "All". Cancel restores the block.
**Check:** Component test for each choice.

### S081 · Keyboard alternative
**Do:** Focus a block, press Enter to pick up, arrows move by slot/day, Enter to drop, Escape to cancel. Announce position via an aria-live region.
**Check:** Component test moves a block with the keyboard only.

### S082 · Unscheduled tray
**Do:** Side panel "Unscheduled" listing lessons and assignments without a block (with "carried over from …" notes). Drag onto the grid creates a linked block in the item's student lane.
**Check:** Component test creates a block from the tray.

### S083 · Status cycling
**Do:** Clicking the pill cycles Plan → Now → Done → Plan via `schedule.setStatus`.
**Check:** Component test.

### S084 · Shift forward button
**Do:** "Shift unfinished forward" calls the API and shows a toast summarizing moves.
**Check:** Component test.

### S085 · Day rhythms panel
**Do:** List rhythms with block count and time span, "Apply" to the visible week. Rhythm editor in settings.
**Check:** Component test.

### S086 · Totals panel
**Do:** "This week, as scheduled": Done x of y, each student's own lessons, Together, Life skills & outdoor. Updates after moves.
**Check:** Component test.

### S087 · Add block dialog
**Do:** Title, category, lanes, date, start, duration, repeat (none / weekdays / weekly on chosen days / custom RRULE text) → `schedule.createBlock`.
**Check:** Component test builds `FREQ=WEEKLY;BYDAY=MO,WE` correctly.

### S088 · Day and Month views
**Do:** Day view: one day, all lanes, wider blocks. Month view: grid of days with block counts and done counts; clicking a day opens Day view.
**Check:** Component tests.

### S089 · Week planner end-to-end
**Do:** Extend `seed --demo` with the three rhythms from `Main.dc.html` (Standard weekday, Co-op Wednesday, Library & park Friday) applied to the current week. E2E: drag a block to another day, reload, it stays; move one occurrence of a recurring block with "Only this one"; others unchanged.
**Check:** Playwright passes.

### S090 · Phase gate 5
**Do:** Compare `/week` against `Main.dc.html` (layout, wording, behaviors); record the drift checklist.
**Check:** All yes.

---

## Phase 6 — Courses, lessons and the gradebook

### S091 · Subjects and courses
**Do:** `courses/`: subject CRUD (with compliance subject mapping), course CRUD (grading scheme, category weights summing to 100 for `weighted`), enrollment.
**Check:** Tests: weights not summing to 100 → `Invalid`.

### S092 · Units and lessons
**Do:** `lessons/`: CRUD, ordering, status transitions, `board(student)` → to do / in progress / done.
**Check:** Tests.

### S093 · Manual assignments
**Do:** `assignments/`: create/update/delete with items, due date, category, points; list by student and due window.
**Check:** Tests.

### S094 · Grade math
**Do:** `grading/`: weighted percent by category (blank scores excluded, not zero), points, letter table (A ≥ 93, A- ≥ 90, B+ ≥ 87, B ≥ 83, B- ≥ 80, C+ ≥ 77, C ≥ 73, C- ≥ 70, D below), mastery 1–4 average, complete/not yet.
**Check:** Table tests including blanks and empty categories.

### S095 · Course, lesson, assignment and grade commands
**Do:** Register `course.*`, `lesson.*`, `assignment.*` (manual), `grade.set`, `gradebook.course`. Students: read own assignments and (if `can_see_grades`) own grades.
**Check:** Authorization matrix passes.

### S096 · Gradebook page
**Do:** `/gradebook` per `Gradebook.dc.html`: student toggle, course cards with averages, assignments table (assignment, category, due, status chip, score input, grade), note "Blank scores are excluded, not counted as zero", lessons mini-board.
**Check:** Component test: typing a score updates the course average.

### S097 · Lessons page
**Do:** `/lessons`: per-student board To do / In progress / Done with drag between columns and course filter.
**Check:** Component test.

### S098 · Course editor
**Do:** Create/edit course: subject, grade band, grading scheme, weights, linked textbook (after Phase 7), enrollments.
**Check:** Component test.

### S099 · Grading queue component
**Do:** Reusable list of submissions needing grading (used on Today and Gradebook).
**Check:** Component test.

### S100 · Gradebook end-to-end
**Do:** E2E: create a weighted course, add two assignments, enter scores, average shows the expected value.
**Check:** Playwright passes.

### S101 · Phase gate 6
**Do:** Record the drift checklist.
**Check:** All yes.

---

## Phase 7 — Books: reading log and textbooks

### S102 · Books and ISBN handling
**Do:** `books/`: book CRUD (kind `reading` or `textbook`); ISBN-10/13 validation, check digit, ISBN-10 → 13 conversion.
**Check:** Tests with valid and invalid ISBNs (use `9781934124215`, the ISBN printed for AoPS *Prealgebra*, as one valid case).

### S103 · Open Library lookup
**Do:** `OpenLibraryClient` trait + HTTP implementation (by ISBN → title, authors, publisher, pages). Fixture implementation for tests. Lookup failure falls back to manual entry.
**Check:** Tests use the fixture; no live network.

### S104 · Reading log
**Do:** Start, log session (date, minutes, pages, chapters), finish, abandon; "read together" flag; stats: books per term, pages per week, days to finish.
**Check:** Tests.

### S105 · Comprehension checks
**Do:** Attach to a reading entry: questions (guardian-written), narration audio, narration text, or a report (links a submission). Statuses waiting / submitted / checked.
**Check:** Tests.

### S106 · Textbooks
**Do:** `textbook.add` (book + student + course), series name/position, companions (e.g. "Solutions Manual (owned)"), status in use / finished / queued; finishing promotes the next queued book in the same series for that student.
**Check:** Tests: finishing 1B promotes 1C.

### S107 · Structure trees
**Do:** CRUD for structure nodes (chapter, section, problem set, page range, lesson step). `quickEntry`: chapters count, optional titles, sections per chapter (list), exercises per section (list), chapter-end sets (e.g. "Review Problems", "Challenge Problems").
**Check:** Tests: quick entry builds the expected tree.

### S108 · Structure pack import/export
**Do:** Import/export `hearth-structure/1` (§B8). Reject any of `text`, `problem_text`, `content`, `solution`, `body` keys anywhere. Never export answer keys.
**Check:** Tests: a pack with `problem_text` is rejected; export round-trips.

### S109 · Progress and projected finish
**Do:** Count done vs total units; project finish date from remaining units ÷ pace over school days (terms, school-day set, breaks).
**Check:** Tests: changing pace changes the date; a break pushes it later.

### S110 · Book commands
**Do:** Register `book.*`, `reading.*`, `textbook.*`, `structure.*`. Students: read own textbooks and reading log, log own sessions.
**Check:** Authorization matrix passes.

### S111 · Books page: textbooks tab
**Do:** `/books?tab=textbooks` per `Books.dc.html`: textbook cards (student/course chips, title, publisher/authors/pages/ISBN, companions, chapter strip, current chapter, pace slider, projected finish "breaks included", links, "Build assignments"), empty card for a course with no textbook, "Textbook shelf" aside with statuses, and the note that Hearth stores structure and the answer key, never the book's text.
**Check:** Component test: moving the pace slider changes the projected date.

### S112 · Add book dialog
**Do:** ISBN field with lookup; webcam/tablet barcode scan via the browser `BarcodeDetector` API when available (hidden when not); manual entry; choose reading or textbook.
**Check:** Component test with a mocked lookup.

### S113 · Structure editor
**Do:** `/books/textbooks/:id/structure`: quick entry form and an editable tree.
**Check:** Component test.

### S114 · Books page: reading log tab
**Do:** `/books?tab=reading`: per student "Reading now" card and finished list with dates and check status; log session and finish dialogs.
**Check:** Component test.

### S115 · Demo seed: books
**Do:** Extend `seed --demo`: Eli — *Prealgebra* (Art of Problem Solving; ISBN 9781934124215; 15 chapters, chapter titles left blank for the guardian, no section data) in use for Math 5; *Introduction to Algebra* queued. June — *Beast Academy 1B* in use for Math 1, 1A finished, 1C and 1D queued (titles only). Reading log entries using public-domain titles only.
**Check:** Seed runs; `textbook.list` returns the expected books.

### S116 · Phase gate 7
**Do:** Compare `/books` with `Books.dc.html`; record the drift checklist (especially question 7).
**Check:** All yes.

---

## Phase 8 — Assignment builder

### S117 · Template loader
**Do:** `templates/`: load `packs/templates/*.json` (§B8), validate, store in `assignment_template`. Write the seven built-in templates: `aops-section`, `aops-chapter-review`, `beast-academy-lesson`, `workbook-pages`, `read-narrate`, `writing-draft-revise`, `custom`, with steps worded as in `AssignmentBuilder.dc.html` and PROJECT.md §8.15.
**Check:** Tests load all seven.

### S118 · Generate preview
**Do:** `generate_preview(textbook, nodes, template, steps_enabled, range, answer_mode, grading_mode)` → assignment drafts with items labeled from the template pattern (e.g. `4.3.1`…`4.3.6`) or page ranges (`pp. 34–37`).
**Check:** Tests: range 1–6 yields six items; invalid range → `Invalid`.

### S119 · Pacing
**Do:** Assign due dates: one unit per selected weekday, skipping non-school days and breaks.
**Check:** Tests: Mon–Thu pacing across a break.

### S120 · Place into the schedule
**Do:** For each generated assignment, link to the student's block for that course's subject on its due date; if none exists, create a block at the rhythm's default time for that category.
**Check:** Tests: generated assignment appears in `schedule.listRange`.

### S121 · Answer keys
**Do:** `answers/keys.rs`: set/list answer keys per textbook and problem label (guardian only). Never returned to student actors; never included in structure packs.
**Check:** Tests plus authorization matrix rows.

### S122 · Answer normalization
**Do:** `answers/normalize.rs`: parse integers, decimals, fractions, mixed numbers (`1 1/2`), negatives, percents, and simple expressions (`+ - * / ^`, parentheses) to exact rationals where possible; compare by value; optional lowest-terms requirement; trim/case-fold plain text answers.
**Check:** At least 40 table-driven cases pass (e.g. `3/6` = `1/2` unless lowest terms required; `0.5` = `1/2`; `1 1/2` = `3/2`).

### S123 · Auto-check on submit
**Do:** When an assignment's grading mode is `auto`, compare each final answer to the key: `correct`, `incorrect`, or `unchecked` (no key). Any incorrect or unchecked item puts the submission in the grading queue with its photos.
**Check:** Tests.

### S124 · Self-check flow
**Do:** Grading mode `self`: after submit the student sees a "Check with your solutions manual" step, marks items fixed, re-submits; the guardian reviews. No solutions are stored by Hearth.
**Check:** Tests of the state transitions.

### S125 · Builder commands
**Do:** Register `template.list`, `assignment.generatePreview`, `assignment.generateCommit`, `answerKey.list`, `answerKey.set`.
**Check:** Authorization matrix passes.

### S126 · Assignment builder page
**Do:** `/books/textbooks/:id/builder` per `AssignmentBuilder.dc.html`: book toggle, template chips, structure panel (with statuses), steps checklist, range inputs, "How the student answers", "Grading" with its explanation, school-day toggles, plan text, "Generate and schedule", and the "What <student> sees" preview, plus the structure-only note.
**Check:** Component test: changing the range updates the preview items.

### S127 · Answer key entry
**Do:** Guardian-only grid: problem labels for the selected section/problem set → answer inputs, "lowest terms" toggle per item.
**Check:** Component test.

### S128 · Builder end-to-end
**Do:** E2E with a fixture textbook (fictional "Sample Math 5" structure pack): generate three section assignments Mon–Thu across a break; they appear on the week planner on the right days.
**Check:** Playwright passes.

### S129 · Phase gate 8
**Do:** Compare with `AssignmentBuilder.dc.html`; record the drift checklist.
**Check:** All yes.

---

## Phase 9 — Student portal and submissions

### S130 · Student shell and layout selection
**Do:** Student session → `/student/*`. Pick layout per §B6: desktop (≥1100px, fine pointer), tablet (600–1099px or coarse pointer), phone (<600px); `simplified_mode` forces the younger-student tablet layout. Student shell never renders guardian navigation.
**Check:** Component tests for each layout choice.

### S131 · Student Today
**Do:** Today's occurrences from own lanes and the together lane, with times and Now highlighting; check-off when `can_self_mark`.
**Check:** Component test.

### S132 · Student assignment list
**Do:** "My work": due today, this week, overdue.
**Check:** Component test.

### S133 · Assignment detail, desktop
**Do:** Per `StudentWeb.dc.html`: header with course and due, status pill, steps checklist (saved to the draft), exercises table (problem label, final-answer input, per-item "Add photo"), "Upload all pages at once", "Turn in" with the answered/photo count.
**Check:** Component test: answering and turning in calls `submission.submit` with all answers.

### S134 · Typed work editor
**Do:** Simple rich-text editor (bold, italic, numbered list) storing sanitized HTML; autosave the draft every few seconds and on blur; word count; "Saved just now".
**Check:** Component test: sanitizer strips `<script>`.

### S135 · Uploads from browser and tablet
**Do:** File input with `accept="image/*,application/pdf"` and `capture="environment"` on touch devices; downscale images client-side to max 2400px long edge before upload; show thumbnails; delete before turn-in.
**Check:** Component test with a fixture image.

### S136 · Audio narration
**Do:** MediaRecorder-based recorder (record / stop / re-record) uploading `audio/webm` or `audio/mp4`; fall back to file upload when unsupported.
**Check:** Component test with a mocked MediaRecorder.

### S137 · Younger-student tablet layout
**Do:** Per `StudentTablet.dc.html`: big greeting, "Hear it" (speechSynthesis reads the day or the steps aloud), large day tiles with check-off, current task card (numbered steps, "Take a photo", "I did it"), story card with "Tell what happened" recording. Targets ≥ 56px.
**Check:** Component test in a 1180×820 viewport; axe passes.

### S138 · Phone layout
**Do:** Per `KidPortal.dc.html`: header, Today / My work / Reading tabs at the bottom, same data.
**Check:** Component test in a 390×844 viewport.

### S139 · Student books
**Do:** Reading now with "Log reading" (minutes, chapters), finished list; textbook progress (read-only).
**Check:** Component test.

### S140 · Student grades and portfolio
**Do:** Grades view only when `can_see_grades`; portfolio view of starred items (read-only).
**Check:** Component test hides grades when not permitted.

### S141 · Guardian submission review
**Do:** `/review/:id`: answers with auto-check results, photos (zoomable), audio player, typed text with inline comments, grade entry by the course scheme, "Return for revision" with feedback.
**Check:** Component test.

### S142 · Kiosk mode
**Do:** Desktop menu "Open student window": a separate window locked to one student's portal; leaving requires the guardian password.
**Check:** Rust test of the lock state machine.

### S143 · Student authorization sweep
**Do:** Extend the matrix: every student-facing command tested as own student and sibling; attachments of a sibling are not downloadable.
**Check:** Matrix passes.

### S144 · Student portal end-to-end
**Do:** E2E at tablet viewport: student signs in with PIN, answers two problems, adds a photo, turns in; guardian sees auto-check results and grades; student sees the grade (permission on).
**Check:** Playwright passes.

### S145 · Phase gate 9
**Do:** Compare the three student layouts with their mockups; answer drift questions 3 and 4 with care.
**Check:** All yes.

---

## Phase 10 — Compliance and program windows (client side)

### S146 · Compliance pack loader
**Do:** `compliance/packs.rs`: load `packs/compliance/*/pack.yaml` (format from PROJECT §8.12 plus `verified`), validate, upsert `jurisdiction` and `requirement`. Only `verified: true` packs are selectable.
**Check:** Tests load a valid fixture; reject a pack missing sources.

### S147 · Texas pack
**Do:** Write `packs/compliance/us-tx/pack.yaml` from PROJECT §8.12: written withdrawal stating the start date (one-time, per previously enrolled student); bona fide curriculum in visual form covering reading, spelling, grammar, mathematics and good citizenship (continuous); TEFA (optional, window from the program feed `us-tx/tefa`); attendance log and portfolio (recommended). Sources: TEA home-schools correspondence page and THSC. `verified: true`, `last_verified: 2026-11-12`.
**Check:** Loader test passes on the real pack.

### S148 · Evaluation
**Do:** `compliance/evaluate.rs`: produce tasks and statuses per household and student (one-time tasks per student with `previously_enrolled`, continuous rules, recommended items).
**Check:** Tests with a two-student fixture household.

### S149 · Subject coverage
**Do:** Map each student's courses (via subject compliance mapping) to the jurisdiction's required subjects; report covered-by and gaps.
**Check:** Test reproduces the mockup gap: June has no course mapped to Grammar.

### S150 · Documents
**Do:** Withdrawal-letter template filled from household and student data (markdown now; PDF in Phase 12).
**Check:** Snapshot test of the filled template.

### S151 · Feed signature verification
**Do:** `programs/verify.rs`: ed25519 verify of feed bytes with the bundled public key; reject unsigned, tampered or older-version feeds.
**Check:** Tests with fixture feeds: valid, tampered, older.

### S152 · Feed client
**Do:** `programs/client.rs`: fetch `feeds.url/<jurisdiction>.json` and `.sig`; verify; upsert `program_window`, sources and history; set `last_checked_at`; on any failure keep the last good state and record the error. Disabled (with reason) when `feeds.url` is empty.
**Check:** Tests with a local fixture HTTP server.

### S153 · Window state helpers
**Do:** For a window: status, countdown text, projected vs official, timeline positions for a month range, reminder times (1 day before open, 7 days before close).
**Check:** Tests for all four statuses using fixture feeds.

### S154 · Follow a window
**Do:** `program.follow` creates a tentative calendar block (category Appointment, together lane) for the projected window; when official dates arrive the block moves itself; reminders created; `program.unfollow` removes them.
**Check:** Test: projected → announced feed moves the block.

### S155 · Feed polling job
**Do:** Poll on app start and every `poll_hours`; `program.syncNow` forces a poll. Never blocks the UI.
**Check:** Test with a fake clock.

### S156 · Compliance commands
**Do:** Register `compliance.*` and `program.*` (guardian only).
**Check:** Authorization matrix passes.

### S157 · Compliance page
**Do:** `/compliance` per `Compliance.dc.html`: header with pack version and last verified, filter pills, green status banner with sources, the program-window card (status pill, headline and sub text from state, month timeline with dashed projected band or solid official band and today marker, legend, "Where this comes from" sources with checked time, "Check sources now", "Add projected window to calendar" / "On your calendar", official link, change history, feed signature line), requirement cards, subject coverage table, generated letter preview.
**Check:** Component tests render each of the four window states from fixtures.

### S158 · Evidence on tasks
**Do:** Attach proof (upload) to a task; mark done.
**Check:** Component test.

### S159 · Feed fixtures for UI and e2e
**Do:** `fixtures/feeds/us-tx.{projected,announced,open,closed}.json` (+ signatures with a test key). The projected fixture reflects the real state on 2026-11-12: 2027–28 dates not announced, projection "early February 2027" based on the 2026 cycle (opened Feb 4, 2026; close extended from Mar 17 to Mar 31), watch item for the 2027 legislative session (Jan 12 – May 31, 2027).
**Check:** Fixtures verify with the test key.

### S160 · Compliance end-to-end
**Do:** E2E: serve the "announced" fixture; the card shows official dates; follow → calendar event exists; swap to "open" → countdown shows; swap to a tampered file → previous state kept and an error shown in sources.
**Check:** Playwright passes.

### S161 · Phase gate 10
**Do:** Answer drift question 6 with care; record the checklist.
**Check:** All yes.

---

## Phase 11 — Program-feed watcher (service side)

### S162 · Watcher crate
**Do:** Create `crates/hearth-feedwatch` (bin). Load `feeds/sources/*.yaml` (§B9). Write `feeds/sources/us-tx-tefa.yaml`.
**Check:** Unit test parses the source file.

### S163 · Fetcher and snapshots
**Do:** Fetch with a 20 s timeout and an identifying user agent; store snapshots under `feeds/snapshots/<program>/<timestamp>.html`; one request per source per run.
**Check:** Test against a local fixture server.

### S164 · Date extraction
**Do:** Extract candidate open/close dates and times (e.g. "February 4", "9 a.m. CT", "11:59 p.m. CT") from page text with the configured patterns; output structured candidates with the matched text as evidence.
**Check:** Tests on saved fixture HTML pages written for the test (no live fetch): one with no dates, one with an announcement, one with an extension.

### S165 · Diff to pending
**Do:** Compare candidates to the published record; on difference write `feeds/pending/<program>-<timestamp>.json` with before, after and evidence.
**Check:** Test produces exactly one pending file for the extension fixture.

### S166 · Keys
**Do:** `hearth-cli feed keygen` writes `feeds/public.key` and prints the secret key once (to be stored as `HEARTH_FEED_SK`). Add a check that fails if any file matching `*.sk` or containing a secret-key header is committed.
**Check:** Test generates a pair; the guard test fails on a planted secret file.

### S167 · Approve, sign, verify
**Do:** `hearth-cli feed approve <pending-id> --by <name>` merges into `feeds/published/<jurisdiction>.json` (bumps version, appends history); `feed sign` writes the `.sig` using `HEARTH_FEED_SK`; `feed verify` checks a file.
**Check:** Tests on fixtures.

### S168 · Projections
**Do:** `hearth-cli feed project <program> --cycle <next>`: create a `projected` window from the previous cycle (same month, labeled estimate, with `basis`).
**Check:** Test produces "projected opens 2027-02" from the 2026 cycle fixture.

### S169 · Pipeline test
**Do:** End-to-end on fixtures: snapshot change → pending → approve → sign → client (Phase 10) verifies and updates the DB.
**Check:** Test passes.

### S170 · Operations guide
**Do:** `docs/FEED_OPERATIONS.md`: running the watcher on a schedule, reviewing pending changes against the official page, approving, signing, publishing to static hosting, rotating keys. Add hosting and key custody to `DEFERRED.md`.
**Check:** File exists.

### S171 · Phase gate 11
**Do:** Record the drift checklist.
**Check:** All yes.

---

## Phase 12 — Portfolio, PDFs and export

### S172 · Portfolio core
**Do:** `portfolio/`: star/unstar submissions, attachments and notes; list by student, term, subject; monthly nudge when a subject has fewer than two samples in the month.
**Check:** Tests.

### S173 · PDF engine
**Do:** Choose the PDF approach per §B2 and record an ADR. Render a one-page test document.
**Check:** Test produces a valid non-empty PDF (starts with `%PDF`).

### S174 · Portfolio PDF
**Do:** Cover page, one section per subject with captioned samples (images scaled), reading log table, attendance and hours summary, optional grades.
**Check:** Test renders from a fixture household.

### S175 · Other PDFs
**Do:** Withdrawal letter PDF; report card PDF per student per term.
**Check:** Tests.

### S176 · Attendance and hours
**Do:** Derive attendance days and hours per subject from done occurrences and category compliance mapping (life blocks count only where mapped).
**Check:** Tests.

### S177 · JSON export and import
**Do:** `export.json` → zip with `export.json` (`hearth-export/1`) + blobs; `import.preview` shows counts and conflicts; `import.apply` restores into an empty household.
**Check:** Round-trip test: export, import into a fresh DB, re-export, identical except timestamps.

### S178 · CSV export
**Do:** One CSV per table in a zip.
**Check:** Test.

### S179 · Portfolio and export UI
**Do:** Star buttons on submissions and photos; `/portfolio/:studentId` with term filter and "Build PDF"; Settings → Export / Import with preview.
**Check:** Component tests.

### S180 · Phase gate 12
**Do:** Answer drift question 10 with care; record the checklist.
**Check:** All yes.

---

## Phase 13 — Today dashboard and calendar output

### S181 · ICS output
**Do:** Generate RFC 5545 calendars per student and per household from occurrences (RRULE preserved for recurring blocks). Secret-token URLs; rotate command.
**Check:** Tests parse the output with the `icalendar` crate.

### S182 · ICS route
**Do:** `GET /ics/:token.ics` on the server (works in household mode on the LAN).
**Check:** Integration test.

### S183 · Today aggregate
**Do:** `today.summary`: per student now/next, done of total, due count, reading now; "Needs you" items (submissions to grade, overlaps, carried-over work, compliance tasks due, program windows opening within 30 days); coming up (next 7 days incl. external events and breaks).
**Check:** Tests against the demo seed.

### S184 · Today page
**Do:** `/today` per `Today.dc.html`: header with term day, quick actions (Log reading, Add a note or photo, Open week planner), student cards with Now/Next and progress, Needs you list with actions, Compliance card, Coming up, Reading this term.
**Check:** Component test.

### S185 · Quick capture
**Do:** "Add a note or photo": text and/or photo attached to a student and subject; optional star to portfolio.
**Check:** Component test.

### S186 · Phase gate 13
**Do:** Record the drift checklist.
**Check:** All yes.

---

## Phase 14 — Backup, quality and the v0.1 release

### S187 · Automatic backups
**Do:** Daily snapshot using SQLite `VACUUM INTO` plus a blobs manifest; retention `keep_daily`; `backup.list`, `backup.restorePreview`, `backup.restore`.
**Check:** Tests: restore returns data to the snapshot state.

### S188 · Backup settings UI
**Do:** Destination folder, retention, "Back up now", last backup shown in the sidebar footer.
**Check:** Component test.

### S189 · Encryption at rest (optional)
**Do:** Behind feature `sqlcipher`, encrypt the DB with a key derived from the guardian password. If the build toolchain makes this impractical, log in `DEFERRED.md`.
**Check:** Builds with the feature off; with it on, either tests pass or the deferral is logged.

### S190 · Accessibility sweep
**Do:** Playwright + axe on every route in desktop, tablet and phone viewports; fix all WCAG AA violations; verify every drag has its keyboard path.
**Check:** Zero axe violations.

### S191 · Performance check
**Do:** Seed a heavy week (3 students, 200 occurrences); measure drag response and initial render.
**Check:** Week view renders in under 1 s and a drag commits in under 150 ms on CI hardware (log numbers in `PROGRESS.md`).

### S192 · Desktop installers
**Do:** Build installers for the host OS (unsigned). Record signing/notarization in `DEFERRED.md`.
**Check:** Installer artifact produced.

### S193 · User guide
**Do:** `docs/USER_GUIDE.md`: install, first run, add students, plan a week, textbooks and the builder, student sign-in on a tablet or browser, compliance, backups.
**Check:** File exists.

### S194 · v0.1 release gate
**Do:** Run `CHECK_E2E=1 scripts/check.sh`; answer the full drift checklist; compare every MVP screen with its mockup; tag `v0.1.0`; write release notes.
**Check:** All checks pass; all drift answers yes; tag exists.

---

## Phase 15 — v0.2: calendars, library, plugins

### S195 · Calendar sync engine
**Do:** `calendar/sync.rs`: provider trait (list changes since token, upsert, delete), source-of-truth rules (Hearth owns its blocks; providers own theirs), ghost external events, adopt, etag-based incremental sync.
**Check:** Tests with an in-memory fake provider.

### S196 · Google adapter
**Do:** OAuth loopback + PKCE on desktop using `calendar.google.client_id`; Calendar API events sync. When no client id is configured, the UI shows "Not configured" and nothing is attempted. Log app registration in `DEFERRED.md`.
**Check:** Tests with mocked HTTP.

### S197 · Microsoft adapter
**Do:** Same pattern with Microsoft Graph.
**Check:** Tests with mocked HTTP.

### S198 · CalDAV adapter
**Do:** Discover calendars; sync VEVENTs with etags; supports iCloud/Fastmail/Nextcloud style servers.
**Check:** Tests against a fixture CalDAV responder.

### S199 · Calendar settings and ghost blocks
**Do:** Settings → Calendars (connect, choose calendars, map to student or household); week planner shows external events as dashed ghost blocks with "Adopt".
**Check:** Component tests.

### S200 · Resource directory pack
**Do:** Pack format for resources; seed pack `packs/resources/core.json` with the eight entries shown in `Library.dc.html` (names, URLs, costs, tags, descriptions as written there).
**Check:** Loader test.

### S201 · Link checker
**Do:** Weekly job: HEAD then GET fallback, 15 s timeout, records status and checked date; dead links are never shown as live.
**Check:** Tests with a local server returning 200/404/timeout.

### S202 · Library: materials
**Do:** `/library?tab=materials` per `Library.dc.html`: search, subject chips, cards with cost pill, tags, link status line, "Add to a course", "Open".
**Check:** Component test filters by subject.

### S203 · Research pack and maintainer tool
**Do:** Research pack format; seed `packs/research/core.json` with exactly the four verified entries in `Library.dc.html`. `hearth-cli research add --doi <doi>` fetches metadata from OpenAlex for maintainers (network only in the CLI, never in tests).
**Check:** Loader test; CLI test with a fixture response.

### S204 · Library: research
**Do:** `/library?tab=research`: category list with counts, "Peer-reviewed only" toggle, evidence and design chips, empty-category message.
**Check:** Component test: toggle hides non-peer-reviewed entries.

### S205 · Content-pack plugins
**Do:** Install `.hpack` (zip) after manifest validation (§B8); enable/disable; provides courses, templates, resources, studies, calendar overlays, compliance (unverified packs stay hidden), structure.
**Check:** Tests install, disable and uninstall a fixture pack.

### S206 · Example faith-studies pack
**Do:** `fixtures/packs/example-faith.hpack`: a course with placeholder lessons and a calendar overlay with two placeholder dates, clearly labeled as an example.
**Check:** Installs and the course appears.

### S207 · Plugins page
**Do:** `/plugins`: installed packs, install from file, enable toggle, what each provides.
**Check:** Component test.

### S208 · Draft state packs
**Do:** Pack skeleton generator `hearth-cli pack new-state <code>`; create skeletons for five states under `packs/compliance/_drafts/` with empty requirements, `verified: false`. Do not fill in legal requirements; they need a maintainer.
**Check:** Drafts never appear in the jurisdiction picker (test).

### S209 · v0.2 gate
**Do:** Full checks, drift checklist, tag `v0.2.0`.
**Check:** All pass.

---

## Phase 16 — v0.3: self-hosting and assessment

### S210 · Docker image
**Do:** Multi-stage Dockerfile for `hearth-server` (web assets included); `docker-compose.yml` with a volume for data.
**Check:** `docker build` succeeds if Docker is available; otherwise log in `DEFERRED.md` and validate the Dockerfile syntax.

### S211 · PostgreSQL support
**Do:** Feature `postgres`: same migrations adapted per dialect; repository layer runs on both; CI matrix runs core tests on both (Postgres via service container).
**Check:** Tests pass on SQLite; on Postgres when available.

### S212 · External results
**Do:** Record external assessment results (name, date, scale score, percentile, attachment); progress chart per student.
**Check:** Tests and component test.

### S213 · Assessment pack format
**Do:** YAML format from PROJECT §8.6 with JSON-Schema validation.
**Check:** Validator tests.

### S214 · Fixed-form and branching delivery
**Do:** Engine delivers sections in the student portal; item types: multiple choice, numeric, short text, upload, parent-scored read-aloud; branching by section score.
**Check:** Engine tests with a fixture pack.

### S215 · Scoring and placement report
**Do:** Skills profile and placement rule from the pack; guardian report page.
**Check:** Tests.

### S216 · Demo assessment pack
**Do:** Tiny fictional pack labeled "Demo only, not for placement".
**Check:** Installs and runs end to end.

### S217 · Transcript PDF
**Do:** Courses, grades, credits by year.
**Check:** Test renders.

### S218 · Shareable structure packs
**Do:** Export a textbook's structure as a pack with a `review_status`; import with status shown.
**Check:** Round-trip test; answer keys absent.

### S219 · v0.3 gate
**Do:** Full checks, drift checklist, tag `v0.3.0`.
**Check:** All pass.

---

## Phase 17 — v0.4: community and code plugins

### S220 · Community client
**Do:** Crate `hearth-community-client` using the Matrix Rust SDK: sign in (guardian only), list rooms, send/receive, create group. Homeserver URL from config; absent = feature hidden.
**Check:** Tests against a mocked homeserver.

### S221 · Discovery service
**Do:** Crate `hearth-discovery` (Axum + Postgres): opt-in profiles with coarse location (county or metro only), age bands, approach, interests; search API; rate limits.
**Check:** Tests: no endpoint accepts precise coordinates.

### S222 · Community UI
**Do:** `/community`: groups, direct messages, local events with "Add to calendar", share lesson plans and packs. Guardian only.
**Check:** Component tests.

### S223 · Student exclusion
**Do:** Router and API refuse every community route and command for student sessions.
**Check:** Matrix and e2e test: a student session gets 403 on all community paths.

### S224 · Moderation
**Do:** Report, block, group moderator roles, new-account rate limits, code of conduct page.
**Check:** Tests.

### S225 · WASM code plugins
**Do:** Extism host with capability-checked host functions (read/write specific entities, add a report, network to listed domains); install shows requested capabilities for guardian approval.
**Check:** Tests: a plugin without a capability is denied.

### S226 · Example code plugin
**Do:** Small WASM plugin that adds a "Reading minutes by week" report.
**Check:** Installs and renders.

### S227 · v0.4 gate
**Do:** Full checks, drift checklist (question 3 with care), tag `v0.4.0`.
**Check:** All pass.

---

## Phase 18 — v0.5: hosted mode, adaptive testing, mobile

### S228 · Multi-tenant hosted mode
**Do:** Household isolation enforced in every query; tenant-scoped blob storage; signup flow for guardians only.
**Check:** Isolation test suite: no cross-household reads.

### S229 · Privacy controls
**Do:** Per-household full export and deletion; guardian-created student accounts only; consent records. Log legal review in `DEFERRED.md`.
**Check:** Tests: deletion removes all rows and blobs.

### S230 · Adaptive assessment
**Do:** IRT module (Rasch and 2PL): ability estimation with standard error, maximum-information item selection, stopping rule; only enabled for packs that ship calibrated parameters.
**Check:** Simulation tests on synthetic banks recover known abilities within tolerance.

### S231 · Mobile builds
**Do:** Tauri mobile targets for iOS and Android if host tooling exists; otherwise log in `DEFERRED.md`.
**Check:** Build produced or deferral logged.

### S232 · Final release
**Do:** Full checks, full drift checklist, release notes for v0.5.0, update `README.md`.
**Check:** All pass; tag `v0.5.0`.
