-- PROGRESS_ANALYTICS §4 ("Long book"): an adult can mark a book as harder or longer than usual, so
-- taking longer over it is never flagged.
ALTER TABLE reading_entry ADD COLUMN harder INTEGER NOT NULL DEFAULT 0;
