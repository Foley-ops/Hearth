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
