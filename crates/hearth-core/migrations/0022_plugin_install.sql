-- Plugin API v1 §4: one install record per household and plugin (content and code alike), the
-- definitions that have no table of their own (structures, report layouts, AI prompts), and the
-- set of packs whose definitions are visible (installed, enabled, not paused).
CREATE TABLE plugin_install (household_id TEXT NOT NULL REFERENCES household(id), plugin_id TEXT NOT NULL,
  api TEXT NOT NULL, kind TEXT NOT NULL CHECK (kind IN ('content','code')), version TEXT NOT NULL, name TEXT NOT NULL,
  manifest_json TEXT NOT NULL, package_blob TEXT NOT NULL, granted_json TEXT NOT NULL DEFAULT '[]', pending_json TEXT,
  enabled INTEGER NOT NULL DEFAULT 1, paused INTEGER NOT NULL DEFAULT 0, signature_json TEXT NOT NULL DEFAULT '{}',
  installed_at TEXT NOT NULL, updated_at TEXT NOT NULL, PRIMARY KEY (household_id, plugin_id));
CREATE TABLE plugin_definition (id TEXT PRIMARY KEY, plugin_id TEXT NOT NULL, kind TEXT NOT NULL,
  key TEXT NOT NULL, body_json TEXT NOT NULL);
CREATE INDEX plugin_definition_plugin ON plugin_definition(plugin_id, kind);
CREATE VIEW active_plugin AS SELECT DISTINCT plugin_id FROM plugin_install WHERE enabled = 1 AND paused = 0;

-- sqlite-only:begin
-- v0.2–v0.5 content packs move from the global `pack` table to an install record for each
-- household (a desktop Hearth has one). Their dates become overlay blocks, not program dates.
INSERT INTO plugin_install (household_id, plugin_id, api, kind, version, name, manifest_json, package_blob,
  granted_json, pending_json, enabled, paused, signature_json, installed_at, updated_at)
SELECT h.id, p.id, '0', 'content', p.version, p.title,
  COALESCE(json_extract(p.manifest_json, '$.manifest'), '{}'), COALESCE(json_extract(p.manifest_json, '$.blob'), ''),
  '[]', NULL, p.enabled, 0, '{"status":"unsigned"}', p.installed_at, p.installed_at
FROM pack p CROSS JOIN household h WHERE p.kind = 'content-pack';
DELETE FROM pack WHERE kind = 'content-pack';
UPDATE schedule_block SET source = 'local' WHERE source_pack_id IS NOT NULL AND source = 'program';
-- sqlite-only:end
