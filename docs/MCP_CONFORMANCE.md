# MCP conformance: official suite and Inspector

Date: 2026-11-14. Closed the DEFERRED.md row "Official MCP conformance suite and MCP Inspector (S314)": every gap found is fixed or explained below (ADR-162, ADR-163). The offline cases that run in CI are `crates/hearth-mcp/tests/conformance.rs` (ADR-113); this file records one run of the official tools against a real build.

## What ran

| Tool | Version | Used for |
|---|---|---|
| `@modelcontextprotocol/conformance` | 0.1.16 | `server` mode, `--suite all` (31 server scenarios) |
| `@modelcontextprotocol/inspector` | 2.15.0 | CLI mode (`--cli`), both transports |
| `@modelcontextprotocol/sdk` (installed with the Inspector) | 1.32.2 | the suite's protocol checks over stdio (see "stdio") |
| Node / npm | 26.13.1 / 11.20.0 | |
| Hearth | 0.8.0, debug build, rmcp 3.10.0 | `hearth-server` (`POST /mcp`) and `hearth-mcp` (stdio) |

Everything ran on one Windows 11 machine over loopback, against a demo household. The tools were installed with npm into a scratch folder outside the repository; nothing in the repository depends on them, and the test suite still never touches the network.

### Set-up

```sh
cargo build -p hearth-cli -p hearth-server -p hearth-mcp
target/debug/hearth-cli seed --demo --data-dir <data>

# Run 1, the default configuration ([mcp] allowed_origins and allowed_hosts empty):
HEARTH_STORAGE_DATA_DIR=<data> HEARTH_SERVER_BIND=127.0.0.1 HEARTH_SERVER_PORT=8765 \
  HEARTH_WEB_DIR=web/dist target/debug/hearth-server
# Run 2, with the loopback origin and host listed:
HEARTH_MCP_ALLOWED_ORIGINS=http://127.0.0.1:8766,http://localhost:8766 \
HEARTH_MCP_ALLOWED_HOSTS=127.0.0.1:8766,localhost:8766  (plus the same variables as run 1)
```

Connections were made the way the Connected AI apps screen makes them: the demo guardian signed in (`POST /api/auth.login`), then `POST /api/mcp.connection.create` with `{"appName", "scope", "transport", "acknowledgeAdmin": true}` for an `admin`/`stdio`, an `admin`/`http` and a `read`/`http` connection. Admin scope was used so every tool (16) is listed.

**stdio.** `hearth-mcp` is a byte pipe to the desktop app's local endpoint (ADR-108), and the desktop is a Tauri window. A 15-line scratch program ran only that endpoint, exactly as `hearth-desktop` does at start-up:

```rust
let app = hearth_api::App::new(hearth_core::db::open(&config.data_dir()).await?, config);
let ep = hearth_mcp::local::LocalEndpoint::new(app, Arc::new(hearth_api::registry()), &config_dir);
ep.sync().await?; // listens on 127.0.0.1:<port> and writes <config_dir>/mcp-endpoint.json
```

AI apps then launch `target/debug/hearth-mcp --household <id>` with `HEARTH_MCP_TOKEN=<stdio token>` and `HEARTH_MCP_ENDPOINT=<config_dir>/mcp-endpoint.json`.

**HTTP.** The suite's `server` mode takes only `--url`: it cannot send an `Authorization` header, and `POST /mcp` answers 401 without one (ADR-109). So the suite ran through a loopback proxy (`127.0.0.1:8766` → `127.0.0.1:8765`, 20 lines of Node) that forwards every request unchanged (method, path, `Host`, `Origin`, body) and adds `Authorization: Bearer <http token>` when the request has none.

### Commands

