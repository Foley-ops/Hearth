-- Adaptive attempts keep their running ability estimate ({theta, se, items}).
ALTER TABLE assessment_attempt ADD COLUMN ability_json TEXT;
