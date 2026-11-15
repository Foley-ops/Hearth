-- Each household keeps its own content-pack catalog and its own calendar accounts (ADR-177), so a
-- hosted Hearth can let households install packs and connect calendars.
--
-- Catalog rows a pack writes carry the household that installed it. Built-in rows keep
-- household_id NULL: every household shares them, and no household can change them. A household
-- reads the shared rows and its own, and a pack's rows only while it has that pack enabled and not
-- paused.
ALTER TABLE assignment_template ADD COLUMN household_id TEXT REFERENCES household(id);
ALTER TABLE resource ADD COLUMN household_id TEXT REFERENCES household(id);
ALTER TABLE study ADD COLUMN household_id TEXT REFERENCES household(id);
ALTER TABLE pack ADD COLUMN household_id TEXT REFERENCES household(id);
ALTER TABLE plugin_definition ADD COLUMN household_id TEXT REFERENCES household(id);
CREATE INDEX assignment_template_household ON assignment_template(household_id, source_pack_id);
CREATE INDEX resource_household ON resource(household_id, source_pack_id);
CREATE INDEX study_household ON study(household_id, source_pack_id);
CREATE INDEX pack_household ON pack(household_id);
CREATE INDEX plugin_definition_household ON plugin_definition(household_id, plugin_id);

-- Which ids an install's rows have. 0: plain '<plugin>/<kind>/<key>', as every install before this
-- migration (a desktop's, or a database moved to a hosted server later). 1: '…@<household id>',
-- for an install made fresh on a hosted Hearth. Updates and re-enables keep the install's scheme,
-- so turning on [server] hosted never duplicates a household's rows or deletes its course links.
ALTER TABLE plugin_install ADD COLUMN qualified_ids INTEGER NOT NULL DEFAULT 0;

-- active_install lists, for each household, the packs it shows (installed, enabled, not paused).
-- It replaces active_plugin, which combined every household's switches: there, one household's
-- enabled copy of a pack made another household's disabled copy show again.
DROP VIEW active_plugin;
CREATE VIEW active_install AS SELECT household_id, plugin_id FROM plugin_install WHERE enabled = 1 AND paused = 0;

-- A household's connected calendar accounts. Tokens and app passwords are kept in the secret store
-- (the OS keychain, or the encrypted secrets file on a server), never in the database.
CREATE TABLE calendar_account (household_id TEXT NOT NULL REFERENCES household(id),
  provider TEXT NOT NULL CHECK (provider IN ('google','microsoft','caldav')), caldav_url TEXT, caldav_user TEXT,
  expires_at INTEGER, connected_at TEXT NOT NULL, PRIMARY KEY (household_id, provider));

-- sqlite-only:begin
-- A row from a pack installed before this migration goes to the household that has the pack, when
-- exactly one household has it (on a desktop Hearth, its one household). Any other row stays NULL.
-- It is still shown only to a household that has the pack enabled.
UPDATE assignment_template SET household_id =
  (SELECT MIN(i.household_id) FROM plugin_install i WHERE i.plugin_id = assignment_template.source_pack_id)
  WHERE source_pack_id IS NOT NULL
    AND (SELECT COUNT(*) FROM plugin_install i WHERE i.plugin_id = assignment_template.source_pack_id) = 1;
UPDATE resource SET household_id =
  (SELECT MIN(i.household_id) FROM plugin_install i WHERE i.plugin_id = resource.source_pack_id)
  WHERE source_pack_id IS NOT NULL
    AND (SELECT COUNT(*) FROM plugin_install i WHERE i.plugin_id = resource.source_pack_id) = 1;
UPDATE study SET household_id =
  (SELECT MIN(i.household_id) FROM plugin_install i WHERE i.plugin_id = study.source_pack_id)
  WHERE source_pack_id IS NOT NULL
    AND (SELECT COUNT(*) FROM plugin_install i WHERE i.plugin_id = study.source_pack_id) = 1;
UPDATE plugin_definition SET household_id =
  (SELECT MIN(i.household_id) FROM plugin_install i WHERE i.plugin_id = plugin_definition.plugin_id)
  WHERE (SELECT COUNT(*) FROM plugin_install i WHERE i.plugin_id = plugin_definition.plugin_id) = 1;
-- A plugin's sub-packs are '<plugin id>#resources' and '<plugin id>#research'.
UPDATE pack SET household_id =
  (SELECT MIN(i.household_id) FROM plugin_install i WHERE i.plugin_id = substr(pack.id, 1, instr(pack.id, '#') - 1))
  WHERE instr(id, '#') > 0
    AND (SELECT COUNT(*) FROM plugin_install i WHERE i.plugin_id = substr(pack.id, 1, instr(pack.id, '#') - 1)) = 1;
-- sqlite-only:end
