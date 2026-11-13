-- Plugin API v1 §4: everything a pack adds records the pack (source_pack_id) and carries an id
-- prefixed with the plugin id ("org.example.faith/course/catechism-6-12"), so two packs can never
-- overwrite each other or the household's own rows. Existing v0.2–v0.5 pack rows are migrated.
-- sqlite-only:begin (data migration for existing SQLite households; a new Postgres has none)
PRAGMA defer_foreign_keys = ON;
-- sqlite-only:end

ALTER TABLE course ADD COLUMN source_pack_id TEXT;
ALTER TABLE course ADD COLUMN pack_key TEXT;
ALTER TABLE resource ADD COLUMN source_pack_id TEXT;
ALTER TABLE study ADD COLUMN source_pack_id TEXT;
ALTER TABLE schedule_block ADD COLUMN source_pack_id TEXT;
ALTER TABLE block_category ADD COLUMN source_pack_id TEXT;
ALTER TABLE jurisdiction ADD COLUMN source_pack_id TEXT;

-- sqlite-only:begin
-- Courses a pack created (recorded in its install record as createdCourses).
UPDATE course SET source_pack_id = (
  SELECT p.id FROM pack p, json_each(p.manifest_json, '$.createdCourses') j
  WHERE p.kind = 'content-pack' AND j.value = course.id LIMIT 1)
WHERE source_pack_id IS NULL;
UPDATE course SET pack_key = source_pack_id || '/course/' ||
  lower(trim(replace(replace(replace(replace(title, '(', ''), ')', ''), ',', ''), ' ', '-'), '-'))
WHERE source_pack_id IS NOT NULL AND pack_key IS NULL;

-- Library rows from a content pack had pack_id '<plugin>#resources' / '<plugin>#research' and ids
-- '<pack_id>:<key>'; built-in catalogs (no '#') stay as they are.
UPDATE resource SET source_pack_id = substr(pack_id, 1, instr(pack_id, '#') - 1) WHERE instr(pack_id, '#') > 0;
UPDATE study SET source_pack_id = substr(pack_id, 1, instr(pack_id, '#') - 1) WHERE instr(pack_id, '#') > 0;
UPDATE course_resource SET resource_id = (
  SELECT r.source_pack_id || '/resource/' || substr(r.id, length(r.pack_id) + 2) FROM resource r WHERE r.id = course_resource.resource_id)
WHERE resource_id IN (SELECT id FROM resource WHERE source_pack_id IS NOT NULL);
UPDATE resource SET id = source_pack_id || '/resource/' || substr(id, length(pack_id) + 2)
WHERE source_pack_id IS NOT NULL AND instr(id, '/resource/') = 0;
UPDATE study SET id = source_pack_id || '/study/' || substr(id, length(pack_id) + 2)
WHERE source_pack_id IS NOT NULL AND instr(id, '/study/') = 0;

-- Assignment templates: a pack template could share a built-in key and overwrite it; give pack
-- templates namespaced keys and keep assignments made from them pointing at the same template.
UPDATE assignment SET template_key = (
  SELECT t.source_pack_id || '/template/' || t.key FROM assignment_template t WHERE t.key = assignment.template_key)
WHERE template_key IN (SELECT key FROM assignment_template WHERE source_pack_id IS NOT NULL AND instr(key, '/') = 0);
UPDATE assignment_template SET key = source_pack_id || '/template/' || key
WHERE source_pack_id IS NOT NULL AND instr(key, '/') = 0;

-- Calendar overlay dates were tagged external_event_id 'pack:<plugin>:<uid>'.
UPDATE schedule_block SET
  source_pack_id = substr(external_event_id, 6, instr(substr(external_event_id, 6), ':') - 1),
  external_event_id = substr(external_event_id, 6, instr(substr(external_event_id, 6), ':') - 1)
    || '/overlay/' || substr(substr(external_event_id, 6), instr(substr(external_event_id, 6), ':') + 1)
WHERE external_event_id LIKE 'pack:%:%';

-- sqlite-only:end

CREATE INDEX course_source_pack ON course(source_pack_id);
CREATE INDEX resource_source_pack ON resource(source_pack_id);
CREATE INDEX study_source_pack ON study(source_pack_id);
CREATE INDEX schedule_block_source_pack ON schedule_block(source_pack_id);
