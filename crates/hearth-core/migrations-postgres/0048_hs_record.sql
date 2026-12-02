-- Generated from migrations/0048_hs_record.sql by db::postgres::translate. Do not edit.
-- The high-school record (COLLEGE_PREP §3, §6; R29, R31, R33). Every value here is the guardian's
-- entry: Hearth never infers a level, an area, "counts for high school" or a credit. Existing
-- transcript lines stay completed and don't count for high school until the guardian ticks them.
ALTER TABLE course ADD COLUMN college_prep BIGINT NOT NULL DEFAULT 0 CHECK (college_prep IN (0,1));
ALTER TABLE course ADD COLUMN level TEXT CHECK (level IS NULL OR level IN ('standard','honors','ap','ib','college','other'));
ALTER TABLE course ADD COLUMN description TEXT NOT NULL DEFAULT '';
ALTER TABLE course ADD COLUMN syllabus TEXT NOT NULL DEFAULT '';
ALTER TABLE course ADD COLUMN materials TEXT NOT NULL DEFAULT '';
ALTER TABLE transcript_entry ADD COLUMN area TEXT CHECK (area IS NULL OR area IN
  ('english','mathematics','science','social_studies','world_language','computer_science','arts','pe_health','electives','other'));
ALTER TABLE transcript_entry ADD COLUMN level TEXT CHECK (level IS NULL OR level IN ('standard','honors','ap','ib','college','other'));
ALTER TABLE transcript_entry ADD COLUMN where_taken TEXT CHECK (where_taken IS NULL OR where_taken IN ('home','coop','online','dual_enrollment','other'));
ALTER TABLE transcript_entry ADD COLUMN provider TEXT NOT NULL DEFAULT '';
ALTER TABLE transcript_entry ADD COLUMN counts_for_hs BIGINT NOT NULL DEFAULT 0 CHECK (counts_for_hs IN (0,1));
ALTER TABLE transcript_entry ADD COLUMN completed BIGINT NOT NULL DEFAULT 1 CHECK (completed IN (0,1));
ALTER TABLE transcript_entry ADD COLUMN college_prep BIGINT NOT NULL DEFAULT 0 CHECK (college_prep IN (0,1));
ALTER TABLE transcript_entry ADD COLUMN is_lab BIGINT NOT NULL DEFAULT 0 CHECK (is_lab IN (0,1));
ALTER TABLE transcript_entry ADD COLUMN description TEXT NOT NULL DEFAULT '';
ALTER TABLE transcript_entry ADD COLUMN syllabus TEXT NOT NULL DEFAULT '';
ALTER TABLE transcript_entry ADD COLUMN materials TEXT NOT NULL DEFAULT '';
CREATE TABLE transcript_meta (student_id TEXT PRIMARY KEY REFERENCES student(id),
  household_id TEXT NOT NULL REFERENCES household(id), gpa TEXT NOT NULL DEFAULT '',
  gpa_scale TEXT NOT NULL DEFAULT '', grading_scale TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL);
