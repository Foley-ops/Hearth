# Hearth

A local-first homeschool management app: plan the week with drag and drop, track lessons, grades, books and textbooks, build assignments from a textbook's structure, run a student portal for the browser and the tablet, keep compliance and program deadlines current, place students with educator-authored checks, and connect with other homeschooling parents. It runs as a downloadable desktop app, a self-hosted server, or a hosted site.

Status: **v0.5.0**. See `docs/RELEASE_NOTES.md` for what each release added, `docs/USER_GUIDE.md` for how to use it, and `docs/DEFERRED.md` for what still needs a person (signing certificates, OAuth registrations, hosting, legal review, educator content, verification of states beyond Texas).

## Run it

| How | Command |
|---|---|
| Desktop app (development) | `npm --prefix web ci && npm --prefix web exec tauri dev` in `crates/hearth-desktop` |
| Desktop installer (Windows, unsigned) | `npm --prefix web exec tauri build` in `crates/hearth-desktop` |
| Self-hosted server | `npm --prefix web run build && cargo run -p hearth-server` (serves `web/dist` on port 8737) |
| Docker | `docker compose up` (data in the `hearth-data` volume) |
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
