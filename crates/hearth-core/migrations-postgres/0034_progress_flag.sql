-- Generated from migrations/0034_progress_flag.sql by db::postgres::translate. Do not edit.
-- Early-warning flags (PROGRESS_ANALYTICS §4): what each rule found, with its numbers and
-- thresholds (flag_json), and where the guardian left it (active, snoozed, dismissed, resolved).
CREATE TABLE progress_flag (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  student_id TEXT NOT NULL REFERENCES student(id), rule TEXT NOT NULL, fingerprint TEXT NOT NULL,
  flag_json TEXT NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('active','snoozed','dismissed','resolved')),
  raised_at TEXT NOT NULL, updated_at TEXT NOT NULL, snoozed_until TEXT, dismissed_by TEXT);
CREATE INDEX progress_flag_by_student ON progress_flag(household_id, student_id, status);
