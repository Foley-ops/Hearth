-- Generated from migrations/0047_subject_area.sql by db::postgres::translate. Do not edit.
-- A subject's area (COLLEGE_PREP §2.1, R28): one label from the fixed vocabulary in
-- courses/areas.rs, set by the guardian in Settings → Courses. Hearth never guesses an area, so every
-- existing subject starts with none.
ALTER TABLE subject ADD COLUMN area TEXT CHECK (area IS NULL OR area IN
  ('english','mathematics','science','social_studies','world_language','computer_science','arts','pe_health','electives','other'));
