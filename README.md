# Hearth

**Hearth runs a homeschool from one place: the week's plan, lessons, grades, books, reading, and the state's paperwork.** It is local-first: a family's data lives on their own computer and leaves only when a guardian switches on a feature that sends it. Guardians plan and track. Each child gets a student portal that shows only their own work, in a desktop browser or on a tablet, so no child needs a phone.

What it does:
- **Week planner.** Drag-and-drop blocks for each child and for the whole family, reusable day rhythms, and "shift unfinished forward".
- **Lessons and gradebook.** Assignments built from a textbook's structure (chapters, sections, problem numbers; never the book's text), weighted categories, rubrics and assessments.
- **Books and reading.** Textbooks in use and queued, reading logs, and progress across the term.
- **Compliance.** Each state's requirements as a checklist with evidence. Texas is verified; other states are unverified drafts. Program dates, such as the Texas Education Freedom Account window, come from a signed feed.
- **Optional extras.** AI helpers that run locally or with your own key and only draft, a parent community (Matrix), and plugins.
- **Your data stays yours.** Everything exports in open formats. Run it as a desktop app, a household server or Docker; a hosted mode serves many households.

Status: **v0.9.0**. The [user guide](docs/USER_GUIDE.md) explains how to use it, the [release notes](docs/RELEASE_NOTES.md) list what each release added, and [DEFERRED](docs/DEFERRED.md) lists what still needs a person (code signing, OAuth registrations, hosting, legal review, educator content).

## Screenshots

These come from the built-in demo household: Eli, 11, in 5th grade, and June, 6, in 1st grade, in Texas.

**Today.** The home screen. A card for each child shows what's on now and next, what's due today and the book in progress. Below them: what needs you (an open compliance task, a grade that is slipping), compliance at a glance, what's coming up, and reading this term.
![Today](docs/screenshots/today.png)

**Week planner.** Each child has a lane per day, and family blocks span the whole day. Drag a block to move it, tap its pill to go Plan → Now → Done, apply a day rhythm ("Co-op Wednesday") with one click, and watch the week's hours on the right.
![Week planner](docs/screenshots/week.png)

**Gradebook.** One card per course with its weighted grade. Type a score and the average updates. Blank scores are left out, never counted as zero.
![Gradebook](docs/screenshots/gradebook.png)

**Books.** Each child's textbooks (finished, in use, queued) and their structure, which lessons and assignments are built from.
![Books](docs/screenshots/books.png)

**Progress.** Charts across the term for each child, with gentle flags when something is drifting.
![Progress](docs/screenshots/progress.png)

**Compliance.** Your state's requirements as tasks, each with the evidence you attach, and where each rule comes from.
![Compliance](docs/screenshots/compliance.png)

## Run it

### 1. Install the tools (once)