```sh
npx conformance server --url http://127.0.0.1:8766/mcp --suite all -o <results>
npx conformance server --url http://127.0.0.1:8766/mcp --spec-version 2026-07-28   # "Unknown spec version"
npx conformance server --url http://127.0.0.1:8766/mcp --spec-version draft --suite all  # 0 scenarios

# Inspector, HTTP
npx @modelcontextprotocol/inspector --cli http://127.0.0.1:8765/mcp --transport http \
  --header "Authorization: Bearer <http token>" --method tools/list --strict
#   also: resources/list, resources/templates/list, prompts/list,
#   resources/read --uri hearth://students/<id>/summary,
#   prompts/get --prompt-name plan_week --prompt-args studentId=<id> weekStart=2026-11-16,
#   tools/call --tool-name hearth_list_students, tools/call --tool-name hearth_get_progress --tool-arg studentId=<id>,
#   tools/call --tool-name nope, tools/list with the read-scope token and with an unknown token

# Inspector, stdio
npx @modelcontextprotocol/inspector --cli -e HEARTH_MCP_TOKEN=<stdio token> \
  -e HEARTH_MCP_ENDPOINT=<config_dir>/mcp-endpoint.json --method tools/list --strict \
  -- target/debug/hearth-mcp --household <id>
#   and the same methods as over HTTP
```

`MCP_CATALOG_PATH` pointed into the scratch folder, so the Inspector wrote nothing to the home folder.

## Results: `POST /mcp` (official suite)

Totals: run 1, 7 passed and 24 failed; run 2, 8 passed and 23 failed. Every failure is explained below; one finding led to a fix (see "Gap fixed"). The results were the same before and after the fix, except the extra warning noted under `server-sse-polling`.

