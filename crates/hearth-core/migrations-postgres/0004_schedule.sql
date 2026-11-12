-- Generated from migrations/0004_schedule.sql by db::postgres::translate. Do not edit.
CREATE TABLE block_category (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  key TEXT NOT NULL, label TEXT NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN ('academic','together','life','physical','meal','outdoor','enrichment','coop','appointment')),
  student_id TEXT REFERENCES student(id), color_bg TEXT NOT NULL, color_fg TEXT NOT NULL,
  compliance_subjects_json TEXT NOT NULL DEFAULT '[]', UNIQUE (household_id, key));
CREATE TABLE schedule_block (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  title TEXT NOT NULL, category_id TEXT NOT NULL REFERENCES block_category(id),
  start_at TEXT NOT NULL, duration_min BIGINT NOT NULL CHECK (duration_min > 0),
  rrule TEXT, timezone TEXT NOT NULL, lesson_id TEXT REFERENCES lesson(id), assignment_id TEXT,
  pinned BIGINT NOT NULL DEFAULT 0,
  status TEXT NOT NULL DEFAULT 'planned' CHECK (status IN ('planned','now','done','skipped')),
  notes TEXT, source TEXT NOT NULL DEFAULT 'local' CHECK (source IN ('local','external','program')),
  external_event_id TEXT, rhythm_apply_key TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE block_lane (block_id TEXT NOT NULL REFERENCES schedule_block(id) ON DELETE CASCADE,
  student_id TEXT REFERENCES student(id));           -- NULL student_id = household (together) lane
CREATE UNIQUE INDEX block_lane_uq ON block_lane(block_id, COALESCE(student_id, ''));
CREATE TABLE block_exception (id TEXT PRIMARY KEY, block_id TEXT NOT NULL REFERENCES schedule_block(id) ON DELETE CASCADE,
  occurrence_start TEXT NOT NULL, kind TEXT NOT NULL CHECK (kind IN ('moved','cancelled','status')),
  new_start_at TEXT, new_duration_min BIGINT, status TEXT, UNIQUE (block_id, occurrence_start, kind));
CREATE TABLE rhythm (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id), name TEXT NOT NULL);
CREATE TABLE rhythm_block (id TEXT PRIMARY KEY, rhythm_id TEXT NOT NULL REFERENCES rhythm(id) ON DELETE CASCADE,
  title TEXT NOT NULL, category_id TEXT NOT NULL REFERENCES block_category(id),
  start_time TEXT NOT NULL, duration_min BIGINT NOT NULL, lanes_json TEXT NOT NULL);

