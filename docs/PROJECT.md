# Hearth — Project Write-up (Technical)

**Working name:** Hearth (placeholder, trademark search pending)
**Version:** 0.2 draft, November 2026 (adds program-window sync, textbooks and assignment builder, web/tablet student portal, portfolios)
**Owner:** Nicholas Foley
**Status:** Approved for build. Part A is the design; Part B is the implementation reference the build plan points to. `IDEA.md` outranks this file.

---

# Part A — Design

## 1. Summary

Hearth is a local-first homeschool management application. It ships as a downloadable desktop app (in the same sense as Notion or Discord: a self-contained program, no server required) and the same codebase can also run as a self-hosted server in Docker or as a hosted website. It covers the whole operating loop of a homeschool household: who the students are, what they are learning, when it happens, how they are doing, what the law requires, and where to find materials, research and other families.

The core bet is that the household's data lives on the household's machine by default. Networked features (calendar sync, the community, content-pack updates) are opt-in layers on top, never prerequisites.

## 2. Goals and non-goals

### Goals

The application must run fully offline on Windows, macOS and Linux from a single installer, and the same core must be deployable as a server for families who want web access or multiple devices. It must handle multiple students of different ages, each with their own courses, schedule lanes, grades and reading history. Rescheduling must be cheap: drag a block, and anything that depends on it moves with it. Academic and non-academic time (chores, meals, exercise, park time, car work, gardening) are first-class citizens on the same calendar. Compliance obligations are computed from the household's jurisdiction rather than remembered by the parent. Everything the app knows can be exported in open formats.

### Non-goals (for v1)

Hearth is not a curriculum publisher; it organizes and links to curricula rather than writing them. It does not attempt standardized, norm-referenced testing; it records results from external tests and provides a framework for placement checks authored by educators. It does not replace a lawyer or a state's department of education; compliance packs cite their sources and carry a last-verified date. Real-time video classes and payments are out of scope.

## 3. Users and roles

| Role | Description | Can see |
|---|---|---|
| Guardian (admin) | Parent who owns the household. Full control. | Everything in the household |
| Co-teacher | Second parent, tutor or co-op teacher with scoped access. | Students and courses they are assigned to |
| Student | Child with their own login (PIN or password). | Only their own schedule, assignments, grades if the guardian allows, reading log, and submissions |
| Community member | A guardian who has opted into the community. Never a student. | Public groups, their own conversations, opt-in profile info |
| Content author | Educator or experienced parent who writes assessment packs, lesson plans, resource lists or plugins. | Authoring tools; no household data |

Students are deliberately excluded from the community layer. See section 10.

## 4. Competitive landscape

| Product | Model | What it does well | Gap relative to Hearth |
|---|---|---|---|
| Homeschool Planet | Hosted SaaS, ~$85/yr | Drag-and-drop calendar, automatic rescheduling, 3,000+ publisher lesson plans in a marketplace, Google/iCal/ICS sync | Cloud-only, subscription, no compliance engine, no community, no research library |
| Homeschool Panda | Hosted SaaS + mobile apps | Social network for homeschoolers (messenger, groups, nearby families by teaching style and faith), student login with book scanning, shared lesson plans | Cloud-only, community-first with lighter planning depth, no local option |
| Homeschool Fox | Hosted SaaS | Compliance data for all 50 states + DC, notice-of-intent generation, state-shaped reports, AI/voice activity logging | Record-keeping focus; weak on planning, scheduling and student work |
| Lessontrek | Hosted SaaS | Very visual drag-and-drop weekly planning, co-op/pod sharing | Planning only; Google-only calendar sync |
| Homeschool Boss | Hosted SaaS + testing service | MAP Growth testing administered remotely for homeschoolers | Testing is a paid external service, not an in-app engine |
| OurSchool (open source) | Self-hosted, Docker, PostgreSQL | Attendance, assignments/grading, report cards, student accounts, journal, backup/restore, MCP-ready API | Server-only (no desktop installer), no calendar DnD/sync, no compliance, no community, no resource or research layer |
| mblayman/homeschool (open source) | Self-hosted Django | Course/task planning, student progress | Small scope, not a desktop app |
| Notion / Trello / Google templates | General tools | Infinitely flexible | No homeschool semantics: no compliance, rescheduling, grade math or student portal |

**Positioning.** No product found combines a local-first desktop install, a jurisdiction-aware compliance engine, a curated research library, a plugin system and a guardian-only community. The closest technical neighbor is OurSchool (self-hosted, open source); the closest feature neighbor is Homeschool Planet. Hearth's wedge is "your homeschool on your computer, nothing to subscribe to," with the community as the network effect.

## 5. Requirements traceability

| # | Requirement (from brief) | Module | Phase |
|---|---|---|---|
| R1 | Add students and their ages | Household | MVP |
| R2 | Build a schedule, drag-and-drop editing | Scheduler | MVP |
| R3 | Integrate with other calendars | Calendar Sync | MVP (ICS out), v0.2 (two-way) |
| R4 | Find materials by grade/age | Resource Directory | v0.2 |
| R5 | Homeschooling documents + built-in resource links | Resource Directory | v0.2 |
| R6 | Academic studies on homeschooling, categorized | Research Library | v0.2 |
| R7 | Lesson tracking: to do / doing / done | Lessons | MVP |
| R8 | Per-assignment grades per student | Gradebook | MVP |
| R9 | Testing for progress and placement | Assessment Engine | v0.3 (fixed-form), v0.5 (adaptive) |
| R10 | Connect with other parents | Community | v0.4 |
| R11 | Jurisdiction paperwork requirements | Compliance Engine | MVP (TX pack), v0.2 (more states) |
| R12 | Recurring paperwork tracking | Compliance Engine | MVP |
| R13 | Plug-ins (e.g. religion) | Plugin System | v0.2 (content packs), v0.4 (code plugins) |
| R14 | Book reading tracking with dates | Books (reading log) | MVP |
| R15 | Student portal with uploads/typed work | Student Portal | MVP |
| R16 | Non-academic slots (chores, meals, exercise...) | Scheduler (block categories) | MVP |
| R17 | Time-bound program windows (e.g. TEFA application) shown as live dates synced from the official source, never free text | Compliance Engine + Program Feed | MVP (TX) |
| R18 | Student portal in a normal web browser and at tablet size, so no child needs a phone | Student Portal | MVP |
| R19 | Track which textbooks each student uses | Books (textbooks) | MVP |
| R20 | Build assignments from a textbook's structure (AoPS Prealgebra, Beast Academy, any book) | Assignment Builder | MVP |
| R21 | Portfolio of dated work samples | Portfolio | MVP (collect), v0.3 (PDF) |

## 6. Architecture

### 6.1 Deployment modes

One Rust core, four ways to run it.

| Mode | How it runs | Who uses it | Data store |
|---|---|---|---|
| Desktop | Tauri app, core embedded in-process | A single household on one computer | SQLite file in the user's app-data folder |
| Household server | Desktop app with "share on my network" toggled on; an embedded HTTP server listens on the LAN | Kids on a family computer, laptop or tablet browser at home (MVP) | Same SQLite file |
| Self-hosted | Docker image running the Axum server | Technical families, co-ops, anyone who wants remote access | SQLite or PostgreSQL |
| Hosted | Same server image, multi-tenant, operated by the project | Families who want a website and no setup | PostgreSQL |

The community service is a separate deployment (section 8.14) that any mode can opt into.

### 6.2 Component view

```mermaid
flowchart LR
  subgraph Clients
    UI[Web UI - React + TS]
    KP[Student portal - same UI, student role]
  end
  subgraph Shells
    T[Tauri desktop shell]
    S[Axum HTTP server]
  end
  subgraph Core[hearth-core crate]
    D[Domain services]
    SCH[Scheduler + RRULE engine]
    CMP[Compliance rules engine]
    ASM[Assessment engine]
    PLG[Plugin host]
    SYNC[Calendar sync adapters]
  end
  DB[(SQLite / Postgres)]
  FS[(Blob store: uploads)]
  CP[Content packs: resources, studies, compliance, curricula]
  COM[Community service - Matrix-based]

  UI -- Tauri IPC --> T
  UI -- HTTP/JSON --> S
  KP -- HTTP/JSON --> S
  T --> Core
  S --> Core
  Core --> DB
  Core --> FS
  PLG --> CP
  SYNC -- CalDAV / Google / MS Graph --> EXT[External calendars]
  UI -. opt-in .-> COM
```

The UI never knows which shell it is running in. A thin transport interface (`invoke(command, payload)`) maps to Tauri IPC on desktop and to `POST /api/{command}` on the server, so every feature is written once.

### 6.3 Technology choices

