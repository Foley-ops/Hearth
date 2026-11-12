-- Generated from migrations/0013_course_resources.sql by db::postgres::translate. Do not edit.
-- "Add to a course" from the library: which resources a course uses.
CREATE TABLE course_resource (course_id TEXT NOT NULL REFERENCES course(id) ON DELETE CASCADE,
  resource_id TEXT NOT NULL REFERENCES resource(id) ON DELETE CASCADE, added_at TEXT NOT NULL,
  PRIMARY KEY (course_id, resource_id));
