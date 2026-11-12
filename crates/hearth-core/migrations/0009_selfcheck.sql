-- Self-check grading: the student checks against their own solutions manual before the guardian reviews.
ALTER TABLE submission ADD COLUMN self_check TEXT CHECK (self_check IN ('checking','done'));
ALTER TABLE submission_answer ADD COLUMN fixed INTEGER NOT NULL DEFAULT 0;
