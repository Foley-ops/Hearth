-- Generated from migrations/0033_reading_harder.sql by db::postgres::translate. Do not edit.
-- PROGRESS_ANALYTICS §4 ("Long book"): an adult can mark a book as harder or longer than usual, so
-- taking longer over it is never flagged.
ALTER TABLE reading_entry ADD COLUMN harder BIGINT NOT NULL DEFAULT 0;
