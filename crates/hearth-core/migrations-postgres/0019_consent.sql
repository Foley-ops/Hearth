-- Generated from migrations/0019_consent.sql by db::postgres::translate. Do not edit.
-- Consent records: what a guardian agreed to and when (household creation, each student
-- account, the community code of conduct, plugin capabilities).
CREATE TABLE consent (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  kind TEXT NOT NULL, version TEXT NOT NULL, subject_id TEXT, granted_by TEXT, granted_at TEXT NOT NULL,
  detail_json TEXT NOT NULL DEFAULT '{}');
CREATE INDEX consent_household ON consent(household_id, granted_at);
-- Audit rows carry their household so deleting a household removes its history too.
ALTER TABLE audit_log ADD COLUMN household_id TEXT;
CREATE INDEX audit_log_household ON audit_log(household_id);
