-- Generated from migrations/0010_student_compliance.sql by db::postgres::translate. Do not edit.
-- Compliance facts about a student: were they enrolled in a public school before homeschooling
-- (Texas withdrawal letter), and when did homeschooling start.
ALTER TABLE student ADD COLUMN previously_enrolled BIGINT NOT NULL DEFAULT 0;
ALTER TABLE student ADD COLUMN homeschool_start TEXT;
