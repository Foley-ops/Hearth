-- Generated from migrations/0015_assessments.sql by db::postgres::translate. Do not edit.
-- Assessment engine, phase B (PROJECT §8.6): installed packs, their items, attempts and responses.
-- The whole resolved pack is kept as JSON; assessment_item indexes its items for reports.
CREATE TABLE assessment (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  pack_id TEXT NOT NULL, version TEXT NOT NULL, title TEXT NOT NULL, subject TEXT NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('published','demo','draft')), pack_json TEXT NOT NULL,
  source_pack_id TEXT, installed_at TEXT NOT NULL, UNIQUE (household_id, pack_id));
CREATE TABLE assessment_item (assessment_id TEXT NOT NULL REFERENCES assessment(id) ON DELETE CASCADE,
  section_id TEXT NOT NULL, item_id TEXT NOT NULL, position BIGINT NOT NULL, kind TEXT NOT NULL,
  points BIGINT NOT NULL, skills_json TEXT NOT NULL, PRIMARY KEY (assessment_id, item_id));
CREATE TABLE assessment_attempt (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  assessment_id TEXT NOT NULL REFERENCES assessment(id) ON DELETE CASCADE,
  student_id TEXT NOT NULL REFERENCES student(id),
  status TEXT NOT NULL CHECK (status IN ('in_progress','awaiting_scoring','complete')),
  current_section TEXT, path_json TEXT NOT NULL DEFAULT '[]', assigned_by TEXT,
  started_at TEXT NOT NULL, finished_at TEXT);
CREATE INDEX assessment_attempt_student ON assessment_attempt(student_id, started_at);
CREATE TABLE assessment_response (id TEXT PRIMARY KEY,
  attempt_id TEXT NOT NULL REFERENCES assessment_attempt(id) ON DELETE CASCADE,
  section_id TEXT NOT NULL, item_id TEXT NOT NULL, response_json TEXT NOT NULL, points DOUBLE PRECISION,
  correct BIGINT, scored_by TEXT, created_at TEXT NOT NULL, scored_at TEXT, UNIQUE (attempt_id, item_id));
