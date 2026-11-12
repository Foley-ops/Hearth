-- Generated from migrations/0011_jurisdiction_summary.sql by db::postgres::translate. Do not edit.
-- A pack's one-line summary and its sources, shown in the compliance banner.
ALTER TABLE jurisdiction ADD COLUMN summary TEXT;
ALTER TABLE jurisdiction ADD COLUMN sources_json TEXT NOT NULL DEFAULT '[]';
