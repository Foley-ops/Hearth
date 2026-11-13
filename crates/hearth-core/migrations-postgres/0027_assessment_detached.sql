-- Generated from migrations/0027_assessment_detached.sql by db::postgres::translate. Do not edit.
-- An assessment a pack's uninstall kept (because it was taken) remembers which pack it came from,
-- so reinstalling that pack can take it back while no other pack can (Plugin API v1 §4).
ALTER TABLE assessment ADD COLUMN detached_from TEXT;
