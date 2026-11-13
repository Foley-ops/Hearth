-- Generated from migrations/0038_mcp_drafts.sql by db::postgres::translate. Do not edit.
-- Drafts proposed by a connected AI app (AI_INTEGRATION §3.4) name it, so the inbox can say
-- "From <app>". source stays 'ai' (the 0024 CHECK can't be altered in SQLite); feature_key is mcp:<tool>.
ALTER TABLE ai_draft ADD COLUMN mcp_app_id TEXT;