| Layer | Choice | Rationale |
|---|---|---|
| Core | Rust library crate (`hearth-core`) | One implementation for desktop and server; strong typing for the scheduling and rules logic |
| Desktop shell | Tauri 2 | Small installers, native webview, Rust backend; same framework can target iOS/Android later |
| Server shell | Axum + Tokio | Shares the core crate; straightforward Docker image |
| Database | SQLite via `sqlx` (desktop, small self-host); PostgreSQL (hosted) | SQLite is a single portable file, ideal for local-first and backup; migrations shared |
| Search | SQLite FTS5 / Postgres full-text | Resource and research search without an external service |
| Frontend | React + TypeScript + Vite | Large component ecosystem; drag-and-drop via dnd-kit; custom time-grid calendar so per-student lanes are not license-gated |
| Recurrence | RFC 5545 RRULE (`rrule` crate) | Same rule language as every external calendar, so sync is lossless |
| Plugins | Declarative content packs (zip + manifest) and sandboxed WASM code plugins (Extism host) | Content packs cover most cases with zero risk; WASM covers the rest with capability permissions |
| Local AI (optional) | Ollama / llama.cpp endpoint | Comprehension questions, reading-level hints, resource summarization, fully offline |
| Community | Matrix protocol (homeserver + custom discovery service) | E2EE group chat, federation, self-hostable, mature clients and SDKs |

## 7. Domain model

```mermaid
erDiagram
  HOUSEHOLD ||--o{ GUARDIAN : has
  HOUSEHOLD ||--o{ STUDENT : has
  HOUSEHOLD ||--|| JURISDICTION : "located in"
  HOUSEHOLD ||--o{ TERM : defines
  STUDENT ||--o{ ENROLLMENT : has
  COURSE ||--o{ ENROLLMENT : has
  COURSE ||--o{ UNIT : contains
  UNIT ||--o{ LESSON : contains
  LESSON ||--o{ ASSIGNMENT : produces
  ASSIGNMENT ||--o{ SUBMISSION : receives
  SUBMISSION ||--o| GRADE : earns
  STUDENT ||--o{ SCHEDULE_BLOCK : "lane of"
  SCHEDULE_BLOCK }o--o| LESSON : schedules
  SCHEDULE_BLOCK }o--|| BLOCK_CATEGORY : "typed as"
  STUDENT ||--o{ READING_ENTRY : logs
  BOOK ||--o{ READING_ENTRY : "read in"
  READING_ENTRY ||--o{ READING_SESSION : has
  STUDENT ||--o{ ASSESSMENT_ATTEMPT : takes
  ASSESSMENT ||--o{ ITEM : contains
  ASSESSMENT_ATTEMPT ||--o{ RESPONSE : records
  JURISDICTION ||--o{ REQUIREMENT : imposes
  REQUIREMENT ||--o{ COMPLIANCE_TASK : generates
  COURSE }o--o| TEXTBOOK : uses
  TEXTBOOK ||--o{ STRUCTURE_NODE : "structured as"
  ASSIGNMENT }o--o| STRUCTURE_NODE : "drawn from"
  ASSIGNMENT_TEMPLATE ||--o{ ASSIGNMENT : generates
  JURISDICTION ||--o{ PROGRAM_WINDOW : tracks
  STUDENT ||--o{ PORTFOLIO_ITEM : collects
  PLUGIN ||--o{ CONTENT_ITEM : provides
```

Key entities and their notable fields:

| Entity | Notable fields |
|---|---|
| Student | display name, date of birth (age is derived, never stored), grade level (per subject optional), color, avatar, portal credentials, permissions (can see grades, can self-mark done) |
| Term | name, start/end, instructional days, breaks; drives hours/day tallies |
| Course | title, subject (maps to jurisdiction subject list), grade band, curriculum source (resource id), grading scheme |
| Lesson | title, objectives, materials, estimated minutes, status (`planned`, `in_progress`, `done`, `skipped`), standards tags |
| ScheduleBlock | student lane(s), start, duration, RRULE, category, linked lesson (optional), location, `pinned` (does not shift), external calendar ids |
| BlockCategory | academic, life skills, physical, meal, outdoor, enrichment, co-op, appointment; user-extensible; each maps to zero or more compliance subjects (e.g. "physical" → PE where a state counts it) |
| Assignment | due date, points/rubric, category weight, submission type (typed text, file, photo, none) |
| Grade | score, scale, rubric breakdown, feedback, graded_by, graded_at |
| ReadingEntry | book, student, start date, finish date (nullable), status, pages, rating, notes; sessions give minutes and pages over time |
| Requirement | jurisdiction, kind (one-time / annual / periodic / continuous), trigger, due rule, evidence needed, source URL, last verified |
| ProgramWindow | program, cycle, status (`projected`, `announced`, `open`, `closed`), opens/closes with time zone, confidence, sources with last-checked results, change log, watch items |
| Textbook | title, publisher, authors, ISBN, edition, companion items (solutions manual, separate guide/practice volumes), series and position in it, student and course, status (in use / finished / queued), start/finish dates, pace |
| StructureNode | textbook, kind (chapter, section, problem set, page range, lesson step), number, optional title, problem numbering scheme, problem count, page range |
| AssignmentTemplate | ordered steps, range type (problem numbers, pages, chapters), answer mode, grading mode, points rule |
| PortfolioItem | student, subject, date, source (submission, photo, recording, note), caption, term |

## 8. Module designs

### 8.1 Household and students

Adding a student takes a name, birthdate and optional grade. Age-dependent behavior (default resource filters, compulsory-attendance warnings, assessment levels) reads the derived age at the current date, so nothing goes stale on a birthday. Each student gets a color used across every view. Colors are chosen from a palette that differs in lightness as well as hue, so two siblings stay distinguishable for color-blind parents.

### 8.2 Scheduling engine

The calendar is a time grid with one lane per student plus a "household" lane for shared blocks (read-aloud, meals, field trips). A block can belong to several lanes at once.

**Editing.** Drag to move, drag the edge to resize, drag from the unscheduled-lessons tray to place a lesson. Moving a recurring block asks the standard question: this occurrence, this and following, or all. Keyboard equivalents exist for every drag (accessibility and precision).

**Rescheduling cascade.** When a lesson is not completed, the guardian can "shift forward": every later unpinned lesson in that course moves to the next available slot of the same course, respecting breaks and pinned blocks. This is the feature parents cite most often in competing products, so it is MVP.

**Day rhythms.** A rhythm is a reusable day template (e.g. "Co-op Thursday," "Standard weekday") composed of blocks. Applying a rhythm to a date range stamps out blocks; editing the rhythm later offers to propagate.

**Conflicts.** Overlaps within one student's lane are flagged, not blocked (a parent may intend a read-aloud during lunch). Overlaps against imported external events (dentist appointment) are flagged with the external event shown as a ghost block.

### 8.3 Calendar integration

Phase 1 publishes a read-only ICS feed per student and per household, which every calendar app can subscribe to. Phase 2 adds two-way sync adapters for Google Calendar, Microsoft 365 (Graph) and CalDAV (iCloud, Fastmail, Nextcloud).

Sync policy: Hearth is the source of truth for blocks it created; external calendars are the source of truth for events they created. Imported external events appear as read-only ghost blocks unless the guardian "adopts" one, which turns it into a Hearth block. Each synced block stores the external id and an etag so updates are incremental and deletions propagate cleanly. RRULEs are passed through verbatim.

Accounts are per household (ADR-177): `calendar_account` records which providers a household connected, and the tokens and CalDAV app password are kept in the secret store (OS keychain or encrypted secrets file), in pieces that fit any store, never in the database. An account saved before 0046 (a plain-text setting) moves there when Hearth starts. On a hosted Hearth, CalDAV requests reach https addresses on the public internet only, with a time limit, a size limit on each answer and at most 2,000 events fetched in one sync, and Google and Microsoft sign-in is not offered yet.

### 8.4 Lessons and curriculum

Courses contain units, units contain lessons, lessons may produce assignments. Lessons move through `planned → in_progress → done`, with `skipped` as a terminal alternative. The Lessons view is a board per student (columns To do, In progress, Done) plus a course-progress view showing percent complete against the term.

