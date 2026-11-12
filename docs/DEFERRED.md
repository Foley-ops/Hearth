# DEFERRED

Things that need a person. Each is built behind configuration with a mock or fixture so the build never blocks.

| Item | Why it needs a person | Where the mock lives |
|---|---|---|
| Project license (AGPL vs MIT/Apache, PROJECT §13) | Owner's business decision before first public release | No `license` field set in `Cargo.toml` / `package.json` |
| Code signing (Windows Authenticode) and macOS notarization | Needs certificates and developer accounts owned by a person | Installers build unsigned: `npm --prefix web exec tauri build` in `crates/hearth-desktop` (NSIS bundle verified on Windows, S054) |
