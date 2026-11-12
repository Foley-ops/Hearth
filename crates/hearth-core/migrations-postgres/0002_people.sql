-- Generated from migrations/0002_people.sql by db::postgres::translate. Do not edit.
CREATE TABLE student (
  id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  display_name TEXT NOT NULL, birthdate TEXT NOT NULL, grade_label TEXT, color TEXT NOT NULL,
  simplified_mode BIGINT NOT NULL DEFAULT 0, can_see_grades BIGINT NOT NULL DEFAULT 1,
  can_self_mark BIGINT NOT NULL DEFAULT 1, archived BIGINT NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE app_user (
  id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  role TEXT NOT NULL CHECK (role IN ('guardian','coteacher','student')),
  display_name TEXT NOT NULL, login TEXT UNIQUE, password_hash TEXT, pin_hash TEXT,
  student_id TEXT REFERENCES student(id), created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE session (id TEXT PRIMARY KEY, user_id TEXT NOT NULL REFERENCES app_user(id),
  created_at TEXT NOT NULL, expires_at TEXT NOT NULL, device TEXT, csrf_token TEXT NOT NULL);
CREATE TABLE term (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  name TEXT NOT NULL, start_date TEXT NOT NULL, end_date TEXT NOT NULL, school_days TEXT NOT NULL DEFAULT 'MO,TU,WE,TH,FR',
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE TABLE term_break (id TEXT PRIMARY KEY, term_id TEXT NOT NULL REFERENCES term(id),
  name TEXT NOT NULL, start_date TEXT NOT NULL, end_date TEXT NOT NULL);