Lesson plans can be authored in Hearth, imported from a content pack (a publisher's scope and sequence, a community-shared plan) or duplicated from a previous year. A course can be assigned to multiple students with different paces.

### 8.5 Gradebook

Grades are stored per assignment per student. Each course chooses a scheme: points, percentage, letter, mastery (4-point standards-based) or pass/complete. Category weights (e.g. tests 40%, homework 30%, projects 30%) compute running averages. Rubrics are reusable and attach to assignments. Grades can be hidden from the student portal per student (useful for younger children). Report cards and transcripts render to PDF from templates.

### 8.6 Assessment and placement engine

This module is designed so that educators, not the developer, own the content. The engine is generic; the tests are content packs.

**Phase A: records (MVP).** Record results from external assessments (MAP Growth, i-Ready, CAT, publisher placement tests) as structured entries with date, scale score, percentile and the source document attached. These feed the progress view.

**Phase B: fixed-form and branching placement (v0.3).** An assessment pack defines items, sections and branching rules ("if 4 of 5 correct in section 3, skip to section 5"). Item types: multiple choice, numeric entry, short text (parent-scored or rubric-scored), read-aloud (parent records fluency), upload. Each item carries skill and standard tags so results map to a skills profile rather than a single grade label.

**Phase C: adaptive (v0.5).** Once item banks have calibration data, a computer-adaptive mode selects items by maximum information under an IRT model (Rasch or 2PL), estimating ability with standard error and stopping at a precision threshold. Calibration requires response data at scale, which is where opt-in, anonymized community contribution matters. This phase depends on educator partners and is explicitly not something to build blind.

Assessment pack manifest sketch:

```yaml
id: org.example.placement.math-k5
version: 1.2.0
title: Math Placement K–5
authors: [{ name: "Example Educator", credentials: "M.Ed." }]
subject: math
grade_band: [K, 5]
skills_map: skills.yaml        # skill ids and prerequisite graph
sections:
  - id: s1
    skill: number-sense-to-20
    items: items/s1/*.yaml
    route: { pass_if: ">=4/5", on_pass: s2, on_fail: stop }
scoring: { report: skills_profile, placement_rule: highest_section_passed }
license: CC-BY-4.0
```

### 8.7 Books: reading log and textbooks

The Books page has two tabs: the reading log and the textbook shelf.

**Reading log.** Books are looked up by ISBN, barcode scan (webcam or phone) or title via the Open Library API, with manual entry as fallback. A reading entry tracks start date, finish date, status (reading, finished, abandoned), page count and optional reading level. Sessions record minutes and pages, giving pace over time. The tracker reports books per term, pages per week, time-to-finish per book and genre mix per student.

Comprehension checks attach to a finished book: parent-written questions, a narration upload (audio or typed retelling), a book report submitted through the portal, or, if local AI is enabled, generated questions the parent reviews before release.

**Textbook shelf.** Textbooks are the books that drive instruction, tracked separately from free reading. Each records which student and course it serves, companion items (a solutions manual, separate Guide and Practice volumes), status (in use, finished, queued), start and finish dates, and progress through its structure (section 8.15). A pace setting (sections per week) projects a finish date using the term calendar, so breaks are accounted for. Series are first-class: finishing Beast Academy 1B promotes 1C from the queue, and finishing Prealgebra promotes the next book the guardian queued.

### 8.8 Student portal

The portal is the same web UI with the student role. A student sees today's schedule, their assignments, their reading log and (if allowed) their grades, and nothing belonging to siblings. They can type work in a rich-text editor, upload photos of handwritten pages, PDFs or recordings, mark items done (if the guardian allows self-marking) and log reading. Younger students get a simplified mode: larger targets, icons with labels, read-aloud for instructions.

On the desktop, students sign in by switching profile with a PIN. In household-server mode, the same portal is reachable from their own devices on the home network.

**Surfaces.** The portal is one responsive web UI with three tuned layouts. The desktop browser layout gives a full assignment view: steps, per-problem answer fields with photo upload, a rich-text editor with inline parent comments, and today's schedule alongside. The tablet layout is touch-first with large targets and type; in younger-student mode it leads with photo capture, audio narration and read-aloud instructions rather than typing. The phone layout exists for families who want it. Nothing depends on a phone: a shared family computer, a laptop or a tablet reaches the portal at the household server's local address, which is why household-server mode is in the MVP. A kiosk option opens a student-only window on a shared computer, locked to that student until a guardian PIN is entered.

### 8.9 Life and non-academic blocks

Non-academic time uses the same block model with non-academic categories: chores and yard work, car maintenance, exercise, snack, lunch, gardening, park time, music practice, errands. These blocks appear on the calendar, count toward a student's day, can be marked done and can carry notes or photos ("changed the oil with Dad"). Categories map to compliance subjects only where a jurisdiction allows (physical education, health, life skills electives), so hours tallies stay honest.

### 8.10 Resource directory

A searchable catalog of curricula, free materials, printables and websites, filtered by grade, age, subject, cost, format (print, video, online, hands-on) and teaching approach (classical, Charlotte Mason, Montessori, unit study, eclectic, unschooling). Seed sources include open educational resources (Khan Academy, CK-12, OER Commons, LibreTexts, Project Gutenberg, Open Library) and major publishers' placement tests. Each entry stores a description, grade range, cost, license, URL and last-checked date.

A background link checker runs weekly and marks dead links so they are never shown as live. The directory ships as a content pack that updates independently of the app.

### 8.11 Research library

A categorized library of studies on homeschooling and pedagogy, built from OpenAlex, ERIC and Semantic Scholar metadata plus curated additions.

Categories: academic outcomes; social and emotional development; long-term outcomes (college, career, civic life); teaching methods and approaches; reading instruction; math instruction; special education and neurodivergent learners; gifted learners; policy and regulation. Each entry carries an evidence label (peer-reviewed journal, peer-reviewed conference, government report, working paper, advocacy publication), study design (RCT, quasi-experimental, longitudinal, survey, qualitative, review) and a short plain-language summary. Filtering by evidence label is a first-class control, because the homeschooling literature mixes rigorous studies with advocacy research and parents should be able to tell them apart at a glance.

### 8.12 Compliance engine

Jurisdiction rules ship as versioned, source-cited YAML packs (state, with optional county/city overlays). The engine evaluates each household's jurisdiction, students' ages and term dates and emits compliance tasks: one-time (withdrawal letter, notice of intent), annual (renewals, evaluations, testing), periodic (quarterly reports) and continuous (hours tallies, subject coverage, attendance). Tasks appear in the Today view and on the calendar with lead-time reminders. Where a jurisdiction requires a document, the engine fills a template from household data.

Every requirement displays its source link and last-verified date. Packs are community-maintainable through a review workflow, and the UI separates **Required** from **Recommended** so a light-touch state does not look burdensome.

Texas pack sketch (Texas requires very little, which makes it a good first pack):

```yaml
jurisdiction: US-TX
version: 2026.11.0
last_verified: 2026-11-12
sources:
  - https://tea.texas.gov/about-tea/news-and-multimedia/correspondence/taa-letters/home-schools
  - https://thsc.org
requirements:
  - id: tx-withdrawal-letter
    kind: one_time
    level: required
    trigger: { student_previously_enrolled_in_public_school: true }
    task: "Send written withdrawal letter to the school stating the homeschool start date"
    template: templates/tx-withdrawal-letter.md
    evidence: [copy_of_letter, proof_of_delivery]
  - id: tx-bona-fide-curriculum
    kind: continuous
    level: required
    rule: "Curriculum in visual form (books, workbooks, video, online)"
    subjects: [reading, spelling, grammar, mathematics, good_citizenship]
  - id: tx-tefa-application
    kind: annual
    level: optional
    task: "Texas Education Freedom Account application window (homeschool award)"
    window: { feed: us-tx/tefa }   # live dates from the program feed, never hard-coded
  - id: rec-attendance-log
    kind: continuous
    level: recommended
    rule: "Keep attendance and a portfolio of work samples"
```

#### Program windows and source sync

Some obligations and opportunities are time-bound windows controlled by an outside agency: the Texas Education Freedom Account application, state testing windows, notice-of-intent deadlines in other states, co-op registration. These are never free text in Hearth. Each is a ProgramWindow with a status (`projected`, `announced`, `open`, `closed`), opening and closing timestamps with time zone, a confidence level, the sources it was read from and a change log.

**Where the data comes from.** Agencies rarely publish machine-readable calendars, so the project runs a small watcher service, the program feed. For each program it fetches the official pages on a schedule (for TEFA, the Comptroller's program site and its news releases), extracts dates with per-source parsers, and diffs against the last snapshot. A detected change becomes a pending update that a maintainer confirms against the official page before publishing. The review step exists because official sources can disagree: in the 2026 TEFA cycle the close date was extended from March 17 to March 31, and two of the Comptroller's own pages showed different dates for a while.

**How installs sync.** Published windows go out as a signed JSON feed (static hosting, one file per jurisdiction). Desktop and server installs poll it daily and on launch, verify the signature and update local records; an offline install keeps the last known state and shows when it was last checked. "Check sources now" forces an immediate poll and, on desktop, can open the official page beside what Hearth believes.

**Before dates exist.** When a cycle has not been announced, the window shows as a projection derived from the previous cycle, drawn dashed and labeled as an estimate, and it is replaced automatically when official dates publish. Adding a projected window to the calendar creates a tentative event that moves itself when real dates arrive. Reminders default to one day before opening and seven days before closing.

**Watch items.** A feed entry can flag pending changes to a program's rules (for TEFA, the 2027 legislative session, January 12 to May 31), so the UI can say a program may change without guessing how.

```json
{
  "id": "us-tx/tefa/2027-28",
  "program": "Texas Education Freedom Accounts",
  "cycle": "2027-28 application",
  "status": "projected",
  "projected": { "opens": "2027-02", "basis": "2026-27 window opened 2026-02-04" },
  "official": null,
  "sources": [
    { "url": "https://educationfreedom.texas.gov", "role": "primary", "checked": "2026-11-12T14:00:00Z", "result": "no 2027-28 dates posted" }
  ],
  "history": [
    { "date": "2026-03", "change": "2026-27 close extended from 2026-03-17 to 2026-03-31" },
    { "date": "2026-02-04", "change": "2026-27 window opened 09:00 CT" }
  ],
  "watch": [{ "label": "Texas Legislature, 2027 session", "from": "2027-01-12", "to": "2027-05-31" }],
  "signature": "ed25519:…"
}
```

### 8.13 Plugin system

Two tiers, so most extensions carry no code risk.

**Content packs** are zip archives with a manifest. They can add subjects, courses and lesson plans, resource lists, research collections, assessment packs, compliance packs, block categories, calendar overlays (holidays, liturgical calendars) and report templates. They are data only and cannot execute anything.

**Code plugins** are WASM modules run in a sandbox (Extism host) with declared capabilities: read specific entity types, write specific entity types, add a sidebar view, add a report, network access to listed domains. The guardian approves capabilities at install, like a phone app.

A pack installs into the household's own catalog (ADR-177): its templates, resources, studies and definitions carry the household, and every household sees Hearth's built-ins plus its own packs. On a hosted Hearth a household installs content packs only; code plugins and compliance packs are left to the server operator.

Example: a religious-education plugin could ship as a content pack containing a catechism course with lessons and memory work, a scripture reading plan, a feast-day calendar overlay and a resource list, all scheduled and tracked like any other course. A parent teaching a different tradition installs a different pack.

```json
{
  "id": "org.example.faith.catechism",
  "version": "1.0.0",
  "kind": "content-pack",
  "title": "Catechism Course, Ages 6–12",
  "provides": ["courses", "calendar-overlay", "resources"],
  "min_hearth": "0.2.0",
  "license": "CC-BY-SA-4.0"
}
```

### 8.14 Community

The community is the one feature that cannot be local-only, so it is a separate, opt-in service.

**Identity.** Guardians only. Joining requires the guardian's account, a community display name and an explicit opt-in; no student account can ever join.

**Discovery.** Families can be found by coarse location (county or metro, never address or coordinates), student age bands, teaching approach and interests, each field individually opt-in. Discovery is off by default.

**Spaces.** Public topic groups (e.g. "Teaching reading to a 6-year-old"), local groups (co-ops, park days, field-trip planning), and direct messages. Events created in a local group can be added to the Hearth calendar in one click. Lesson plans and content packs can be shared to groups.

**Technology.** Matrix homeserver for messaging and groups (end-to-end encrypted DMs and private rooms, federation so a large co-op could run its own server), plus a small discovery/directory service written alongside the core.

**Moderation.** Report and block, group moderators, rate limits on new accounts, and a published code of conduct. Moderation staffing is a real operating cost and must be planned before launch, not after.

### 8.15 Textbooks and the assignment builder

Most homeschool math, and a lot of everything else, runs through a physical book. The assignment builder turns a book's structure into scheduled, gradable assignments so the plan is not retyped every day.

**Structure, not content.** A textbook has a structure tree: chapters, sections, problem sets and their numbering, page ranges, recommended sequences. Hearth stores only that structure plus the guardian's private answer key, typed from their own solutions manual. It never stores the book's text or problems; problems are referenced by number and the student works from the physical book. That keeps structure packs shareable. Packs can come from the community (reviewed like compliance packs), from publishers as licensed packs, or be entered by the guardian in a few minutes (chapter count, sections per chapter, exercises per section).

**Templates.** A template is a reusable recipe for one unit of work:

| Template | Steps | Range | Typical answer mode |
|---|---|---|---|
| AoPS section | Try the section's opening problems before reading the solutions; read the section; optional publisher video; exercises; fix mistakes after checking | Exercise numbers within the section | Final answer + photo of work |
| AoPS chapter review | Review Problems, then Challenge Problems as a bonus | Problem numbers | Final answer + photo of work |
| Beast Academy lesson | Read the Guide (comic) pages together; Practice pages; optional puzzles | Page ranges from the chapter's recommended sequence | Photo of pages, or parent checks off orally |
| Workbook pages | Do the pages | Page range | Photo |
| Read & narrate | Read the chapter(s); retell | Chapters or pages | Audio or typed narration |
| Writing: draft → revise | Outline, draft, parent comments, revision | None | Typed in the editor, comments inline |
| Custom | Any steps | Any | Any |

The AoPS and Beast Academy templates mirror how those books are built. Prealgebra sections open with problems for the student to try before the text explains them, most sections end with exercises, and each chapter closes with review and challenge problems; full solutions are in a separate solutions manual. Beast Academy Level 1 combines Guide and Practice in one book per unit (1A–1D, three chapters each), while Levels 2–5 split them into two books.

**Answer modes and grading.** Per problem: final answer, photo of work, typed work, audio, or parent check-off. Grading is one of: auto-check final answers against the guardian's key (anything marked wrong goes to the parent with its photo), parent grades everything, or self-check (solutions unlock after submission, the student corrects, the parent reviews). Auto-check compares by value, not string: fractions, mixed numbers, decimals and simple expressions are normalized, so 3/6 matches 1/2 unless the template requires lowest terms.

**Pacing.** Pick school days and units per day; the builder generates one assignment per unit and places each into the student's matching subject block on the week planner, skipping breaks. The textbook shelf projects a finish date from the remaining sections at the chosen pace. Unfinished work rides the shift-forward rescheduler (section 8.2).

**Other subjects.** Nothing here is math-specific. A grammar workbook uses Workbook pages, a literature guide uses Read & narrate, a science text uses a section template with labs. Templates are content packs, so publisher-specific ones install like any plugin.

### 8.16 Portfolios

A portfolio is a per-student, per-term collection of dated work samples: a math page with the work shown, a writing draft next to its revision, a lab photo, a narration recording, plus the reading log, attendance and grades. Some states require one or accept one for annual evaluation; Texas does not, but it is useful when moving states, returning to a school, applying to programs, or simply seeing growth from September to May. Hearth fills it passively: any submission, photo or note can be starred into the portfolio, and a monthly nudge suggests two or three samples per subject when a subject is thin. At term end it renders a PDF with a cover page, subject sections with captioned samples, the reading log, attendance and hours, and grades if wanted.

## 9. Sync, offline and backup

Desktop mode is fully offline; the only network calls are calendar sync, content-pack updates, link checking and the community, each individually disableable. Backups are automatic daily snapshots of the SQLite file plus the blob folder, with a configurable destination (local folder, external drive, a synced folder). Restore previews changes before applying.

Multi-device sync in v1 goes through the household-server or self-hosted mode (server-authoritative). Peer-to-peer CRDT sync between independent desktop installs is deferred; it is a substantial project and the household-server mode covers the main need (kids on their own devices).

## 10. Security, privacy and child safety

Student data never leaves the household's machine unless the guardian enables a feature that sends it. The database can be encrypted at rest (SQLCipher) behind the guardian's password. Roles are enforced in the core, not the UI, so the student portal over HTTP gets the same guarantees as the desktop.

The hosted mode and the community service handle children's data on a server the project operates, which brings U.S. children's privacy law (COPPA) into scope for any account involving a child under 13. The design keeps that surface small: student portal accounts are created and controlled by the guardian, students cannot reach the community at all, and the hosted service collects nothing about students beyond what the guardian enters. A privacy review before the hosted launch is a milestone gate, not an afterthought.

## 11. Export and portability

Everything exports: full JSON (documented schema) plus the blob folder; per-student portfolio PDF (work samples, reading log, grades, attendance); transcripts; ICS calendars; CSV per table. Imports accept Hearth exports and CSV templates for grades, reading logs and lesson plans, with importers for OurSchool and common spreadsheet layouts as stretch goals.

## 12. Roadmap

| Phase | Scope | Exit criteria |
|---|---|---|
| v0.1 MVP | Desktop app; household-server mode; students; scheduler with DnD, RRULE, rhythms, shift-forward; life blocks; lessons board; gradebook; books (reading log + textbook shelf); assignment builder with AoPS, Beast Academy and generic templates and manual structure entry; student portal (desktop browser, tablet, phone layouts); ICS feed; Texas compliance pack; program feed (TX); portfolio collection; JSON export/backup | Runs a two-student household for a full month without spreadsheets |
| v0.2 | Two-way Google/Microsoft/CalDAV sync; resource directory pack + link checker; research library; content-pack plugins; 5–10 more state packs | A new family can go from install to a populated week in under an hour |
| v0.3 | Docker self-host; assessment engine phase B; portfolio/transcript PDFs; community structure packs with review | First educator-authored placement pack in use |
| v0.4 | Community service (guardians only); code plugins (WASM); sharing lesson plans/packs to groups | Moderation process staffed; privacy review complete |
| v0.5 | Hosted multi-tenant mode; adaptive assessment (IRT) on calibrated banks; mobile apps via Tauri mobile | Calibration data sufficient for at least one subject band |

## 13. Open questions and risks

**Assessment content.** The engine is buildable; credible placement content is not, without educators. Recruiting two or three content authors (a reading specialist, a math specialist) before v0.3 determines whether that milestone is real.

**Compliance data maintenance.** Fifty states plus local overlays change over time. The pack format, source citations and last-verified dates make staleness visible, but someone has to own updates. Options: a small paid maintainer, community PRs with review, or partnership with a state homeschool organization.

**Community cold start.** A community with ten members is worse than none. Seeding through local co-ops and launching region by region (starting with one metro) is more realistic than a national launch.

**Business model.** The desktop app and self-host can be free and open source; candidate revenue sources are the hosted tier, premium content packs from publishers (revenue share), and paid compliance/assessment packs. License (decided, ADR-165): AGPL-3.0-or-later for the server, the desktop app and the rest of the workspace, so a hosted fork stays open; MIT for the plugin development kit (`plugins/`, the example content pack and the `hearth-cli plugin new` starters), for adoption.

**Program feed upkeep.** The watcher is cheap to run, but every program needs a parser and a human reviewer. Start with Texas only, and add a program only when someone owns it.

**Structure packs and publishers.** Structure-only packs avoid reproducing book content, but publisher relationships matter for licensed packs and official answer keys. Worth approaching publishers once there are users to point to.

**Name.** "Hearth" is a placeholder; run a trademark and app-store search before branding.

## Appendix A. Glossary

**Block**: any scheduled span of time on the calendar, academic or not. **Rhythm**: a reusable day template of blocks. **Content pack**: a data-only plugin. **Requirement**: a jurisdiction rule. **Compliance task**: a concrete, dated obligation generated from a requirement. **Lane**: one student's column in the calendar. **Program window**: a dated opening/closing period run by an outside agency, synced from the program feed. **Structure pack**: a textbook's chapters, sections, page ranges and problem numbering, without its content. **Template**: a reusable recipe that turns a slice of a textbook into an assignment.


---

# Part B — Implementation reference

Everything in this part is concrete enough to build from. `BUILD_PLAN.md` steps reference these sections as §B1, §B2, and so on.

## B1. Repository layout

```
hearth/
  CLAUDE.md                 # agent entry point (same text as AGENTS.md)
  AGENTS.md
  README.md
  Cargo.toml                # cargo workspace
  hearth.example.toml       # sample config (§B11)
  crates/
    hearth-core/            # domain, storage, services, engines. No HTTP, no Tauri.
      migrations/           # sqlx migrations, numbered 0001_*.sql …
      src/
        lib.rs
        error.rs  ids.rs  time.rs  config.rs
        db/                 # pool, migrations, repositories
        auth/               # hashing, sessions, actor, authz
        household/  students/  terms/
        scheduler/          # blocks, rrule expansion, exceptions, conflicts, shift-forward, rhythms, totals
        courses/  lessons/  assignments/  grading/
        books/              # books, reading log, textbooks, structure trees
        templates/          # assignment templates, generator, pacing
        answers/            # answer keys, normalization, auto-check
        submissions/  blobs/  comments/
        portfolio/
        compliance/         # packs, evaluation, coverage, documents
        programs/           # program windows, feed client, signature verification
        calendar/           # ics out, sync adapters (v0.2)
        library/            # resources, studies, link checker (v0.2)
        packs/              # content-pack loader, manifest validation
        export/             # json/zip export, import, csv
        pdf/                # pdf rendering
        backup/
        today/              # dashboard aggregates
    hearth-api/             # command registry, request/response types, role declarations
    hearth-server/          # Axum: lib (embeddable) + bin
    hearth-desktop/         # Tauri 2 app (src-tauri lives here)
    hearth-cli/             # admin CLI: migrate, seed, export/import, pack validate, feed ops
    hearth-feedwatch/       # program-feed watcher (separate service)
  web/                      # React + TypeScript + Vite
    src/
      api/                  # call(command, payload), hooks
      app/                  # providers, router, shells (guardian, student)
      components/           # shared UI kit
      features/<module>/    # one folder per module, mirrors core
      styles/tokens.css
      i18n/en.json
  packs/
    compliance/us-tx/       # Texas pack (verified)
    compliance/_drafts/     # unverified skeletons, hidden from users
    templates/              # assignment templates (json)
    resources/              # materials directory pack
    research/               # research library pack
  feeds/
    sources/                # feedwatch source configs (yaml)
    pending/                # detected changes awaiting approval
    published/              # signed feed files (one per jurisdiction)
    public.key              # feed verification key (committed)
  fixtures/                 # test fixtures: html snapshots, feeds, packs, households
  e2e/                      # Playwright tests
  scripts/check.sh          # runs every check
  docs/                     # these documents
```

## B2. Stack

Use the latest stable release of each item at the start of the build, pin it in `Cargo.lock` / `package-lock.json`, and record the versions in `docs/DECISIONS.md`.

| Concern | Choice |
|---|---|
| Language (backend) | Rust, stable toolchain, edition per current stable |
| Async runtime | tokio |
| HTTP server | axum |
| Database access | sqlx (SQLite; PostgreSQL behind a feature flag from v0.3) |
| Serialization | serde, serde_json, serde_yaml |
| Errors | thiserror in libraries, anyhow only in binaries |
| IDs | ULID strings |
| Time | `time` or `chrono` + `chrono-tz` (pick one, record ADR) |
| Recurrence | `rrule` crate (RFC 5545) |
| ICS | `icalendar` crate |
| Password/PIN hashing | argon2 (argon2id) |
| Feed signatures | ed25519-dalek |
| Rationals for auto-check | num-rational / num-bigint |
| HTTP client | reqwest with rustls |
| HTML parsing (feedwatch) | scraper |
| Zip | zip |
| PDF | Typst templates compiled in-process, or a pure-Rust PDF writer if embedding Typst is impractical (record ADR) |
| Desktop | Tauri 2 |
| Frontend | React, TypeScript (strict), Vite, React Router, TanStack Query |
| Drag and drop | dnd-kit |
| Validation (web) | zod |
| Fonts | Inter and Space Grotesk bundled locally via @fontsource packages; Atkinson Hyperlegible (easier display, SIL OFL 1.1) bundled as the official Google Fonts TTFs plus `OFL.txt` in `web/public/fonts/atkinson-hyperlegible/` (ADR-169). No runtime CDN |
| Tests | cargo test; Vitest + Testing Library + axe-core; Playwright for e2e |
| Lint | rustfmt, clippy (`-D warnings`), ESLint, Prettier, `tsc --noEmit` |

## B3. Database schema (SQLite dialect)

Conventions: IDs are ULID `TEXT`. Timestamps are ISO-8601 UTC `TEXT`. Dates are `YYYY-MM-DD` `TEXT`. Booleans are `INTEGER` 0/1. JSON blobs are `TEXT` holding JSON. Every table has `created_at` and `updated_at` unless noted. Foreign keys are enforced (`PRAGMA foreign_keys = ON`), WAL mode is on.

```sql
-- 0001_core.sql
CREATE TABLE household (
  id TEXT PRIMARY KEY, name TEXT NOT NULL, jurisdiction_id TEXT NOT NULL,
  timezone TEXT NOT NULL, day_start TEXT NOT NULL DEFAULT '08:00', day_end TEXT NOT NULL DEFAULT '15:00',
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE setting (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE audit_log (id TEXT PRIMARY KEY, at TEXT NOT NULL, user_id TEXT, action TEXT NOT NULL,
  target TEXT, detail_json TEXT);

-- 0002_people.sql
CREATE TABLE student (
  id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  display_name TEXT NOT NULL, birthdate TEXT NOT NULL, grade_label TEXT, color TEXT NOT NULL,
  simplified_mode INTEGER NOT NULL DEFAULT 0, can_see_grades INTEGER NOT NULL DEFAULT 1,
  can_self_mark INTEGER NOT NULL DEFAULT 1, archived INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE app_user (
  id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  role TEXT NOT NULL CHECK (role IN ('guardian','coteacher','student')),
  display_name TEXT NOT NULL, login TEXT UNIQUE, password_hash TEXT, pin_hash TEXT,
  student_id TEXT REFERENCES student(id), created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE session (id TEXT PRIMARY KEY, user_id TEXT NOT NULL REFERENCES app_user(id),
  created_at TEXT NOT NULL, expires_at TEXT NOT NULL, device TEXT, csrf_token TEXT NOT NULL);
CREATE TABLE term (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  name TEXT NOT NULL, start_date TEXT NOT NULL, end_date TEXT NOT NULL, school_days TEXT NOT NULL DEFAULT 'MO,TU,WE,TH,FR',
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE term_break (id TEXT PRIMARY KEY, term_id TEXT NOT NULL REFERENCES term(id),
  name TEXT NOT NULL, start_date TEXT NOT NULL, end_date TEXT NOT NULL);

-- 0003_courses.sql
CREATE TABLE subject (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  name TEXT NOT NULL, compliance_subjects_json TEXT NOT NULL DEFAULT '[]');
CREATE TABLE course (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  subject_id TEXT REFERENCES subject(id), title TEXT NOT NULL, grade_band TEXT,
  grading_scheme TEXT NOT NULL CHECK (grading_scheme IN ('weighted','points','letter','mastery4','complete')),
  weights_json TEXT NOT NULL DEFAULT '{}', textbook_id TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE enrollment (course_id TEXT NOT NULL REFERENCES course(id), student_id TEXT NOT NULL REFERENCES student(id),
  PRIMARY KEY (course_id, student_id));
CREATE TABLE unit (id TEXT PRIMARY KEY, course_id TEXT NOT NULL REFERENCES course(id), position INTEGER NOT NULL, title TEXT NOT NULL);
CREATE TABLE lesson (id TEXT PRIMARY KEY, unit_id TEXT NOT NULL REFERENCES unit(id), student_id TEXT REFERENCES student(id),
  position INTEGER NOT NULL, title TEXT NOT NULL, objectives TEXT, est_minutes INTEGER,
  status TEXT NOT NULL DEFAULT 'planned' CHECK (status IN ('planned','in_progress','done','skipped')),
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);

-- 0004_schedule.sql
CREATE TABLE block_category (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  key TEXT NOT NULL, label TEXT NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN ('academic','together','life','physical','meal','outdoor','enrichment','coop','appointment')),
  student_id TEXT REFERENCES student(id), color_bg TEXT NOT NULL, color_fg TEXT NOT NULL,
  compliance_subjects_json TEXT NOT NULL DEFAULT '[]', UNIQUE (household_id, key));
CREATE TABLE schedule_block (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  title TEXT NOT NULL, category_id TEXT NOT NULL REFERENCES block_category(id),
  start_at TEXT NOT NULL, duration_min INTEGER NOT NULL CHECK (duration_min > 0),
  rrule TEXT, timezone TEXT NOT NULL, lesson_id TEXT REFERENCES lesson(id), assignment_id TEXT,
  pinned INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL DEFAULT 'planned' CHECK (status IN ('planned','now','done','skipped')),
  notes TEXT, source TEXT NOT NULL DEFAULT 'local' CHECK (source IN ('local','external','program')),
  external_event_id TEXT, rhythm_apply_key TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE block_lane (block_id TEXT NOT NULL REFERENCES schedule_block(id) ON DELETE CASCADE,
  student_id TEXT REFERENCES student(id));           -- NULL student_id = household (together) lane
CREATE UNIQUE INDEX block_lane_uq ON block_lane(block_id, IFNULL(student_id, ''));
CREATE TABLE block_exception (id TEXT PRIMARY KEY, block_id TEXT NOT NULL REFERENCES schedule_block(id) ON DELETE CASCADE,
  occurrence_start TEXT NOT NULL, kind TEXT NOT NULL CHECK (kind IN ('moved','cancelled','status')),
  new_start_at TEXT, new_duration_min INTEGER, status TEXT, UNIQUE (block_id, occurrence_start, kind));
CREATE TABLE rhythm (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id), name TEXT NOT NULL);
CREATE TABLE rhythm_block (id TEXT PRIMARY KEY, rhythm_id TEXT NOT NULL REFERENCES rhythm(id) ON DELETE CASCADE,
  title TEXT NOT NULL, category_id TEXT NOT NULL REFERENCES block_category(id),
  start_time TEXT NOT NULL, duration_min INTEGER NOT NULL, lanes_json TEXT NOT NULL);

-- 0005_work.sql
CREATE TABLE assignment (id TEXT PRIMARY KEY, course_id TEXT NOT NULL REFERENCES course(id),
  student_id TEXT NOT NULL REFERENCES student(id), lesson_id TEXT REFERENCES lesson(id),
  template_key TEXT, structure_node_id TEXT, title TEXT NOT NULL, steps_json TEXT NOT NULL DEFAULT '[]',
  range_json TEXT, answer_mode TEXT NOT NULL, grading_mode TEXT NOT NULL CHECK (grading_mode IN ('auto','parent','self')),
  category TEXT, points_possible REAL, due_date TEXT,
  status TEXT NOT NULL DEFAULT 'todo' CHECK (status IN ('todo','in_progress','submitted','graded','returned')),
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE assignment_item (id TEXT PRIMARY KEY, assignment_id TEXT NOT NULL REFERENCES assignment(id) ON DELETE CASCADE,
  position INTEGER NOT NULL, label TEXT NOT NULL, answer_mode TEXT NOT NULL, points REAL);
CREATE TABLE answer_key (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  textbook_id TEXT NOT NULL, problem_label TEXT NOT NULL, answer TEXT NOT NULL,
  require_lowest_terms INTEGER NOT NULL DEFAULT 0, UNIQUE (textbook_id, problem_label));
CREATE TABLE submission (id TEXT PRIMARY KEY, assignment_id TEXT NOT NULL REFERENCES assignment(id),
  student_id TEXT NOT NULL REFERENCES student(id), text_body TEXT, steps_done_json TEXT NOT NULL DEFAULT '[]',
  status TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft','submitted','returned','graded')),
  submitted_at TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE submission_answer (id TEXT PRIMARY KEY, submission_id TEXT NOT NULL REFERENCES submission(id) ON DELETE CASCADE,
  assignment_item_id TEXT NOT NULL REFERENCES assignment_item(id), value TEXT,
  auto_result TEXT NOT NULL DEFAULT 'unchecked' CHECK (auto_result IN ('correct','incorrect','unchecked')));
CREATE TABLE attachment (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  owner_type TEXT NOT NULL, owner_id TEXT NOT NULL, blob_hash TEXT NOT NULL, mime TEXT NOT NULL,
  bytes INTEGER NOT NULL, original_name TEXT, created_at TEXT NOT NULL);
CREATE TABLE grade (id TEXT PRIMARY KEY, assignment_id TEXT NOT NULL REFERENCES assignment(id),
  student_id TEXT NOT NULL REFERENCES student(id), score REAL, max_score REAL, mastery_level INTEGER,
  complete INTEGER, feedback TEXT, graded_by TEXT, graded_at TEXT, UNIQUE (assignment_id, student_id));
CREATE TABLE comment (id TEXT PRIMARY KEY, target_type TEXT NOT NULL, target_id TEXT NOT NULL,
  anchor_json TEXT, author_id TEXT NOT NULL REFERENCES app_user(id), body TEXT NOT NULL, created_at TEXT NOT NULL);

-- 0006_books.sql
CREATE TABLE book (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  isbn TEXT, title TEXT NOT NULL, authors TEXT, publisher TEXT, pages INTEGER,
  kind TEXT NOT NULL CHECK (kind IN ('reading','textbook')), cover_attachment_id TEXT, openlibrary_id TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE reading_entry (id TEXT PRIMARY KEY, student_id TEXT NOT NULL REFERENCES student(id),
  book_id TEXT NOT NULL REFERENCES book(id),
  status TEXT NOT NULL CHECK (status IN ('reading','finished','abandoned')),
  started_on TEXT NOT NULL, finished_on TEXT, rating INTEGER, notes TEXT, read_together INTEGER NOT NULL DEFAULT 0);
CREATE TABLE reading_session (id TEXT PRIMARY KEY, reading_entry_id TEXT NOT NULL REFERENCES reading_entry(id) ON DELETE CASCADE,
  on_date TEXT NOT NULL, minutes INTEGER, pages INTEGER, chapters INTEGER);
CREATE TABLE comprehension_check (id TEXT PRIMARY KEY, reading_entry_id TEXT NOT NULL REFERENCES reading_entry(id),
  kind TEXT NOT NULL CHECK (kind IN ('questions','narration_audio','narration_text','report')),
  prompt TEXT, submission_id TEXT REFERENCES submission(id),
  status TEXT NOT NULL DEFAULT 'waiting' CHECK (status IN ('waiting','submitted','checked')));
CREATE TABLE textbook (id TEXT PRIMARY KEY, book_id TEXT NOT NULL REFERENCES book(id),
  student_id TEXT NOT NULL REFERENCES student(id), course_id TEXT REFERENCES course(id),
  series TEXT, series_position INTEGER,
  status TEXT NOT NULL CHECK (status IN ('in_use','finished','queued')),
  started_on TEXT, finished_on TEXT, pace_units_per_week INTEGER NOT NULL DEFAULT 4,
  companions_json TEXT NOT NULL DEFAULT '[]', structure_pack_id TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE structure_node (id TEXT PRIMARY KEY, textbook_id TEXT NOT NULL REFERENCES textbook(id) ON DELETE CASCADE,
  parent_id TEXT REFERENCES structure_node(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK (kind IN ('part','chapter','section','problem_set','page_range','lesson_step')),
  position INTEGER NOT NULL, number TEXT, title TEXT, numbering TEXT, problem_count INTEGER,
  page_from INTEGER, page_to INTEGER,
  status TEXT NOT NULL DEFAULT 'todo' CHECK (status IN ('todo','in_progress','done')));
CREATE TABLE assignment_template (id TEXT PRIMARY KEY, key TEXT NOT NULL UNIQUE, name TEXT NOT NULL,
  definition_json TEXT NOT NULL, source_pack_id TEXT);

-- 0007_compliance.sql
CREATE TABLE portfolio_item (id TEXT PRIMARY KEY, student_id TEXT NOT NULL REFERENCES student(id),
  term_id TEXT REFERENCES term(id), subject_id TEXT REFERENCES subject(id), on_date TEXT NOT NULL,
  source_type TEXT NOT NULL CHECK (source_type IN ('submission','attachment','note')),
  source_id TEXT NOT NULL, caption TEXT, created_at TEXT NOT NULL);
CREATE TABLE jurisdiction (id TEXT PRIMARY KEY, name TEXT NOT NULL, pack_version TEXT NOT NULL,
  last_verified TEXT, verified INTEGER NOT NULL DEFAULT 0);
CREATE TABLE requirement (id TEXT PRIMARY KEY, jurisdiction_id TEXT NOT NULL REFERENCES jurisdiction(id),
  key TEXT NOT NULL, level TEXT NOT NULL CHECK (level IN ('required','optional','recommended')),
  kind TEXT NOT NULL CHECK (kind IN ('one_time','annual','periodic','continuous')),
  title TEXT NOT NULL, body TEXT NOT NULL, rule_json TEXT NOT NULL, sources_json TEXT NOT NULL,
  last_verified TEXT, UNIQUE (jurisdiction_id, key));
CREATE TABLE compliance_task (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  requirement_id TEXT NOT NULL REFERENCES requirement(id), student_id TEXT REFERENCES student(id),
  due_on TEXT, status TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open','done','not_applicable')),
  evidence_json TEXT NOT NULL DEFAULT '[]', completed_at TEXT);
CREATE TABLE program_window (id TEXT PRIMARY KEY, jurisdiction_id TEXT NOT NULL, program TEXT NOT NULL,
  cycle TEXT NOT NULL, status TEXT NOT NULL CHECK (status IN ('projected','announced','open','closed')),
  opens_at TEXT, closes_at TEXT, timezone TEXT NOT NULL, projected_json TEXT, watch_json TEXT NOT NULL DEFAULT '[]',
  links_json TEXT NOT NULL DEFAULT '{}', feed_version TEXT NOT NULL, last_checked_at TEXT NOT NULL);
CREATE TABLE program_window_source (window_id TEXT NOT NULL REFERENCES program_window(id) ON DELETE CASCADE,
  url TEXT NOT NULL, role TEXT NOT NULL, checked_at TEXT NOT NULL, result TEXT NOT NULL);
CREATE TABLE program_window_history (window_id TEXT NOT NULL REFERENCES program_window(id) ON DELETE CASCADE,
  on_date TEXT NOT NULL, change TEXT NOT NULL);
CREATE TABLE program_window_follow (window_id TEXT NOT NULL, household_id TEXT NOT NULL,
  calendar_block_id TEXT, PRIMARY KEY (window_id, household_id));

-- 0008_integrations.sql
CREATE TABLE calendar_link (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  provider TEXT NOT NULL CHECK (provider IN ('ics_out','google','microsoft','caldav')),
  config_json TEXT NOT NULL, secret_token TEXT, sync_token TEXT, last_synced_at TEXT);
CREATE TABLE external_event (id TEXT PRIMARY KEY, calendar_link_id TEXT NOT NULL REFERENCES calendar_link(id) ON DELETE CASCADE,
  external_id TEXT NOT NULL, etag TEXT, title TEXT NOT NULL, start_at TEXT NOT NULL, end_at TEXT NOT NULL,
  student_id TEXT, adopted_block_id TEXT, UNIQUE (calendar_link_id, external_id));
CREATE TABLE resource (id TEXT PRIMARY KEY, pack_id TEXT NOT NULL, name TEXT NOT NULL, url TEXT NOT NULL,
  description TEXT NOT NULL, cost TEXT NOT NULL, grades TEXT, subjects_json TEXT NOT NULL, formats_json TEXT NOT NULL,
  approaches_json TEXT NOT NULL DEFAULT '[]', license TEXT, link_status TEXT NOT NULL DEFAULT 'unchecked',
  link_checked_at TEXT);
CREATE TABLE study (id TEXT PRIMARY KEY, pack_id TEXT NOT NULL, title TEXT NOT NULL, authors TEXT NOT NULL,
  venue TEXT, year INTEGER, evidence_label TEXT NOT NULL, design TEXT, categories_json TEXT NOT NULL,
  summary TEXT NOT NULL, url TEXT, doi TEXT);
CREATE TABLE pack (id TEXT PRIMARY KEY, kind TEXT NOT NULL, version TEXT NOT NULL, title TEXT NOT NULL,
  manifest_json TEXT NOT NULL, enabled INTEGER NOT NULL DEFAULT 1, installed_at TEXT NOT NULL);
```

Later migrations add assessment tables (v0.3: `assessment`, `assessment_item`, `assessment_attempt`, `assessment_response`, `external_result`) and community tables (v0.4, in the community service's own database). Migration 0046 (ADR-177) adds `household_id` to `assignment_template`, `resource`, `study`, `pack` and `plugin_definition` (NULL for Hearth's shared built-ins), the `active_install` view, and `calendar_account (household_id, provider, caldav_url, caldav_user, expires_at, connected_at)`.

## B4. Command API

Every feature is a named command. The desktop shell calls `invoke_api(command, payload)` over Tauri IPC; the server exposes `POST /api/{command}` with a JSON body. Both route into the same `hearth-api` registry. Each command declares its minimum role, and the handler performs ownership checks in core.

Request/response are JSON. Errors are `{"error": {"code": "not_found" | "forbidden" | "invalid" | "conflict" | "unavailable" | "internal", "message": "…", "details": {…}}}` with HTTP 404/403/422/409/503/500.

| Module | Commands (role) |
|---|---|
| auth | `auth.status` (public), `auth.setupGuardian` (public, only when no guardian exists), `auth.login` (public), `auth.loginStudentPin` (public), `auth.logout`, `auth.me` |
| household | `household.get`, `household.update` (guardian) |
| student | `student.list` (student sees self only), `student.create`, `student.update`, `student.setPin`, `student.archive` (guardian) |
| term | `term.list`, `term.create`, `term.update`, `term.addBreak`, `term.removeBreak` (guardian) |
| category | `category.list`, `category.create`, `category.update` (guardian) |
| schedule | `schedule.listRange {from,to,studentIds?}` → occurrences (student: own lanes + together lane); `schedule.createBlock`, `schedule.updateBlock`, `schedule.moveOccurrence {blockId, occurrenceStart, newStart, newDuration?, scope: this|following|all}`, `schedule.setStatus` (student allowed on own if `can_self_mark`), `schedule.deleteBlock {id, undo?}` (a block with done/skipped history is kept hidden as a tombstone; `undo` removes a just-added block outright, ADR-170), `schedule.shiftForward {courseId?|studentId?, fromDate}`, `schedule.conflicts {from,to}`, `schedule.totals {from,to}` |
| rhythm | `rhythm.list`, `rhythm.create`, `rhythm.update`, `rhythm.apply {rhythmId, dates[], studentIds?}` → `{created, blockIds}` (guardian; Undo deletes `blockIds`) |
| course | `course.list`, `course.create`, `course.update`, `course.enroll` |
| lesson | `lesson.list`, `lesson.create`, `lesson.update`, `lesson.setStatus`, `lesson.board {studentId}` |
| assignment | `assignment.list {studentId?, due?}`, `assignment.get`, `assignment.create`, `assignment.update`, `assignment.delete`, `assignment.generatePreview`, `assignment.generateCommit` |
| answerKey | `answerKey.list {textbookId}`, `answerKey.set {textbookId, entries[]}` (guardian only; never returned to students) |
| submission | `submission.getOrCreateDraft {assignmentId}`, `submission.saveDraft`, `submission.submit`, `submission.list {status?}`, `submission.get`, `submission.return {feedback}` |
| attachment | `attachment.list {ownerType, ownerId}`, `attachment.delete`; upload via `POST /api/upload` (multipart) or IPC bytes |
| grade | `grade.set`, `gradebook.course {courseId, studentId}` |
| comment | `comment.list`, `comment.add` |
| book | `book.lookupIsbn`, `book.create`, `book.update` |
| reading | `reading.list {studentId}`, `reading.start`, `reading.logSession`, `reading.finish`, `reading.abandon`, `reading.addCheck` |
| textbook | `textbook.list {studentId?}`, `textbook.add`, `textbook.update`, `textbook.setStatus`, `textbook.projection {textbookId, pace?}` |
| structure | `structure.get {textbookId}`, `structure.quickEntry`, `structure.upsertNode`, `structure.deleteNode`, `structure.importPack`, `structure.exportPack` |
| template | `template.list` |
| portfolio | `portfolio.star`, `portfolio.unstar`, `portfolio.list`, `portfolio.nudges`, `portfolio.buildPdf` |
| compliance | `compliance.status`, `compliance.tasks`, `compliance.completeTask {evidence}`, `compliance.coverage`, `compliance.generateDocument {requirementKey}` |
| program | `program.windows`, `program.syncNow`, `program.follow {windowId}` (adds tentative calendar event), `program.unfollow` |
| calendar | `calendar.icsUrl`, `calendar.rotateIcsToken`, (v0.2) `calendar.connect`, `calendar.disconnect`, `calendar.sync`, `calendar.adoptEvent` |
| library | `library.resources {filters}`, `library.studies {filters}` |
| today | `today.summary` |
| export | `export.json`, `export.csv`, `import.preview`, `import.apply` |
| backup | `backup.now`, `backup.list`, `backup.restorePreview`, `backup.restore` |
| pack | `pack.list`, `pack.install`, `pack.setEnabled` |
| server | `server.status`, `server.enableHousehold {port}`, `server.disableHousehold`, `server.mcpInfo` (how to launch `hearth-mcp`: `{command, exists, householdId, running}`) (desktop only) |
| settings | `settings.get`, `settings.set` |

## B5. Authentication, roles and the household server

Guardians sign in with login + password (argon2id). Students sign in by choosing their name and entering a 4–6 digit PIN (argon2id, rate-limited: 5 failures lock that student for 5 minutes). Sessions are random 256-bit IDs stored server-side; the cookie is `HttpOnly; SameSite=Strict` (and `Secure` when served over HTTPS). Every mutating HTTP request must carry the session's CSRF token in an `X-CSRF-Token` header.

Authorization lives in core: every service function takes an `Actor` (user id, role, household id, student id). Helpers: `require_guardian`, `require_member`, `require_student_scope(student_id)`. A student actor can read only rows whose `student_id` is its own, plus household-lane schedule blocks, and can write only its own drafts, submissions, reading sessions and own block statuses (if `can_self_mark`). Answer keys, other students' data, compliance, settings and community are never readable by a student.

Household-server mode: the desktop app starts the embedded Axum server bound to the LAN interface (default port 8737, configurable) and shows the URL (and `http://hearth.local:8737` when mDNS is enabled). It serves the same web UI. Over plain HTTP on a LAN, the cookie flags above plus CSRF are the minimum; HTTPS with a locally generated certificate is optional and recorded as a deferred improvement if it complicates device setup.

Kiosk mode (desktop): a separate window that loads the student shell for one student and requires the guardian password to leave.

## B6. Frontend routes and layouts

| Route | Screen | Mockup |
|---|---|---|
| `/setup` | First-run wizard | — |
| `/login` | Guardian login + "Student sign-in" | — |
| `/today` | Today dashboard | `Today.dc.html` |
| `/week` | Week planner (Day / Week / Month) | `Main.dc.html` |
| `/lessons` | Lesson boards | (Gradebook side panel pattern) |
| `/gradebook` | Gradebook | `Gradebook.dc.html` |
| `/books` (`?tab=textbooks|reading`) | Books | `Books.dc.html` |
| `/books/textbooks/:id/builder` | Assignment builder | `AssignmentBuilder.dc.html` |
| `/books/textbooks/:id/structure` | Structure editor | — |
| `/compliance` | Compliance | `Compliance.dc.html` |
| `/library` (`?tab=materials|research`) | Library | `Library.dc.html` |
| `/review/:submissionId` | Guardian submission review | — |
| `/portfolio/:studentId` | Portfolio | — |
| `/settings/*` | Students, terms, categories, calendars, server, backup, export, packs | — |
| `/community/*` | Community (v0.4; guardian only) | — |
| `/student/today`, `/student/work`, `/student/work/:assignmentId`, `/student/books`, `/student/grades`, `/student/portfolio` | Student portal | `StudentWeb.dc.html`, `StudentTablet.dc.html`, `KidPortal.dc.html` |

Layout selection for the student shell: desktop when viewport ≥ 1100px and pointer is fine; tablet when 600–1099px or pointer is coarse; phone below 600px. A student with `simplified_mode = 1` always gets the younger-student tablet layout (large tiles, photo-first, audio narration, read-aloud). Guardian pages are responsive: the sidebar stacks above content below 760px and wide tables scroll inside their own container.

## B7. Design tokens

Defined in `docs/design/tokens.json`, mirrored as CSS variables in `web/src/styles/tokens.css`. Fonts: Inter (body), Space Grotesk (headings). Student colors differ in lightness as well as hue. All text meets WCAG AA contrast (4.5:1 body). Never use emoji as icons; use stroke SVG icons.

## B8. File formats

**Content pack** (`.hpack`, a zip): `manifest.json` at the root.

```json
{
  "id": "org.example.faith.catechism",
  "version": "1.0.0",
  "kind": "content-pack",
  "title": "Catechism Course, Ages 6–12",
  "provides": ["courses", "templates", "resources", "studies", "calendar-overlay", "compliance", "structure"],
  "min_hearth": "0.2.0",
  "license": "CC-BY-SA-4.0",
  "files": { "courses": "courses.json", "calendar-overlay": "overlay.ics" }
}
```

**Assignment template** (`packs/templates/<key>.json`):

```json
{
  "key": "aops-section",
  "name": "AoPS section",
  "applies_to": ["section"],
  "steps": [
    { "id": "try", "label": "Try the section's opening problems before reading the solutions", "default": true },
    { "id": "read", "label": "Read section {{node.number}}", "default": true },
    { "id": "video", "label": "Watch the publisher's video for this section (optional)", "default": true },
    { "id": "exercises", "label": "Exercises {{node.number}}.{{range.from}} to {{node.number}}.{{range.to}}", "default": true, "generates_items": true },
    { "id": "fix", "label": "Fix mistakes after checking", "default": true }
  ],
  "range": { "type": "problem_numbers", "label_pattern": "{{node.number}}.{{n}}" },
  "answer_modes": ["answer_photo", "answer", "photo", "typed"],
  "default_answer_mode": "answer_photo",
  "default_grading_mode": "auto"
}
```

Built-in templates: `aops-section`, `aops-chapter-review`, `beast-academy-lesson` (range type `pages`, default answer mode `photo`, grading `parent`), `workbook-pages`, `read-narrate`, `writing-draft-revise`, `custom`.

**Structure pack** (`*.structure.json`): structure only. The loader rejects any key named `text`, `problem_text`, `content`, `solution` or `body` anywhere in the tree.

```json
{
  "format": "hearth-structure/1",
  "book": { "title": "Sample Math 5", "publisher": "Example Press", "isbn": null },
  "nodes": [
    { "kind": "chapter", "number": "1", "title": "Chapter title (optional)", "children": [
      { "kind": "section", "number": "1.1", "problem_sets": [ { "kind": "problem_set", "numbering": "1.1.{n}", "problem_count": 8 } ] }
    ] }
  ]
}
```

**Compliance pack** (`packs/compliance/<id>/pack.yaml`): the format in Part A §8.12, plus `verified: true|false`. Unverified packs never appear in the jurisdiction picker.

**Program feed** (`feeds/published/<jurisdiction>.json` + `<jurisdiction>.json.sig`): `{ "format": "hearth-programs/1", "jurisdiction": "US-TX", "version": "2026.11.12.1", "generated_at": "…", "windows": [ <record as in Part A §8.12> ] }`. The signature is ed25519 over the exact file bytes, base64-encoded in the `.sig` file. Clients verify against `feeds/public.key` compiled into the binary; an unverifiable or older-version feed is ignored and the last good state is kept.

**Export** (`hearth-export-<date>.zip`): `export.json` (format `hearth-export/1`, every table keyed by name, schema version) plus `blobs/<hash>`. Answer keys are included (they are the household's own data); structure exports to packs never include answer keys.

## B9. Program-feed watcher (operations)

`hearth-feedwatch` reads `feeds/sources/*.yaml`:

```yaml
program: us-tx/tefa
jurisdiction: US-TX
cycle_hint: "2027-28"
sources:
  - url: https://educationfreedom.texas.gov
    role: primary
    extract:
      kind: html_text
      patterns:
        - name: window
          regex: "(?i)(applications?[^.]{0,80}?)(open|opens)[^.]{0,40}?(January|February|March|April|May|June|July|August|September|October|November|December) (\\d{1,2}),? (\\d{4})"
schedule: "0 */6 * * *"
```

Each run fetches each source (timeout 20 s, one request per source per run, identifying user agent), stores a snapshot, extracts candidate dates, and compares them with the published record. A difference becomes `feeds/pending/<program>-<timestamp>.json` with the before/after values and the matched text as evidence. A maintainer runs `hearth-cli feed approve <id> --by <name>`, then `hearth-cli feed sign` (private key from `HEARTH_FEED_SK`, never committed), then publishes `feeds/published/` to static hosting. Projections are computed by the CLI from the previous cycle and stored as `projected` until approval of official dates.

## B10. Testing and definition of done

Core: unit tests per service and engine (rrule expansion, conflicts, shift-forward, grading math, pacing, answer normalization, compliance evaluation, feed verification). API: a table-driven authorization test that runs every command as guardian, co-teacher, own student and sibling student and asserts the allowed set. Web: component tests for every shared component and every page in its main states, with axe checks. E2E (Playwright, against `hearth-server` with a fresh data dir): first-run; add students; drag a block; recurring move; build assignments from a textbook; student turns in on tablet viewport; guardian grades; portfolio star; compliance program window states from fixtures; export/import round trip.

A step is done when its Check passes and `scripts/check.sh` passes. A phase is done when its gate is recorded in `PROGRESS.md` with all drift questions answered yes.

## B11. Configuration

`hearth.toml` (desktop: in the app config dir; server: path from `--config` or `HEARTH_CONFIG`). Every key can be overridden by an env var `HEARTH_<SECTION>_<KEY>`.

```toml
[storage]
data_dir = "./data"

[server]
bind = "127.0.0.1"        # desktop household mode uses the LAN address
port = 8737
max_upload_mb = 25

[feeds]
url = ""                  # base URL of published program feeds; empty = feed sync disabled (UI says so)
poll_hours = 24

[calendar.google]         # v0.2; empty = "not configured" in UI
client_id = ""
[calendar.microsoft]
client_id = ""

[ai]                      # optional local model for comprehension questions
endpoint = ""             # e.g. an Ollama URL; empty = feature hidden

[backup]
dir = ""                  # empty = <data_dir>/backups
keep_daily = 14
```

## B12. Things that need a person (deploy-time, not build-time)

The build never blocks on these. Each is implemented behind configuration with a mock or fixture and listed in `docs/DEFERRED.md`: OAuth app registrations (Google, Microsoft); code-signing and notarization certificates; app-store accounts; a domain and static hosting for program feeds; the feed signing key ceremony; a Matrix homeserver for the community; legal/privacy review (including children's privacy law for the hosted mode); educator-authored assessment content; verification of state compliance packs beyond Texas; trademark search for the name.

## B13. Conventions

Core never panics on user input; every fallible path returns `CoreError`. All timestamps stored in UTC; all display and recurrence math in the household time zone. Migrations are forward-only. User-facing strings live in `web/src/i18n/en.json`. Every drag interaction has a keyboard alternative. Every destructive action has undo or a confirmation. Use the wording from the mockups for labels, buttons and empty states.
