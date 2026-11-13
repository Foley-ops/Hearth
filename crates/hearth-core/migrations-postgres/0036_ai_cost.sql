-- Generated from migrations/0036_ai_cost.sql by db::postgres::translate. Do not edit.
-- AI cost and budgets (AI_INTEGRATION §4.4 "Cloud cost control"). Prices are what the guardian
-- enters for a cloud model, in cents per million tokens; Hearth ships no price list. A provider may
-- have a monthly budget (a feature's is in ai_feature_setting). cost_microcents is the exact cost of
-- a call (tokens × cents per million), holding the estimate while the call runs.
ALTER TABLE ai_provider ADD COLUMN monthly_budget_cents BIGINT;
ALTER TABLE ai_model ADD COLUMN price_in_cents_per_mtok BIGINT;
ALTER TABLE ai_model ADD COLUMN price_out_cents_per_mtok BIGINT;
ALTER TABLE ai_call_log ADD COLUMN cost_microcents BIGINT;
CREATE INDEX ai_cache_by_household ON ai_cache(household_id, created_at);
