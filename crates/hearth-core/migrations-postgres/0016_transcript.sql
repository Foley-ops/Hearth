-- Generated from migrations/0016_transcript.sql by db::postgres::translate. Do not edit.
-- Transcript lines: one course a student finished in a school year, with the final grade and
-- credits the guardian awards. Filled from the gradebook, then edited by hand.
CREATE TABLE transcript_entry (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  student_id TEXT NOT NULL REFERENCES student(id), course_id TEXT REFERENCES course(id),
  school_year TEXT NOT NULL, grade_label TEXT, title TEXT NOT NULL, final_grade TEXT NOT NULL DEFAULT '',
  credits DOUBLE PRECISION NOT NULL DEFAULT 0 CHECK (credits >= 0), notes TEXT NOT NULL DEFAULT '',
  created_at TEXT NOT NULL, UNIQUE (student_id, course_id, school_year));
CREATE INDEX transcript_entry_student ON transcript_entry(student_id, school_year);
