-- Generated from migrations/0042_tutor.sql by db::postgres::translate. Do not edit.
-- Student helper sessions (AI_INTEGRATION §5.7, S349, ADR-149). 0035 made tutor_session; this adds what the
-- guardrails need: the household-local day (daily caps), the last activity and the time used, the hidden
-- originals of blocked replies and the quiz keys (guardian only, never selected for a student), how many
-- replies were blocked, and a short "answering" lock. A session's household is its student's.
ALTER TABLE tutor_session ADD COLUMN on_date TEXT;
ALTER TABLE tutor_session ADD COLUMN last_at TEXT;
ALTER TABLE tutor_session ADD COLUMN active_seconds BIGINT NOT NULL DEFAULT 0;
ALTER TABLE tutor_session ADD COLUMN withheld_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE tutor_session ADD COLUMN blocked BIGINT NOT NULL DEFAULT 0;
ALTER TABLE tutor_session ADD COLUMN busy_since TEXT;
-- One open session per student, work (none for the portal-level helpers), helper and day, so two first asks
-- of a day can't make two sessions.
CREATE UNIQUE INDEX tutor_session_open ON tutor_session(student_id, COALESCE(assignment_id, ''), feature_key, on_date)
  WHERE ended_at IS NULL;
-- The hint tutor's cap per problem (NULL = 3).
ALTER TABLE ai_student_setting ADD COLUMN hints_per_problem BIGINT;
-- Each hint shown for a problem (a model hint, or Hearth's safe hint in place of a blocked one): the
-- per-problem cap and item_attempt.assisted count these. Kept by assignment and problem label, because
-- editing an assignment gives its items new ids.
CREATE TABLE tutor_hint (id TEXT PRIMARY KEY, session_id TEXT NOT NULL REFERENCES tutor_session(id) ON DELETE CASCADE,
  student_id TEXT NOT NULL REFERENCES student(id), assignment_id TEXT NOT NULL, problem_label TEXT NOT NULL,
  assignment_item_id TEXT REFERENCES assignment_item(id) ON DELETE SET NULL,
  at TEXT NOT NULL, replaced BIGINT NOT NULL DEFAULT 0);
CREATE INDEX tutor_hint_by_problem ON tutor_hint(student_id, assignment_id, problem_label, at);
-- Where the guardian turned the student helpers off: a whole course, or one assignment.
CREATE TABLE tutor_off (household_id TEXT NOT NULL REFERENCES household(id),
  target_type TEXT NOT NULL CHECK (target_type IN ('course','assignment')), target_id TEXT NOT NULL,
  created_at TEXT NOT NULL, PRIMARY KEY (target_type, target_id));