| Scenario | Run 1 | Run 2 | Note |
|---|---|---|---|
| server-initialize | pass | pass | Answered `2025-11-25`; capabilities `tools`, `resources`, `prompts`. |
| ping | pass | pass | |
| tools-list | pass | pass | 16 tools. |
| resources-list | pass | pass | 11 resources. |
| prompts-list | pass | pass | 6 prompts. |
| completion-complete | pass | pass | See "Observations". |
| dns-rebinding-protection: `localhost-host-rebinding-rejected` | pass | pass | `Host`/`Origin` `evil.example.com`: 403 from the Origin check. |
| dns-rebinding-protection: `localhost-host-valid-accepted` | **fail** | pass | Run 1: `Origin: http://127.0.0.1:8766` is 403, because an empty `allowed_origins` refuses every Origin. Choice kept (ADR-109). Run 2, with the origin listed: 200. |
| logging-set-level | fail | fail | `-32601`. Hearth does not declare `logging`; method not found is the correct answer for an undeclared capability. Choice kept (AI_INTEGRATION §3.1: 2026-07-28 deprecated Logging; Hearth's record of calls is its own AI log, ADR-112). |
| tools-call-with-logging | fail | fail | Stops at `logging/setLevel` (-32601), as above. |
| resources-subscribe, resources-unsubscribe | fail | fail | `-32601`. `resources` is declared without `subscribe`; the HTTP endpoint is stateless with no GET stream to carry `notifications/resources/updated` (ADR-109). Choice kept. |
| server-sse-polling | warn | warn | "Server did not provide session ID": Hearth serves HTTP statelessly with JSON answers (ADR-109), so the SSE priming and resumption checks don't apply (the suite says so as INFO). After the fix it also warns "does not implement test_reconnection tool (HTTP 400)": that raw request sends `MCP-Protocol-Version: 2025-03-26` after the session negotiated 2025-11-25, which Hearth now refuses as it must. |
| server-sse-multiple-streams | warn | warn | "Server did not provide session ID", as above. |
| tools-call-simple-text, -image, -audio, -embedded-resource, -mixed-content, -error, -with-progress, -sampling, -elicitation | fail | fail | Suite limitation: each calls a tool of the suite's reference "everything" server (`test_simple_text`, …). Hearth answers `-32602 Unknown tool`, the 2025-11-25 code. Hearth never sends sampling or elicitation requests (AI_INTEGRATION §3.1). |
| json-schema-2020-12, elicitation-sep1034-defaults, elicitation-sep1330-enums | fail | fail | Suite limitation: reference-server tools (`json_schema_2020_12_tool`, `test_elicitation_*`). |
| resources-read-text, resources-read-binary, resources-templates-read | fail | fail | Suite limitation: `test://…` resources. Hearth answers `-32002 Resource not found`, the 2025-11-25 code (`-32602` for 2026-07-28 peers, conformance case 8). |
| prompts-get-simple, -with-args, -embedded-resource, -with-image | fail | fail | Suite limitation: reference-server prompts. Hearth answers `-32602 Unknown prompt`. |

**Not covered by the suite.** Version 0.1.16 has no 2026-07-28 or draft server scenarios (`--spec-version 2026-07-28` is "Unknown spec version"; `draft` selects none), so `server/discover`, per-request `_meta` versions and the SEP-2243 headers are covered only by `tests/conformance.rs` (cases 1, 4, 5, 14). Its `auth/*` scenarios test clients, not servers, so they don't apply to hosted sign-in.

## Results: stdio (`hearth-mcp`)

The suite cannot test a stdio server: its `server` mode takes a URL only. So the suite's protocol scenarios that don't depend on the reference server's fixtures were run with the official TypeScript SDK client (1.32.2, `StdioClientTransport` launching `hearth-mcp`), and the same script over HTTP (through the proxy, run 2) for comparison. Every check passed on both transports.

| Check | stdio | HTTP | Note |
|---|---|---|---|
| initialize | pass | pass | `hearth` 0.8.0, capabilities `prompts`, `resources`, `tools`. Protocol 2025-11-25 over HTTP; over stdio the SDK's transport does not expose the negotiated version, so the run did not record it (offline conformance case 2 checks that stdio `initialize` 2025-11-25 is echoed). |
| ping | pass | pass | `{}` |
| tools/list | pass | pass | 16 tools, each with an object `inputSchema`. |
| tools/call `hearth_list_students` | pass | pass | `content` (text) and `structuredContent`, `isError: false`. |
| tools/call unknown tool | pass | pass | -32602 |
| resources/list, resources/templates/list | pass | pass | 11 resources, 4 templates. |
| resources/read | pass | pass | `hearth://students/<id>/summary`, `application/json`. |
| resources/read unknown | pass | pass | -32002 |
| prompts/list, prompts/get unknown | pass | pass | 6 prompts; -32602. |
| logging/setLevel, resources/subscribe | pass | pass | -32601 (not declared), as expected. |
| completion/complete | pass | pass | `{"completion":{"values":[]}}`; see "Observations". |

## Results: MCP Inspector CLI

| Call | stdio | HTTP |
|---|---|---|
| tools/list `--strict` | 16 tools, exit 0, no schema-portability report | the same |
| resources/list, resources/templates/list, prompts/list | 11, 4, 6 | the same |
| resources/read `hearth://students/<id>/summary` | JSON summary | the same |
| prompts/get `plan_week` with `studentId` and `weekStart` | rendered | the same; without `weekStart`: "plan_week needs weekStart" |
| tools/call `hearth_list_students` | result, `isError: false` | the same; `hearth_get_progress` with `studentId` also answered |
| tools/call `nope` | "Tool 'nope' not found on server." (exit 5) | the same |
| tools/list, read-scope connection | — | 9 tools (read tools only) |
| unknown token | `hearth-mcp` exits with "This connection token is unknown, revoked or expired…" on stderr | 401. The Inspector then tries OAuth discovery; `/.well-known/oauth-protected-resource/mcp` is 404 while sign-in is off. With `--stored-auth-only` it reports Hearth's message "This connection was revoked or expired". |

The outputs of tools/list, resources/list, resources/templates/list, prompts/list, the `hearth_list_students` call and the resource read were byte-identical over stdio and HTTP.

## Gap fixed

**An `MCP-Protocol-Version` header naming a version Hearth does not speak was served.** The 2025-11-25 transport spec says a server MUST answer 400 to an unsupported `MCP-Protocol-Version`. rmcp 3.10.0 refuses only versions it has never heard of (`src/transport/streamable_http_server/tower.rs:434-466` checks `ProtocolVersion::KNOWN_VERSIONS`), so a request with `2024-11-05`, `2025-03-26` or `2025-06-18` was answered although Hearth supports only 2025-11-25 and 2026-07-28. Found through the suite's `server-sse-polling` raw request, which sent `2025-03-26` and got 200.

- `crates/hearth-mcp/src/rmcp_adapter.rs`: `header_version_unsupported` (a version rmcp knows that is not in `SUPPORTED`).
- `crates/hearth-mcp/src/http.rs`: after authentication, the guard answers such a header with 400 (`Bad Request: Unsupported MCP-Protocol-Version: <v>`, rmcp's own wording). Only then is the body read (at most 64 KiB) to let `initialize` through, whose header just repeats the version it asks for and which Hearth answers with 2025-11-25 (ADR-103). Requests without the header, or with a supported or unknown version, are untouched (an unknown one is still rmcp's, so case 5's `-32022` is unchanged).
- `crates/hearth-mcp/tests/conformance.rs`: case 15 (the three older versions are 400 and named in the answer; 2025-11-25 is 200; `initialize` with a 2025-06-18 header is answered 2025-11-25; no token is still 401). The bodies are the existing fixtures `tools-list-2025-11-25` and `initialize-2025-06-18`.

After the fix, `ping` with `MCP-Protocol-Version` 2025-03-26 or 2025-06-18 is 400 and with 2025-11-25 is 200 on the running server; `cargo test -p hearth-mcp -p hearth-server` and clippy pass.

## Choices kept

| Behaviour | Why | ADR |
|---|---|---|
| Every `Origin` is refused while `[mcp] allowed_origins` is empty | AI apps send no Origin; a web page must never drive the endpoint | ADR-109 (D14) |
| Any `Host` is served while `[mcp] allowed_hosts` is empty | A household server is reached by its LAN name or address, and a bearer token is required anyway | ADR-109 (D14) |
| No sessions, no GET stream, JSON answers | Stateless Streamable HTTP for 2026-07-28 and 2025-11-25 clients | ADR-109 (D13) |
| No `logging`, no `resources.subscribe`, no sampling or elicitation | Deprecated or unneeded in 2026-07-28; Hearth calls models through its own gateway | ADR-103, AI_INTEGRATION §3.1 |
| `initialize` asking for any version is answered with 2025-11-25 | The newest version with a handshake | ADR-103 |

## Observations (no change)

- `completion/complete` is answered with an empty list although `completions` is not declared: rmcp's default `ServerHandler::complete` (`src/handler/server.rs:463-469`). A client should not call it, and an empty answer gives nothing away.
- A request without `MCP-Protocol-Version` is served. The spec says a server SHOULD then assume 2025-03-26 for backwards compatibility, which Hearth does not speak; refusing it would break clients on their first request, so rmcp's leniency is kept.
- Tools return `structuredContent` and declare no `outputSchema`, which the spec allows; the text content carries the same JSON.

## Still open

These are limits of the suite, not gaps in Hearth; a maintainer reruns the commands above and records the result here.

- Rerun the suite before a release, and once it has 2026-07-28 server scenarios.
- The suite's stdio coverage, if it gains a stdio server mode.
- Hosted sign-in: the suite's `auth/*` scenarios test clients, not servers. Hearth's side (introspection, JWT access tokens checked against the JWK Set, the 403 `insufficient_scope` step-up) is tested offline in `crates/hearth-mcp/tests/oauth.rs` against an in-process authorization server (ADR-110, ADR-163).
