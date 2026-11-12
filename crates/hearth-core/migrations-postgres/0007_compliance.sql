-- Generated from migrations/0007_compliance.sql by db::postgres::translate. Do not edit.
CREATE TABLE portfolio_item (id TEXT PRIMARY KEY, student_id TEXT NOT NULL REFERENCES student(id),
  term_id TEXT REFERENCES term(id), subject_id TEXT REFERENCES subject(id), on_date TEXT NOT NULL,
  source_type TEXT NOT NULL CHECK (source_type IN ('submission','attachment','note')),
  source_id TEXT NOT NULL, caption TEXT, created_at TEXT NOT NULL);
CREATE TABLE jurisdiction (id TEXT PRIMARY KEY, name TEXT NOT NULL, pack_version TEXT NOT NULL,
  last_verified TEXT, verified BIGINT NOT NULL DEFAULT 0);
CREATE TABLE requirement (id TEXT PRIMARY KEY, jurisdiction_id TEXT NOT NULL REFERENCES jurisdiction(id),
  key TEXT NOT NULL, level TEXT NOT NULL CHECK (level IN ('required','optional','recommended')),
  kind TEXT NOT NULL CHECK (kind IN ('one_time','annual','periodic','continuous')),
  title TEXT NOT NULL, body TEXT NOT NULL, rule_json TEXT NOT NULL, sources_json TEXT NOT NULL,
  last_verified TEXT, UNIQUE (jurisdiction_id, key));
CREATE TABLE compliance_task (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  requirement_id TEXT NOT NULL REFERENCES requirement(id), student_id TEXT REFERENCES student(id),
  due_on TEXT, status TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open','done','not_applicable')),
  evidence_json TEXT NOT NULL DEFAULT '[]', completed_at TEXT);
CREATE TABLE program_window (id TEXT PRIMARY KEY, jurisdiction_id TEXT NOT NULL, program TEXT NOT NULL,
  cycle TEXT NOT NULL, status TEXT NOT NULL CHECK (status IN ('projected','announced','open','closed')),
  opens_at TEXT, closes_at TEXT, timezone TEXT NOT NULL, projected_json TEXT, watch_json TEXT NOT NULL DEFAULT '[]',
  links_json TEXT NOT NULL DEFAULT '{}', feed_version TEXT NOT NULL, last_checked_at TEXT NOT NULL);
CREATE TABLE program_window_source (window_id TEXT NOT NULL REFERENCES program_window(id) ON DELETE CASCADE,
  url TEXT NOT NULL, role TEXT NOT NULL, checked_at TEXT NOT NULL, result TEXT NOT NULL);
CREATE TABLE program_window_history (window_id TEXT NOT NULL REFERENCES program_window(id) ON DELETE CASCADE,
  on_date TEXT NOT NULL, change TEXT NOT NULL);
CREATE TABLE program_window_follow (window_id TEXT NOT NULL, household_id TEXT NOT NULL,
  calendar_block_id TEXT, PRIMARY KEY (window_id, household_id));

