-- Generated from migrations/0035_ai_gateway.sql by db::postgres::translate. Do not edit.
-- Model gateway tables (AI_INTEGRATION §8). `ai_draft` arrived with the drafts inbox (0024).
-- Providers and models a household configured. API keys are never stored here: `secret_ref`
-- names the key in the OS keychain (desktop) or the server's encrypted secret store.
CREATE TABLE ai_provider (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  kind TEXT NOT NULL CHECK (kind IN ('openai_compat','anthropic')),
  label TEXT NOT NULL, base_url TEXT NOT NULL, is_local BIGINT NOT NULL, secret_ref TEXT, created_at TEXT NOT NULL);
CREATE INDEX ai_provider_by_household ON ai_provider(household_id);
CREATE TABLE ai_model (id TEXT PRIMARY KEY, provider_id TEXT NOT NULL REFERENCES ai_provider(id) ON DELETE CASCADE,
  name TEXT NOT NULL, tier TEXT, caps_json TEXT NOT NULL, probed_at TEXT);
CREATE INDEX ai_model_by_provider ON ai_model(provider_id);
-- Per feature: on or off (off by default), which model, which data class may go to the cloud,
-- and a monthly budget for cloud calls.
CREATE TABLE ai_feature_setting (feature_key TEXT NOT NULL, household_id TEXT NOT NULL REFERENCES household(id),
  enabled BIGINT NOT NULL DEFAULT 0, model_id TEXT, allow_cloud_class TEXT, monthly_budget_cents BIGINT,
  PRIMARY KEY (feature_key, household_id));
-- Student-facing features, per student (off by default).
CREATE TABLE ai_student_setting (student_id TEXT NOT NULL REFERENCES student(id), feature_key TEXT NOT NULL,
  enabled BIGINT NOT NULL DEFAULT 0, daily_minutes BIGINT, PRIMARY KEY (student_id, feature_key));
-- Every model call: who, which feature or connected app, the data class, where it went, and how it ended.
CREATE TABLE ai_call_log (id TEXT PRIMARY KEY, at TEXT NOT NULL, household_id TEXT NOT NULL REFERENCES household(id),
  actor TEXT NOT NULL, feature_key TEXT, mcp_app_id TEXT, data_class TEXT NOT NULL, provider_id TEXT, model TEXT,
  tokens_in BIGINT, tokens_out BIGINT, cost_cents BIGINT, outcome TEXT NOT NULL);
CREATE INDEX ai_call_log_by_household ON ai_call_log(household_id, at);
-- Results by input hash. Scoped to the household (beyond §8), so a hosted server never answers one
-- household with another's output.
CREATE TABLE ai_cache (input_hash TEXT NOT NULL, household_id TEXT NOT NULL REFERENCES household(id),
  feature_key TEXT NOT NULL, output_json TEXT NOT NULL, created_at TEXT NOT NULL,
  PRIMARY KEY (household_id, input_hash));
-- Connected AI apps (MCP, §3.3). Only a hash of the token is kept.
CREATE TABLE mcp_connection (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  app_name TEXT NOT NULL, scope TEXT NOT NULL, token_hash TEXT NOT NULL, created_at TEXT NOT NULL,
  expires_at TEXT NOT NULL, last_used_at TEXT, revoked BIGINT NOT NULL DEFAULT 0);
CREATE UNIQUE INDEX mcp_connection_token ON mcp_connection(token_hash);
-- Student tutor sessions (§5.7): the whole transcript is kept for the guardian.
CREATE TABLE tutor_session (id TEXT PRIMARY KEY, student_id TEXT NOT NULL REFERENCES student(id), assignment_id TEXT,
  feature_key TEXT NOT NULL, started_at TEXT NOT NULL, ended_at TEXT, transcript_json TEXT NOT NULL DEFAULT '[]',
  hints_used BIGINT NOT NULL DEFAULT 0);
CREATE INDEX tutor_session_by_student ON tutor_session(student_id, started_at);
