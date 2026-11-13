-- Generated from migrations/0021_plugin_namespacing.sql by db::postgres::translate. Do not edit.
-- Plugin API v1 §4: everything a pack adds records the pack (source_pack_id) and carries an id
-- prefixed with the plugin id ("org.example.faith/course/catechism-6-12"), so two packs can never
-- overwrite each other or the household's own rows. Existing v0.2–v0.5 pack rows are migrated.

ALTER TABLE course ADD COLUMN source_pack_id TEXT;
ALTER TABLE course ADD COLUMN pack_key TEXT;
ALTER TABLE resource ADD COLUMN source_pack_id TEXT;
ALTER TABLE study ADD COLUMN source_pack_id TEXT;
ALTER TABLE schedule_block ADD COLUMN source_pack_id TEXT;
ALTER TABLE block_category ADD COLUMN source_pack_id TEXT;
ALTER TABLE jurisdiction ADD COLUMN source_pack_id TEXT;


CREATE INDEX course_source_pack ON course(source_pack_id);
CREATE INDEX resource_source_pack ON resource(source_pack_id);
CREATE INDEX study_source_pack ON study(source_pack_id);
CREATE INDEX schedule_block_source_pack ON schedule_block(source_pack_id);
