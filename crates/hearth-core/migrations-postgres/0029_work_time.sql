-- Generated from migrations/0029_work_time.sql by db::postgres::translate. Do not edit.
-- Progress analytics (PROGRESS_ANALYTICS §2): about how long a student actively worked on an
-- assignment each day, from the portal's heartbeat. It is an estimate; the UI says "about".
CREATE TABLE work_time (assignment_id TEXT NOT NULL REFERENCES assignment(id) ON DELETE CASCADE,
  student_id TEXT NOT NULL REFERENCES student(id), on_date TEXT NOT NULL,
  active_seconds BIGINT NOT NULL DEFAULT 0, last_beat_at TEXT,
  PRIMARY KEY (assignment_id, student_id, on_date));
