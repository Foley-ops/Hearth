-- Generated from migrations/0026_plugin_events.sql by db::postgres::translate. Do not edit.
-- Plugin API v1 §7: events for code plugins. An event is stored only when some plugin in the
-- household subscribes; each subscriber gets a delivery, handled in `seq` order per plugin, at
-- least once. `event_failures` counts failed deliveries in a row; 5 pauses the plugin.
CREATE TABLE plugin_event (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  seq BIGINT NOT NULL, event TEXT NOT NULL, payload_json TEXT NOT NULL, at TEXT NOT NULL);
CREATE INDEX plugin_event_seq ON plugin_event(household_id, seq);
CREATE TABLE plugin_delivery (household_id TEXT NOT NULL REFERENCES household(id), plugin_id TEXT NOT NULL,
  event_id TEXT NOT NULL REFERENCES plugin_event(id) ON DELETE CASCADE,
  status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending','delivered')),
  attempts BIGINT NOT NULL DEFAULT 0, last_error TEXT, delivered_at TEXT,
  PRIMARY KEY (household_id, plugin_id, event_id));
CREATE INDEX plugin_delivery_pending ON plugin_delivery(status, household_id, plugin_id);
ALTER TABLE plugin_install ADD COLUMN event_failures BIGINT NOT NULL DEFAULT 0;
