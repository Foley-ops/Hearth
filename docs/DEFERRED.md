# DEFERRED

Things that need a person. Each is built behind configuration with a mock or fixture so the build never blocks.

| Item | Why it needs a person | Where the mock lives |
|---|---|---|
| Project license (AGPL vs MIT/Apache, PROJECT §13) | Owner's business decision before first public release | No `license` field set in `Cargo.toml` / `package.json` |
| Code signing (Windows Authenticode) and macOS notarization | Needs certificates and developer accounts owned by a person | Installers build unsigned: `npm --prefix web exec tauri build` in `crates/hearth-desktop` (debug NSIS verified in S054; release `Hearth_0.1.0_x64-setup.exe`, 8.4 MiB, built in S192). macOS/Linux bundles need those hosts. |
| Program feed signing key ceremony | A maintainer must generate and hold the production ed25519 key (`HEARTH_FEED_SK`) | `feeds/public.key` is a development key (private half kept out of git as `feeds/*.sk`); tests sign fixtures with a test-only key (`programs::verify::testkey`). Replace `feeds/public.key` after the ceremony. |
| Static hosting for program feeds (and a domain) | Needs an account and a domain owned by a person | `feeds.url` is empty by default, so installs show "Program feed sync is off" with the reason; e2e tests serve signed fixtures from a local server. See `docs/FEED_OPERATIONS.md`. |
| Feed key custody and the watcher schedule | A maintainer must hold `HEARTH_FEED_SK` and run `hearth-feedwatch` on a schedule | Procedures in `docs/FEED_OPERATIONS.md`; tests use a test-only key; `repository_has_no_committed_secrets` guards the repository. |
| Encryption at rest (SQLCipher, feature `sqlcipher`) | SQLCipher needs OpenSSL built per target (not available on this build machine without admin rights), and keying the database to the guardian password needs a "locked until sign-in" desktop start-up that a person should design and review | The `sqlcipher` feature exists and stops the build with this explanation (no false sense of encryption). Data stays in the OS user's profile; full-disk encryption (BitLocker/FileVault) is the recommended protection for now. |
| Google and Microsoft OAuth app registrations | A person must register desktop OAuth clients (Google Cloud console, Microsoft Entra) and accept their terms | `calendar.google.client_id` / `calendar.microsoft.client_id` are empty by default, so Settings → Calendars shows "Not configured" and nothing is attempted. Adapters are tested against mocked HTTP. PKCE + loopback means no client secret is ever stored. |
| Docker image build | Docker is not installed on the build machine (no admin rights) | `Dockerfile` + `docker-compose.yml` are validated by `dockerfile_is_well_formed` (hearth-server tests); the CI `docker` job builds the image and checks `/healthz`. |
