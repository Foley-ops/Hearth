-- Generated from migrations/0049_college_target.sql by db::postgres::translate. Do not edit.
-- College targets (COLLEGE_PREP §4, §6; R30, R31). Every target and requirement row is the
-- household's own entry, with where they found it and when they checked it: Hearth ships none.
-- A link says a course, a transcript line or an external result counts toward a requirement row.
CREATE TABLE college_target (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  student_id TEXT NOT NULL REFERENCES student(id), name TEXT NOT NULL, entry_term TEXT NOT NULL DEFAULT '',
  source_url TEXT NOT NULL CHECK (length(source_url) > 0), checked_on TEXT NOT NULL,
  cds_year TEXT NOT NULL DEFAULT '', notes TEXT NOT NULL DEFAULT '', position BIGINT NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE INDEX college_target_student ON college_target(student_id, position);
CREATE TABLE college_requirement (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  target_id TEXT NOT NULL REFERENCES college_target(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK (kind IN ('area','total','course','test','document')),
  area TEXT CHECK (area IS NULL OR area IN
    ('english','mathematics','science','social_studies','world_language','computer_science','arts','pe_health','electives','other')),
  lab BIGINT NOT NULL DEFAULT 0 CHECK (lab IN (0,1)), label TEXT NOT NULL DEFAULT '',
  required_units DOUBLE PRECISION CHECK (required_units IS NULL OR (required_units >= 0 AND required_units <= 40)),
  recommended_units DOUBLE PRECISION CHECK (recommended_units IS NULL OR (recommended_units >= 0 AND recommended_units <= 40)),
  policy TEXT CHECK (policy IS NULL OR policy IN ('required','recommended','optional','not_considered')),
  ready BIGINT NOT NULL DEFAULT 0 CHECK (ready IN (0,1)), note TEXT NOT NULL DEFAULT '',
  source_url TEXT, checked_on TEXT, position BIGINT NOT NULL DEFAULT 0,
  CHECK (kind <> 'area' OR area IS NOT NULL),
  -- Units are 0–40 on the Total academic units row and 0–8 on every other row (ADR-191).
  CHECK (kind = 'total' OR ((required_units IS NULL OR required_units <= 8)
                            AND (recommended_units IS NULL OR recommended_units <= 8))));
CREATE TABLE college_link (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  requirement_id TEXT NOT NULL REFERENCES college_requirement(id) ON DELETE CASCADE,
  course_id TEXT REFERENCES course(id) ON DELETE CASCADE,
  transcript_entry_id TEXT REFERENCES transcript_entry(id) ON DELETE CASCADE,
  external_result_id TEXT REFERENCES external_result(id) ON DELETE CASCADE,
  CHECK ((CASE WHEN course_id IS NULL THEN 0 ELSE 1 END)
       + (CASE WHEN transcript_entry_id IS NULL THEN 0 ELSE 1 END)
       + (CASE WHEN external_result_id IS NULL THEN 0 ELSE 1 END) = 1));
-- NULLs are distinct in a UNIQUE constraint on both SQLite and PostgreSQL, so uniqueness is one
-- partial index per kind of link. college::link inserts with ON CONFLICT DO NOTHING.
CREATE UNIQUE INDEX college_link_course ON college_link(requirement_id, course_id) WHERE course_id IS NOT NULL;
CREATE UNIQUE INDEX college_link_line ON college_link(requirement_id, transcript_entry_id) WHERE transcript_entry_id IS NOT NULL;
CREATE UNIQUE INDEX college_link_result ON college_link(requirement_id, external_result_id) WHERE external_result_id IS NOT NULL;
