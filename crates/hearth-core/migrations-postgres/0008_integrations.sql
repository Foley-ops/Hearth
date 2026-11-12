-- Generated from migrations/0008_integrations.sql by db::postgres::translate. Do not edit.
CREATE TABLE calendar_link (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  provider TEXT NOT NULL CHECK (provider IN ('ics_out','google','microsoft','caldav')),
  config_json TEXT NOT NULL, secret_token TEXT, sync_token TEXT, last_synced_at TEXT);
CREATE TABLE external_event (id TEXT PRIMARY KEY, calendar_link_id TEXT NOT NULL REFERENCES calendar_link(id) ON DELETE CASCADE,
  external_id TEXT NOT NULL, etag TEXT, title TEXT NOT NULL, start_at TEXT NOT NULL, end_at TEXT NOT NULL,
  student_id TEXT, adopted_block_id TEXT, UNIQUE (calendar_link_id, external_id));
CREATE TABLE resource (id TEXT PRIMARY KEY, pack_id TEXT NOT NULL, name TEXT NOT NULL, url TEXT NOT NULL,
  description TEXT NOT NULL, cost TEXT NOT NULL, grades TEXT, subjects_json TEXT NOT NULL, formats_json TEXT NOT NULL,
  approaches_json TEXT NOT NULL DEFAULT '[]', license TEXT, link_status TEXT NOT NULL DEFAULT 'unchecked',
  link_checked_at TEXT);
CREATE TABLE study (id TEXT PRIMARY KEY, pack_id TEXT NOT NULL, title TEXT NOT NULL, authors TEXT NOT NULL,
  venue TEXT, year BIGINT, evidence_label TEXT NOT NULL, design TEXT, categories_json TEXT NOT NULL,
  summary TEXT NOT NULL, url TEXT, doi TEXT);
CREATE TABLE pack (id TEXT PRIMARY KEY, kind TEXT NOT NULL, version TEXT NOT NULL, title TEXT NOT NULL,
  manifest_json TEXT NOT NULL, enabled BIGINT NOT NULL DEFAULT 1, installed_at TEXT NOT NULL);
