-- Generated from migrations/0012_notes.sql by db::postgres::translate. Do not edit.
-- Quick notes ("Add a note or photo"): a dated note about a student, optionally tied to a subject.
-- Photos attach with owner_type 'note'; starring puts the note or its photo in the portfolio.
CREATE TABLE note (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  student_id TEXT NOT NULL REFERENCES student(id), subject_id TEXT REFERENCES subject(id),
  body TEXT NOT NULL DEFAULT '', on_date TEXT NOT NULL, created_by TEXT, created_at TEXT NOT NULL);
CREATE INDEX note_student ON note(student_id, on_date);
