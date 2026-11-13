-- Generated from migrations/0037_ai_call_log_dest.sql by db::postgres::translate. Do not edit.
-- Where an AI call went, kept on the log row itself (AI_INTEGRATION §7): the provider's name and
-- whether it was on this computer, copied when the row is written, so the AI log still shows that
-- data went to a cloud model after the guardian removes that provider.
ALTER TABLE ai_call_log ADD COLUMN provider_label TEXT;
ALTER TABLE ai_call_log ADD COLUMN provider_local BIGINT;
UPDATE ai_call_log SET
  provider_label = (SELECT label FROM ai_provider p WHERE p.id = ai_call_log.provider_id),
  provider_local = (SELECT is_local FROM ai_provider p WHERE p.id = ai_call_log.provider_id)
WHERE provider_id IS NOT NULL;
