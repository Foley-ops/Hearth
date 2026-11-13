-- Generated from migrations/0028_assignment_event.sql by db::postgres::translate. Do not edit.
-- Progress analytics (PROGRESS_ANALYTICS §2): an assignment's lifecycle for each student.
-- `opened` (the student opened it; at most once a day), `started` (first input; once),
-- `submitted`, `graded` and `returned` (each time).
CREATE TABLE assignment_event (id TEXT PRIMARY KEY, assignment_id TEXT NOT NULL REFERENCES assignment(id) ON DELETE CASCADE,
  student_id TEXT NOT NULL REFERENCES student(id),
  kind TEXT NOT NULL CHECK (kind IN ('opened','started','submitted','graded','returned')), at TEXT NOT NULL);
CREATE INDEX assignment_event_by_student ON assignment_event(student_id, at);
CREATE INDEX assignment_event_by_assignment ON assignment_event(assignment_id, kind, at);
