-- Generated from migrations/0031_structure_block_events.sql by db::postgres::translate. Do not edit.
-- Progress analytics (PROGRESS_ANALYTICS §2): when textbook sections change status (`kind` is the
-- new status: in_progress, done, or todo when reopened) and when schedule occurrences do.
CREATE TABLE structure_event (id TEXT PRIMARY KEY, node_id TEXT NOT NULL REFERENCES structure_node(id) ON DELETE CASCADE,
  student_id TEXT NOT NULL REFERENCES student(id),
  kind TEXT NOT NULL CHECK (kind IN ('todo','in_progress','done')), at TEXT NOT NULL);
CREATE INDEX structure_event_by_student ON structure_event(student_id, at);
CREATE TABLE block_status_event (id TEXT PRIMARY KEY, block_id TEXT NOT NULL REFERENCES schedule_block(id) ON DELETE CASCADE,
  occurrence_start TEXT NOT NULL, status TEXT NOT NULL CHECK (status IN ('planned','now','done','skipped')), at TEXT NOT NULL);
CREATE INDEX block_status_event_by_block ON block_status_event(block_id, at);
