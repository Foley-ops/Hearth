-- Generated from migrations/0003_courses.sql by db::postgres::translate. Do not edit.
CREATE TABLE subject (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  name TEXT NOT NULL, compliance_subjects_json TEXT NOT NULL DEFAULT '[]');
CREATE TABLE course (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  subject_id TEXT REFERENCES subject(id), title TEXT NOT NULL, grade_band TEXT,
  grading_scheme TEXT NOT NULL CHECK (grading_scheme IN ('weighted','points','letter','mastery4','complete')),
  weights_json TEXT NOT NULL DEFAULT '{}', textbook_id TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE enrollment (course_id TEXT NOT NULL REFERENCES course(id), student_id TEXT NOT NULL REFERENCES student(id),
  PRIMARY KEY (course_id, student_id));
CREATE TABLE unit (id TEXT PRIMARY KEY, course_id TEXT NOT NULL REFERENCES course(id), position BIGINT NOT NULL, title TEXT NOT NULL);
CREATE TABLE lesson (id TEXT PRIMARY KEY, unit_id TEXT NOT NULL REFERENCES unit(id), student_id TEXT REFERENCES student(id),
  position BIGINT NOT NULL, title TEXT NOT NULL, objectives TEXT, est_minutes BIGINT,
  status TEXT NOT NULL DEFAULT 'planned' CHECK (status IN ('planned','in_progress','done','skipped')),
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);

