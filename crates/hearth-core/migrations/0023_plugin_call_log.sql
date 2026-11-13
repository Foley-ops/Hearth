-- Plugin API v1 §10: every host-function call a code plugin makes (plugin, function, capability,
-- allowed or denied, sizes, time). The guardian can read and export it.
CREATE TABLE plugin_call_log (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  plugin_id TEXT NOT NULL, function TEXT NOT NULL, capability TEXT, allowed INTEGER NOT NULL,
  bytes_in INTEGER NOT NULL, bytes_out INTEGER NOT NULL, at TEXT NOT NULL);
CREATE INDEX plugin_call_log_plugin ON plugin_call_log(household_id, plugin_id, at);
