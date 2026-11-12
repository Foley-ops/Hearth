# DECISIONS

Short architecture decision records. One per library, version or approach choice.

Template:

```
## ADR-NNN: Title
Date: YYYY-MM-DD
Decision: what was chosen.
Reason: why.
```

---

## ADR-001: Cargo workspace layout and edition
Date: 2026-11-12
Decision: One Cargo workspace (resolver 3, edition 2024) with crates under `crates/` per PROJECT §B1. Shared version 0.1.0 via `workspace.package`.
Reason: Matches the repository layout in §B1; edition 2024 is the current stable edition.

## ADR-002: Windows build toolchain without admin rights
Date: 2026-11-12
Decision: Build on the host with Rust stable (rustup, MSVC target), MSVC 14.52 from the installed Visual Studio 2026, and the Windows SDK 10.0.26100 headers/libs taken from Microsoft's official `Microsoft.Windows.SDK.CPP(.x64)` NuGet packages, wired through `INCLUDE`/`LIB`/`VCINSTALLDIR`. Node 26.13.1 LTS portable zip.
Reason: The build machine has Visual Studio but no Windows SDK and no admin rights; the NuGet SDK and portable Node need neither. CI uses standard runners and is unaffected.

## ADR-003: Rust toolchain pinned to 1.99.1
Date: 2026-11-12
Decision: `rust-toolchain.toml` pins Rust 1.99.1 (latest stable at build start) with rustfmt and clippy. Workspace lints set `clippy::all = warn`; `scripts/check.sh` and CI run clippy with `-D warnings`.
Reason: Reproducible builds; lint policy from BUILD_PLAN S004.

## ADR-004: Web scaffold versions
Date: 2026-11-12
Decision: Vite 8 + React 19 + TypeScript 7 (from `create-vite` react-ts template), `strict: true`. Node 26 LTS / npm 11. Versions pinned by `web/package-lock.json`.
Reason: Latest stable at build start per §B2.

## ADR-005: TypeScript 6.0 instead of 7, ESLint instead of oxlint
Date: 2026-11-12
Decision: Pin TypeScript ~6.0 and replace the template's oxlint with ESLint 10 + typescript-eslint 8, Prettier 3, Vitest 5 + jsdom + Testing Library + axe-core.
Reason: §B2 names ESLint; typescript-eslint supports TypeScript < 6.1 only, so TS 7 would break linting.
