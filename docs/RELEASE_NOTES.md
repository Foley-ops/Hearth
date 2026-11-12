# Release notes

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