All systems need [Git](https://git-scm.com), [Rust](https://rustup.rs) (stable; `rust-toolchain.toml` picks it) and [Node.js](https://nodejs.org) 22 or newer.

| OS | Also install |
|---|---|
| **Windows 10/11** | [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with "Desktop development with C++". WebView2 is already on Windows 11. |
| **macOS** | `xcode-select --install` |
| **Linux** (Debian/Ubuntu) | `sudo apt install build-essential pkg-config libssl-dev libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libsoup-3.0-dev libjavascriptcoregtk-4.1-dev` (the last six are needed only for the desktop app) |

### 2. Get the code and build the web app

The same on every OS (on Windows, use PowerShell or Git Bash):

```bash
git clone https://github.com/Foley-ops/Hearth.git
cd Hearth
npm --prefix web ci
npm --prefix web run build
```

### 3a. Try it in the browser with the demo household

```bash
cargo run -p hearth-cli -- seed --demo --data-dir demo-data
```

Then start the server on that data. macOS and Linux:

```bash
HEARTH_STORAGE_DATA_DIR=demo-data cargo run -p hearth-server
```

Windows (PowerShell):

```powershell
$env:HEARTH_STORAGE_DATA_DIR="demo-data"; cargo run -p hearth-server
```

Open <http://localhost:8737> and sign in as `demo` with the password `demo-password`. Leave out the seed step and `HEARTH_STORAGE_DATA_DIR` to start with an empty household and its setup screen.

### 3b. Run the desktop app

```bash
cargo install tauri-cli --version "^2" --locked
cd crates/hearth-desktop
cargo tauri dev
```

To build an installer, run `cargo tauri build` in the same folder: an `.exe` on Windows, a `.dmg` on macOS, or a `.deb` or AppImage on Linux. The installers are unsigned for now (see DEFERRED).

### Other ways to run it

| How | Command |
|---|---|
| Docker (any OS) | `docker compose up`, then open <http://localhost:8737> (data is kept in the `hearth-data` volume) |
| Hosted, many households | the server with `HEARTH_SERVER_HOSTED=true` |
| Community (optional) | `[community] homeserver = "https://…"` (a Matrix homeserver); `hearth-discovery` is a separate service |
| All checks | `bash scripts/check.sh` (`CHECK_E2E=1` adds the Playwright suite) |

## Layout

| Path | What it is |
|---|---|
| `crates/hearth-core` | Domain logic and storage (SQLite; PostgreSQL schema behind the `postgres` feature) |
| `crates/hearth-api` | The command registry, roles and the authorization matrix and isolation suites |
| `crates/hearth-server` | HTTP server (Axum) for the household server, self-hosting and hosted mode |
| `crates/hearth-desktop` | Tauri desktop app (tray, kiosk student window, household server) |
| `crates/hearth-cli` | `hearth-cli`: feeds, packs, research and maintenance |
| `crates/hearth-feedwatch` | Program-feed watcher (service side) |
| `crates/hearth-community-client` | Matrix client for the parent community |
| `crates/hearth-discovery` | Opt-in parent discovery service |
| `crates/hearth-codeplugins` | WASM code plugins (Extism) with capability checks |
| `web` | React web app (guardian app and student portal) |
| `e2e` | Playwright end-to-end tests |
| `packs`, `feeds`, `plugins`, `fixtures` | Content packs, program feeds, plugin sources, test fixtures |

## Documents

| File | What it is |
|---|---|
| `CLAUDE.md` / `AGENTS.md` | Instructions for the coding agent (identical) |
| `docs/IDEA.md` | The original idea in the owner's words, requirements, non-negotiables, drift checklist. The north star. |
| `docs/PROJECT.md` | Technical write-up: Part A design, Part B implementation reference |
| `docs/BUILD_PLAN.md` | The 232 ordered steps from empty repo to v0.5 |
| `docs/PROGRESS.md` | Step checklist, phase-gate log and the final summary |
| `docs/DECISIONS.md` | Architecture decision records |
| `docs/DEFERRED.md` | Everything that needs a person, and the mock or fixture standing in |
| `docs/USER_GUIDE.md`, `docs/RELEASE_NOTES.md`, `docs/FEED_OPERATIONS.md` | For families, for releases, for feed maintainers |
| `docs/design/` | UI spec, design tokens and the approved mockups |
| `docs/research/COMPETITORS.md` | Competitive research and the verified facts the design relies on |

## License

Hearth is free software under the GNU Affero General Public License, version 3 or (at your option) any later version (`AGPL-3.0-or-later`; full text in `LICENSE`). That covers the Rust workspace in `crates/` (server, desktop app and the rest) and the web app in `web/` that ships inside them. If you modify Hearth and let people use it over a network (for example a hosted Hearth), you must offer them the source of your version (AGPL section 13).

The plugin development kit is MIT (`plugins/LICENSE`): the example and test plugins in `plugins/`, the example content pack `fixtures/packs/example-faith/`, and the starters that `hearth-cli plugin new --kind content|code` writes. MIT lets you build your own plugins from them under any license, as long as the MIT notice stays with the parts you copy. See ADR-165 in `docs/DECISIONS.md`.
