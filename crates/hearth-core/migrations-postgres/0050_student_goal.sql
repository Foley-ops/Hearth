-- Generated from migrations/0050_student_goal.sql by db::postgres::translate. Do not edit.
-- A child's own goals (COLLEGE_PREP §5, §6; R32): hoped-for colleges and plans after school, in
-- the child's own words. Only the child writes her row; the guardian reads it; nothing else in
-- Hearth reads it. One row per student, created when she first saves.
CREATE TABLE student_goal (student_id TEXT PRIMARY KEY REFERENCES student(id),
  household_id TEXT NOT NULL REFERENCES household(id), colleges TEXT NOT NULL DEFAULT '',
  after_school TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL);
