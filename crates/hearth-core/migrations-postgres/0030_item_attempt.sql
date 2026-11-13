-- Generated from migrations/0030_item_attempt.sql by db::postgres::translate. Do not edit.
-- Progress analytics (PROGRESS_ANALYTICS §2): each auto-checked attempt at a problem. Attempt 1
-- is first-try correctness. `assisted` is set when the hint tutor was used on the item (Phase 25).
CREATE TABLE item_attempt (id TEXT PRIMARY KEY,
  assignment_item_id TEXT NOT NULL REFERENCES assignment_item(id) ON DELETE CASCADE,
  student_id TEXT NOT NULL REFERENCES student(id), attempt_no BIGINT NOT NULL,
  result TEXT NOT NULL CHECK (result IN ('correct','incorrect','unchecked')),
  assisted BIGINT NOT NULL DEFAULT 0, at TEXT NOT NULL,
  UNIQUE (assignment_item_id, student_id, attempt_no));
CREATE INDEX item_attempt_by_student ON item_attempt(student_id, at);
