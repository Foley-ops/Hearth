-- Generated from migrations/0001_core.sql by db::postgres::translate. Do not edit.
CREATE TABLE household (
  id TEXT PRIMARY KEY, name TEXT NOT NULL, jurisdiction_id TEXT NOT NULL,
  timezone TEXT NOT NULL, day_start TEXT NOT NULL DEFAULT '08:00', day_end TEXT NOT NULL DEFAULT '15:00',
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE setting (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE audit_log (id TEXT PRIMARY KEY, at TEXT NOT NULL, user_id TEXT, action TEXT NOT NULL,
  target TEXT, detail_json TEXT);

