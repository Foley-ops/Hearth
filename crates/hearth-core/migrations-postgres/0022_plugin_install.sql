-- Generated from migrations/0022_plugin_install.sql by db::postgres::translate. Do not edit.
-- Plugin API v1 §4: one install record per household and plugin (content and code alike), the
-- definitions that have no table of their own (structures, report layouts, AI prompts), and the
-- set of packs whose definitions are visible (installed, enabled, not paused).
CREATE TABLE plugin_install (household_id TEXT NOT NULL REFERENCES household(id), plugin_id TEXT NOT NULL,
  api TEXT NOT NULL, kind TEXT NOT NULL CHECK (kind IN ('content','code')), version TEXT NOT NULL, name TEXT NOT NULL,
  manifest_json TEXT NOT NULL, package_blob TEXT NOT NULL, granted_json TEXT NOT NULL DEFAULT '[]', pending_json TEXT,
  enabled BIGINT NOT NULL DEFAULT 1, paused BIGINT NOT NULL DEFAULT 0, signature_json TEXT NOT NULL DEFAULT '{}',
  installed_at TEXT NOT NULL, updated_at TEXT NOT NULL, PRIMARY KEY (household_id, plugin_id));
CREATE TABLE plugin_definition (id TEXT PRIMARY KEY, plugin_id TEXT NOT NULL, kind TEXT NOT NULL,
  key TEXT NOT NULL, body_json TEXT NOT NULL);
CREATE INDEX plugin_definition_plugin ON plugin_definition(plugin_id, kind);
CREATE VIEW active_plugin AS SELECT DISTINCT plugin_id FROM plugin_install WHERE enabled = 1 AND paused = 0;

