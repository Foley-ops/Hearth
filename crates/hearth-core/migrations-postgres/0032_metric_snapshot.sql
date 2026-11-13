-- Generated from migrations/0032_metric_snapshot.sql by db::postgres::translate. Do not edit.
-- Progress analytics (PROGRESS_ANALYTICS §7): computed metrics cached per student, metric and range.
-- A cache only: everything in it can be computed again from the stored data.
CREATE TABLE metric_snapshot (student_id TEXT NOT NULL REFERENCES student(id), metric_key TEXT NOT NULL,
  range_key TEXT NOT NULL, computed_at TEXT NOT NULL, json TEXT NOT NULL,
  PRIMARY KEY (student_id, metric_key, range_key));
