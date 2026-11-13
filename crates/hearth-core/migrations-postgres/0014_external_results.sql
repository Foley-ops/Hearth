-- Generated from migrations/0014_external_results.sql by db::postgres::translate. Do not edit.
-- External assessment results (MAP Growth, i-Ready, CAT, publisher placement tests): one row per test
-- sitting. The score report is an attachment with owner_type 'external_result'.
CREATE TABLE external_result (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  student_id TEXT NOT NULL REFERENCES student(id), test_name TEXT NOT NULL, subject TEXT,
  taken_on TEXT NOT NULL, scale_score DOUBLE PRECISION, percentile BIGINT CHECK (percentile IS NULL OR percentile BETWEEN 1 AND 99),
  notes TEXT NOT NULL DEFAULT '', created_by TEXT, created_at TEXT NOT NULL);
CREATE INDEX external_result_student ON external_result(student_id, taken_on);
