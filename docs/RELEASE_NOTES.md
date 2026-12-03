# Release notes

## Unreleased

**Changes.** In the desktop app, attached files now open inside Hearth: clicking a file opens it in its own window (PDFs in the built-in PDF viewer), and photos, recordings and other files show on the pages that list them. Before, they worked only in the browser version. A student window opens only that student's own files, and a file window closes when the window that opened it signs out or someone else signs in there. HEIC photos show a short note in the file window on Windows and Linux (Export record gets the file). Checked on Windows; macOS and Linux are listed in DEFERRED.md.

## v0.8.1

**Subject balance.** Each subject can now belong to an area (English, Math, Science, Social studies & history, World language, Computer science, Arts, PE & health, Electives, Other), set by you under Settings → Courses → Subjects; Hearth never guesses one. A new **Subject balance** section on Progress shows, for one child and one school year, the courses, lessons and assignments done, linked time and credits in each area, with everything counted one click away. It states facts only: no targets, no warnings, no comparison with anyone.

**The high-school record.** The transcript is now a full record. Each line has an area, a level, where it was taken and the provider, **Completed**, **Counts for high school**, a **College prep** tag, a lab tick for Science, and its own description, syllabus, materials and files. **Add a past course** enters courses from any school year, including ones from before Hearth. Courses carry the same fields as defaults, copied once by **Add this year's courses**. The record totals high-school credits by area, earned and in progress, and keeps your GPA, scale and grading scale exactly as you type them. Hearth never awards a credit or calculates a GPA.

**Documents for applications.** The transcript PDF now prints area, level, where taken and status, totals completed credits only, and adds credits by area and your GPA text. **Export record** downloads one zip with the transcript, a course-descriptions PDF with syllabi, `record.json`, `record.csv` and every attached file. **High-school courses only** applies to both.

**College targets.** A **College targets** tab on the transcript (guardians only) keeps what the colleges your child is looking at ask for. Hearth doesn't know any college's requirements: it ships none and fetches nothing. **Find a college's requirements** explains where to look (the college's admissions pages and its Common Data Set) and offers search links that open in your browser. You enter each target in a form shaped like the Common Data Set's C5 table, with its source address and the date you checked it. The gap view compares the record with each target in code, with the evidence and the sum behind every cell, and **Counts toward** links a course or line to a specific requirement. The College prep badge shows wherever courses are listed, also on your child's My grades; the Counts toward chips are for guardians only.

**About me.** Children have a new **About me** page in the student portal where they can write the colleges they're hoping for and what they'd like to do after school, in their own words. You can read it under Settings → Students; nobody else can, and nothing in Hearth uses it.

**Docs.** The user guide has a new §14 on subject balance, the high-school record and college targets, and About me in §6; the privacy notes cover goals and the search links.

