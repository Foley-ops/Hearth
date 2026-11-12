CREATE TABLE book (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  isbn TEXT, title TEXT NOT NULL, authors TEXT, publisher TEXT, pages INTEGER,
  kind TEXT NOT NULL CHECK (kind IN ('reading','textbook')), cover_attachment_id TEXT, openlibrary_id TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE reading_entry (id TEXT PRIMARY KEY, student_id TEXT NOT NULL REFERENCES student(id),
  book_id TEXT NOT NULL REFERENCES book(id),
  status TEXT NOT NULL CHECK (status IN ('reading','finished','abandoned')),
  started_on TEXT NOT NULL, finished_on TEXT, rating INTEGER, notes TEXT, read_together INTEGER NOT NULL DEFAULT 0);
CREATE TABLE reading_session (id TEXT PRIMARY KEY, reading_entry_id TEXT NOT NULL REFERENCES reading_entry(id) ON DELETE CASCADE,
  on_date TEXT NOT NULL, minutes INTEGER, pages INTEGER, chapters INTEGER);
CREATE TABLE comprehension_check (id TEXT PRIMARY KEY, reading_entry_id TEXT NOT NULL REFERENCES reading_entry(id),
  kind TEXT NOT NULL CHECK (kind IN ('questions','narration_audio','narration_text','report')),
  prompt TEXT, submission_id TEXT REFERENCES submission(id),
  status TEXT NOT NULL DEFAULT 'waiting' CHECK (status IN ('waiting','submitted','checked')));
CREATE TABLE textbook (id TEXT PRIMARY KEY, book_id TEXT NOT NULL REFERENCES book(id),
  student_id TEXT NOT NULL REFERENCES student(id), course_id TEXT REFERENCES course(id),
  series TEXT, series_position INTEGER,
  status TEXT NOT NULL CHECK (status IN ('in_use','finished','queued')),
  started_on TEXT, finished_on TEXT, pace_units_per_week INTEGER NOT NULL DEFAULT 4,
  companions_json TEXT NOT NULL DEFAULT '[]', structure_pack_id TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE structure_node (id TEXT PRIMARY KEY, textbook_id TEXT NOT NULL REFERENCES textbook(id) ON DELETE CASCADE,
  parent_id TEXT REFERENCES structure_node(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK (kind IN ('part','chapter','section','problem_set','page_range','lesson_step')),
  position INTEGER NOT NULL, number TEXT, title TEXT, numbering TEXT, problem_count INTEGER,
  page_from INTEGER, page_to INTEGER,
  status TEXT NOT NULL DEFAULT 'todo' CHECK (status IN ('todo','in_progress','done')));
CREATE TABLE assignment_template (id TEXT PRIMARY KEY, key TEXT NOT NULL UNIQUE, name TEXT NOT NULL,
  definition_json TEXT NOT NULL, source_pack_id TEXT);

