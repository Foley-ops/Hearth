-- Generated from migrations/0041_speech.sql by db::postgres::translate. Do not edit.
-- Speech engines on this machine (AI_INTEGRATION §4.3, S346, ADR-146): how much audio a speech-to-text
-- or text-to-speech call carried, for the AI log. Never the audio or the words.
ALTER TABLE ai_call_log ADD COLUMN audio_ms BIGINT;
