-- Generated from migrations/0009_selfcheck.sql by db::postgres::translate. Do not edit.
-- Self-check grading: the student checks against their own solutions manual before the guardian reviews.
ALTER TABLE submission ADD COLUMN self_check TEXT CHECK (self_check IN ('checking','done'));
ALTER TABLE submission_answer ADD COLUMN fixed BIGINT NOT NULL DEFAULT 0;
