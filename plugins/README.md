# Code plugins

Code plugins are WebAssembly modules that Hearth runs with [Extism](https://extism.org). They have
no filesystem, no WASI and no network of their own; everything goes through Hearth's host
functions, each checked against the capabilities the guardian approved at install.

## Host functions (namespace `extism:host/user`)

| Function | Capability | Returns |
|---|---|---|
| `hearth_read(entity)` | `read:<entity>` (students, reading, courses, assignments) | JSON array |
| `hearth_write(entity, json)` | none grantable | always refused: plugins propose changes as drafts (Plugin API v1, `docs/addendum/PLUGIN_API.md` §6) |
| `hearth_http_get(url)` | `net:<domain>` (https only) | `{ "status", "body" }` |

A plugin that adds reports asks for `report` and exports `report(input) -> { title, columns, rows }`;
`input` is `{ "report": "<id>", "today": "YYYY-MM-DD" }`.

## Package

An `.hplugin` is a zip with `manifest.json` and the module:

```json
{ "id": "org.example.name", "version": "1.0.0", "kind": "code-plugin", "title": "…",
  "description": "…", "wasm": "plugin.wasm", "capabilities": ["report", "read:reading"],
  "reports": [{ "id": "weekly", "title": "…" }], "license": "CC0-1.0" }
```

## Building the plugins in this folder

They are outside the Cargo workspace and build for `wasm32-unknown-unknown`:

```
rustup target add wasm32-unknown-unknown
cd plugins/probe && cargo build --release --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/hearth_plugin_probe.wasm ../../fixtures/plugins/probe.wasm
```

The built modules are committed so the test suite does not need the wasm target.
