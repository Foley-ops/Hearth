-- Generated from migrations/0017_code_plugins.sql by db::postgres::translate. Do not edit.
-- Code plugins (WASM, run by Extism). `granted_json` is the list of capabilities the guardian
-- approved at install; a host function checks it on every call.
CREATE TABLE code_plugin (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  version TEXT NOT NULL, title TEXT NOT NULL, manifest_json TEXT NOT NULL, wasm_blob TEXT NOT NULL,
  granted_json TEXT NOT NULL DEFAULT '[]', enabled BIGINT NOT NULL DEFAULT 1, installed_at TEXT NOT NULL);
