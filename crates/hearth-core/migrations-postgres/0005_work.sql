-- Generated from migrations/0005_work.sql by db::postgres::translate. Do not edit.
CREATE TABLE assignment (id TEXT PRIMARY KEY, course_id TEXT NOT NULL REFERENCES course(id),
  student_id TEXT NOT NULL REFERENCES student(id), lesson_id TEXT REFERENCES lesson(id),
  template_key TEXT, structure_node_id TEXT, title TEXT NOT NULL, steps_json TEXT NOT NULL DEFAULT '[]',
  range_json TEXT, answer_mode TEXT NOT NULL, grading_mode TEXT NOT NULL CHECK (grading_mode IN ('auto','parent','self')),
  category TEXT, points_possible DOUBLE PRECISION, due_date TEXT,
  status TEXT NOT NULL DEFAULT 'todo' CHECK (status IN ('todo','in_progress','submitted','graded','returned')),
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE assignment_item (id TEXT PRIMARY KEY, assignment_id TEXT NOT NULL REFERENCES assignment(id) ON DELETE CASCADE,
  position BIGINT NOT NULL, label TEXT NOT NULL, answer_mode TEXT NOT NULL, points DOUBLE PRECISION);
CREATE TABLE answer_key (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  textbook_id TEXT NOT NULL, problem_label TEXT NOT NULL, answer TEXT NOT NULL,
  require_lowest_terms BIGINT NOT NULL DEFAULT 0, UNIQUE (textbook_id, problem_label));
CREATE TABLE submission (id TEXT PRIMARY KEY, assignment_id TEXT NOT NULL REFERENCES assignment(id),
  student_id TEXT NOT NULL REFERENCES student(id), text_body TEXT, steps_done_json TEXT NOT NULL DEFAULT '[]',
  status TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft','submitted','returned','graded')),
  submitted_at TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE submission_answer (id TEXT PRIMARY KEY, submission_id TEXT NOT NULL REFERENCES submission(id) ON DELETE CASCADE,
  assignment_item_id TEXT NOT NULL REFERENCES assignment_item(id), value TEXT,
  auto_result TEXT NOT NULL DEFAULT 'unchecked' CHECK (auto_result IN ('correct','incorrect','unchecked')));
CREATE TABLE attachment (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  owner_type TEXT NOT NULL, owner_id TEXT NOT NULL, blob_hash TEXT NOT NULL, mime TEXT NOT NULL,
  bytes BIGINT NOT NULL, original_name TEXT, created_at TEXT NOT NULL);
CREATE TABLE grade (id TEXT PRIMARY KEY, assignment_id TEXT NOT NULL REFERENCES assignment(id),
  student_id TEXT NOT NULL REFERENCES student(id), score DOUBLE PRECISION, max_score DOUBLE PRECISION, mastery_level BIGINT,
  complete BIGINT, feedback TEXT, graded_by TEXT, graded_at TEXT, UNIQUE (assignment_id, student_id));
CREATE TABLE comment (id TEXT PRIMARY KEY, target_type TEXT NOT NULL, target_id TEXT NOT NULL,
  anchor_json TEXT, author_id TEXT NOT NULL REFERENCES app_user(id), body TEXT NOT NULL, created_at TEXT NOT NULL);

