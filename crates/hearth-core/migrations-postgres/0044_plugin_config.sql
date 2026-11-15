-- Generated from migrations/0044_plugin_config.sql by db::postgres::translate. Do not edit.
-- A plugin's settings, as the guardian saved them in Settings → Plugins (Plugin API v1 §3
-- `config_schema`, ADR-171). Only the values the guardian set are kept; `hearth_init` gets these
-- over the schema's defaults. Exported with the rest of the install record.
ALTER TABLE plugin_install ADD COLUMN config_json TEXT NOT NULL DEFAULT '{}';
