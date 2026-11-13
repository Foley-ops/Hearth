-- Opt-in parent profiles. Location is coarse by design: a US state plus a county or metro name.
-- There is no column that could hold coordinates, a street address or a ZIP code.
CREATE TABLE IF NOT EXISTS profile (
  id TEXT PRIMARY KEY,
  secret_hash TEXT NOT NULL,
  display_name TEXT NOT NULL,
  contact TEXT NOT NULL,
  state TEXT NOT NULL,
  area_kind TEXT NOT NULL CHECK (area_kind IN ('county', 'metro')),
  area_name TEXT NOT NULL,
  age_bands TEXT[] NOT NULL DEFAULT '{}',
  approaches TEXT[] NOT NULL DEFAULT '{}',
  interests TEXT[] NOT NULL DEFAULT '{}',
  bio TEXT NOT NULL DEFAULT '',
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS profile_area ON profile (state, area_name);
