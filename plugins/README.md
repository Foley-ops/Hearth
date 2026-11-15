# Plugins

Hearth plugins follow Plugin API v1 (`docs/addendum/PLUGIN_API.md`). A plugin is a signed `.hpack`
zip: a `manifest.json`, optional `content/` files (courses, templates, resources, calendar overlays,
structures, report layouts, AI prompts) and, for code plugins, a WebAssembly module run by the
Extism host in `hearth-core::plugins::host`. Code plugins have no files, sockets, environment or
WASI; everything goes through Hearth's host functions (`hearth_query`, `hearth_draft`,
`hearth_kv_*`, `hearth_http`, `hearth_ai_complete`, `hearth_log`, `hearth_now`), each checked
against what the guardian granted on the install screen and written to the call log. Plugins never
write directly: every change they propose is a draft the guardian accepts.

## In this folder

| Folder | What it is |
|---|---|
| `reading-report/` | `org.hearth.example.reading-report`: weekly reading minutes per student as a Progress report, with a CSV export. Built into `packs/plugins/reading-report.hpack`. |
| `spaced-review/` | `org.hearth.example.spaced-review`: when a textbook section is marked done, drafts two short review assignments 3 and 10 days later. Built into `packs/plugins/spaced-review.hpack`. |
| `probe-v1/` | Test plugin for the host: every export and host function, driven by its input, plus misbehaviour (endless loop, oversized output, memory hog). Built into `fixtures/plugins/probe-v1.wasm`. |

The content example `org.hearth.example.faith` lives in `fixtures/packs/example-faith/`.

## Building

The plugins are outside the Cargo workspace (the root excludes `plugins/`) and build for
`wasm32-unknown-unknown` with the repository's pinned toolchain:

```
rustup target add wasm32-unknown-unknown
cd plugins/reading-report && cargo build --release --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/hearth_plugin_reading_report.wasm ../../fixtures/plugins/reading-report.wasm
```

The built modules are committed so the test suite does not need the wasm target. The bundled
`.hpack` files are signed with the Hearth maintainers' key; maintainers rebuild them with
`UPDATE_PACK_FIXTURES=1 cargo test -p hearth-core example_` (needs `packs/keys/maintainers-dev.sk`).

To start your own plugin, use the developer kit: `hearth-cli plugin new|validate|test|pack|sign`
(see `docs/PLUGIN_DEVELOPERS.md`).

## License

Everything in this folder is MIT (`LICENSE`), and so are the example content pack
`fixtures/packs/example-faith/` and the starters that `hearth-cli plugin new --kind content|code`
writes: copy from them into a plugin under any license, keeping
the MIT notice with what you copy. Hearth itself is AGPL-3.0-or-later (`../LICENSE`).
