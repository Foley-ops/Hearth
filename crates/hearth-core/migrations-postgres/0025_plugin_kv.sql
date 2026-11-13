-- Generated from migrations/0025_plugin_kv.sql by db::postgres::translate. Do not edit.
-- Plugin API v1 §6: plugin-private key/value storage (`storage` capability), at most 10 MB per
-- plugin per household. Kept while a plugin is off; removed when it is uninstalled.
CREATE TABLE plugin_kv (household_id TEXT NOT NULL REFERENCES household(id), plugin_id TEXT NOT NULL,
  key TEXT NOT NULL, value_json TEXT NOT NULL, size BIGINT NOT NULL, updated_at TEXT NOT NULL,
  PRIMARY KEY (household_id, plugin_id, key));