**Changes.** In the desktop app, a link that opens in a new window (the college search links and the Compliance page's source links) now opens in your system browser; before, clicking one did nothing.

**Still to come.** A reviewer's check of the "Find a college's requirements" wording, the release default search site, areas on plugin courses (a Plugin API v1.1 decision), Word documents as attachments, a hand check of those links in the macOS and Linux desktop apps, and opening attached files in the desktop app (they open in the browser version) are listed in DEFERRED.md.

## v0.8.0

**AI helpers for students, if you want them.** In Settings → AI → Students you can turn helpers on for each child, one at a time. The hint tutor gives hints on an assignment problem. It never gives the answer: Hearth checks every reply against your answer key before the child sees it and puts a safe hint in place of any reply that would give it away. The writing coach asks questions about the child's draft and never rewrites it. Word help explains a word in the child's own reading. The practice quiz makes a few original questions and is scored by Hearth, not by a model. Dictation lets a child speak instead of type, and younger children get it too. Settings offers helpers on a model on this computer only. They are off during tests, have daily limits and a hint limit per problem, and never change a grade, a submission or a schedule. Work done with hints is marked **assisted** on the Progress page, and you can read every conversation, including any reply Hearth held back.

**Speech on this computer.** Speech-to-text (whisper.cpp) turns a child's spoken narration into a draft transcript for you to review, and a spoken note about the day ("we did an hour of piano") into suggested **done** blocks. Read-aloud uses a Kokoro voice when one is set up, and otherwise the device's own on-device voice. Speech never goes to a cloud service. Hearth does not ship the speech programs yet; see DEFERRED.md.

**Accessibility.** Read any page aloud, use an easier-to-read display, translate the guardian pages for reading (a view only; nothing is saved), and type by voice into notes and comments. Children get their own reading options (**Aa**).

**Privacy and docs.** `docs/PRIVACY_NOTES.md` lists the data classes and, for every feature, what can leave the computer and what switch allows it. It is engineering notes, pending legal review. The user guide now covers Progress, AI, plugins and connecting an AI app.

**Changes.** The library's weekly link check is now off until you turn it on (`[library] link_check` in `hearth.toml`), and it no longer marks every link broken when the computer is offline. Adding blocks from the Unscheduled tray, a day rhythm, the Add block dialog or an accepted draft now offers **Undo**. The Progress, My progress and AI settings screens were brought in line with their designs. Changes include project marks drawn as diamonds, the practice and quiz averages stated in C2's title, a chapter strip and streak squares on the child's page, feature descriptions, a budget bar, a way to change a cloud key, and switches.

**Still to come.** Bundled speech programs and models, how well the helpers work with real models, educator review of their wording, testing on real tablets, a content-safety list for word help, and the legal review of the privacy notes are listed in DEFERRED.md.

## v0.7.0

**AI, only if you want it.** Every AI feature is off until a guardian turns it on (Settings → AI), and Hearth works fully without it. Choose a local model (for example through Ollama or any OpenAI-compatible server) or a cloud provider with your own key; a local model is used first when one is set up. Each feature has its own switch and its own choice of whether children's work may go to a cloud model. Children's names are replaced with labels before anything reaches a model, private details are masked, and a book's text and your answer key are never sent. Every call, and every refusal, is listed in the AI log.

**Drafts, never decisions.** Everything an AI feature writes lands in the drafts inbox. Nothing changes your schedule, grades, records or messages until you read it, edit it if you like, and accept it. Numbers, flags, levels and grades always come from Hearth's own calculations; a model may explain them, and any number it adds that Hearth did not give it is marked "Check numbers".

**What the AI features do.** Progress: a weekly digest, flag explanations, a struggle playbook, a mastery gap review, a catch-up plan, a misconception finder and placement interpretation. Planning: a term syllabus, a week plan shown as changes on the week, project, unit study and outing planners, and a family rhythm helper. Materials: original practice sets, spaced review quizzes, comprehension questions and narration prompts, rubrics, leveled and decodable text, vocabulary and flashcards, interest-based word problems and printable worksheets. Grading help: writing feedback with a *suggested* score, reading answers from a photographed worksheet, handwriting transcription, and turning a table of contents into a textbook structure. Documents: message drafts, report-card comments, portfolio captions, term narratives, course descriptions, compliance answers and letters drawn only from the compliance pack, a research explainer, a resource finder and **Ask Hearth**. `hearth-cli ai eval` scores the features against saved cases.

**Connected AI apps (MCP).** A guardian can connect an AI app such as a desktop assistant to Hearth (Settings → AI → Apps). Each connection has a scope (read, draft or admin), expires after 90 days and can be revoked at once. Apps act as the guardian who connected them, can only read summaries and create drafts, and every call is in the AI log. Students can never connect an app.

**Also.** Rubrics can be written by hand in the Gradebook (**New rubric**) and attached to assignments, with or without AI.

**Still to come.** Real-model quality, educator review of the prompts, and AI features for students (Phase 25) are listed in DEFERRED.md.

## v0.6.0

**Progress.** A new **Progress** page shows, for one child at a time and by range (4 weeks, term, year), how long books take, how long textbook sections take, how a textbook is tracking against its plan, first-try mastery by section, grades over time with their usual range, practice against tests, and planned vs done school hours. Every number is computed on your computer from your own records, every chart can show its numbers as a table and download them as CSV, and selected charts can go into the portfolio PDF.

**Early warnings.** Hearth looks for the patterns a parent would want to know about early: a section that took twice as long as usual, falling behind a textbook plan, reading slowing down, an unusually long book, grades drifting or slowly sliding, test scores dropping in a row, tests lagging practice, and unfinished work piling up. Each flag says what it found, shows the numbers and the rule, links to its chart, and can be dismissed or snoozed for two weeks; at most three show at a time, and each child's top flag appears in Today. Thresholds are settings. A child is only ever compared with their own history.

**Children's progress pages.** Guardians can turn on a progress page for each child (Settings → Students): a bookshelf of finished books, reading streak, personal bests and textbook progress, with optional class trend arrows. It never shows warnings, percentiles or brothers and sisters. Younger children can get a shelf-and-stickers page.

**Plugin API v1.** Plugins are now one signed `.hpack` format for content and code. The install screen shows who signed a package and every permission in plain words, with the ones that read children's work highlighted; you can untick any of them. Code plugins run sealed off with time, memory and output limits, can read only what you allowed, and never change anything themselves: everything they propose waits in a drafts inbox for you to accept. Settings → Plugins has a kill switch, per-plugin pause, and a log of every call a plugin made. Plugins that can read Progress flags or compliance records run only for guardians. Plugins can add a sidebar page, a Today card, a Progress report or a section on a child's page, react to events (an assignment graded, a section done, a new week), and offer actions. The developer kit (`hearth-cli plugin new | validate | test | pack | sign`) and `docs/PLUGIN_DEVELOPERS.md` cover building one. Examples: a faith studies content pack, a reading-minutes report, and a spaced-review plugin that suggests review work after a section is done.

**Changes.** Code plugins built for v0.4–v0.5 (`.hplugin`) no longer run; their records are kept, and their authors can rebuild them for Plugin API v1. The bundled example packs are re-signed.

## v0.5.0

**Hosted mode.** One Hearth server can host many households (`HEARTH_SERVER_HOSTED=true`). Parents sign up and create their own household; children never sign up. Each household's records and files are kept apart: an isolation suite runs every command as another household and fails on any leak or change. Each family gets its own student sign-in link, so a shared server never lists one family's children to another. Whole-server features (backups, imports, installing content packs, calendar accounts) are left to the server operator there.

**Privacy controls.** Settings → Privacy lists what you agreed to (creating the household, each child's account, joining the community, plugin permissions), downloads everything in open formats, and deletes the whole household, every record and file, after you type its name. Legal review of the hosted service is still to come (see DEFERRED.md).

**Adaptive assessment.** Assessment packs that ship calibrated item parameters can run adaptively: one question at a time, chosen to be most informative (Rasch or 2PL), stopping once the estimate is precise enough, with the ability estimate and its margin on the report. No calibrated pack exists yet; packs without calibration run as fixed-form checks as before.

**Mobile.** Not built in this release: tablets use the student web portal. An Android build workflow is ready to run where the Android tools are installed.

## v0.4.0

**Community (parents only).** When a Hearth points at a Matrix homeserver (`[community] homeserver`), guardians get **Community**: groups, direct messages, local events with **Add to calendar**, and sharing lesson plans and content packs (**Install pack**). Signing in requires agreeing to the code of conduct. Without a homeserver the community is hidden. Students can never reach it: every community page and command answers 403 for a student session.

**Moderation.** Report a message to the server's administrators, block a parent (their messages disappear for you), make other parents group moderators, take down messages and remove members. New community accounts have lower limits for their first week.

**Discovery service.** `hearth-discovery` is a separate, self-hostable service where parents can publish an opt-in profile (county or metro area only, children as age bands, approaches, interests) and search for others. It refuses coordinates, addresses and ZIP codes and rate-limits searches and new profiles. Hearth has no screen for it yet.

**Code plugins.** WebAssembly plugins (`.hplugin`) run sealed off from your computer and can only do what you approve at install (read students or the reading log, add notes, add reports, reach a listed web domain). The example **Reading minutes by week** plugin adds a report.

## v0.3.0

**Self-hosting.** A multi-stage `Dockerfile` and `docker-compose.yml` run `hearth-server` with the web app and a data volume (CI builds the image). A `postgres` cargo feature ships the schema translated for PostgreSQL 17 and checked in CI; the services themselves still run on SQLite (see DEFERRED.md).

**External results.** Record MAP Growth, i-Ready, CAT or publisher placement results (date, scale score, percentile, the score report attached) and see each child’s scale scores over time (Gradebook → Assessments).

**Placement checks.** Educator-authored assessment packs (YAML, validated against a published JSON Schema) are delivered one section at a time in the student portal: multiple choice, numeric, short text, upload and read-aloud items, with branching by section score. Parent-scored items wait for you; the report shows a skills profile and the pack’s placement. A small **Demo Math Check** pack shows how it works and is labeled "Demo only, not for placement" everywhere; real packs need educators.

**Transcript.** Courses, final grades and credits by school year (filled from the gradebook; you set grades and credits) and a transcript PDF.

**Shared textbook structures.** Export a textbook’s structure as a shareable `.hpack` marked unreviewed or "checked against my copy"; imports show the review status. Answer keys and book text are refused in packs.

## v0.2.0

**Calendars.** Two-way sync with Google Calendar, Microsoft 365 and CalDAV (iCloud, Fastmail, Nextcloud): Hearth's blocks are pushed, other calendars' events come in as dashed read-only ghosts you can **Adopt**. Incremental (sync tokens and etags). Google and Microsoft need an app registration (see DEFERRED.md); until then they show "Not configured" and nothing is attempted. Settings → Calendars also shows the read-only ICS feed links with copy and rotate.

**Library.** Materials: the curated resource directory with subject chips, search, cost, tags, "Add to a course", and a weekly link check so dead links are never shown as live. Research: studies by category with an honest evidence label (peer-reviewed journal, government report, advocacy organization), "Peer-reviewed only", and `hearth-cli research add --doi` for maintainers.

**Plugins.** Content packs (`.hpack`, data only) add courses, templates, resources, research, calendar dates, textbook structures or a compliance draft; enable, disable and uninstall from the Plugins page. An example faith-studies pack ships as a fixture.

**Compliance drafts.** `hearth-cli pack new-state` creates empty, unverified state packs; five drafts (CA, FL, NY, PA, OH) exist with no requirements and never appear in the jurisdiction picker until a maintainer verifies them.

## v0.1.0 (MVP)

The first release that runs a two-student homeschool for a month without spreadsheets.

**Runs on your computer.** Windows/macOS/Linux desktop app (installers are unsigned for now), with an optional household server so children can use a tablet or another computer at home, and a self-hostable `hearth-server`. Everything works offline; household data stays on the machine.

**Planning.** Week planner with a lane per student plus a together lane; drag to move or resize with undo and a full keyboard path; repeating blocks (RRULE) with this / following / all; day rhythms; shift unfinished work forward around breaks; life blocks (meals, chores, park); conflicts; month and day views; an Unscheduled tray. Today dashboard with now/next per child, what needs you, coming up and reading. Read-only ICS calendar feeds per household and per child.

**Teaching.** Courses with weighted, points, letter, 4-point mastery or complete/not-yet grading; lessons board; gradebook with live averages; report-card PDF.

**Books.** Reading log with sessions, comprehension checks and term stats; textbook shelf with structure (never the book's text), pace projections that respect breaks, and series that promote the next book.

**Assignment builder.** AoPS, Beast Academy, workbook, read-and-narrate, writing and custom templates; generate a range, pace it over school days and place it on the planner; a private answer key with value-based checking of fractions, decimals and mixed numbers.

**Student portal.** PIN sign-in; desktop, tablet, phone and younger-student layouts; typed work, photos, audio narration; auto-check and self-check; grades and portfolio when allowed; a kiosk "student window" on desktop. Students see only their own work.

**Compliance (Texas).** A verified, source-cited Texas pack; withdrawal-letter task with a generated letter (and PDF); subject coverage with gaps; Texas Education Freedom Account window from the signed program feed (projected → announced → open → closed, with sources and last-checked times), which can be followed onto the calendar.

**Records.** Portfolio with stars, notes and photos, monthly nudges and a portfolio PDF; attendance and hours from completed blocks; daily backups with preview-and-restore; full JSON export (with files) and CSV export; restore on first run.

**Quality.** Authorization matrix over every command (guardian, co-teacher, own student, sibling); axe WCAG 2.1 AA sweep on every route at desktop, tablet and phone sizes; heavy-week performance budget (render < 1 s, drag commit < 150 ms).

**Not yet** (see `docs/DEFERRED.md`): code signing, feed hosting and the production signing key, encryption at rest, OAuth calendar sync, and verified compliance packs for states other than Texas.
