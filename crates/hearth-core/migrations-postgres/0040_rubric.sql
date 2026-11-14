-- Generated from migrations/0040_rubric.sql by db::postgres::translate. Do not edit.
-- Reusable rubrics (PROJECT.md: "Rubrics are reusable and attach to assignments"; S330). A rubric's
-- criteria are JSON: [{label, levels: [{label, points, descriptor}]}], best level first, points
-- strictly descending. An assignment points at the one rubric attached to it (or none).
CREATE TABLE rubric (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  title TEXT NOT NULL, criteria_json TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE INDEX rubric_by_household ON rubric(household_id, title);
ALTER TABLE assignment ADD COLUMN rubric_id TEXT REFERENCES rubric(id);
