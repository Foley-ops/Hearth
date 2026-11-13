-- Generated from migrations/0024_drafts.sql by db::postgres::translate. Do not edit.
-- Drafts inbox (AI_INTEGRATION §8, Plugin API v1 §6): every change an AI feature or a plugin
-- proposes waits here for the guardian. `source` says which; `plugin_id` names the plugin.
CREATE TABLE ai_draft (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  feature_key TEXT NOT NULL, target_type TEXT, target_id TEXT, payload_json TEXT NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('pending','accepted','edited','discarded')),
  provider_id TEXT, model TEXT, prompt_version TEXT, input_hash TEXT, created_at TEXT NOT NULL,
  decided_at TEXT, decided_by TEXT,
  source TEXT NOT NULL DEFAULT 'ai' CHECK (source IN ('plugin','ai')), plugin_id TEXT);
CREATE INDEX ai_draft_inbox ON ai_draft(household_id, status, created_at);
