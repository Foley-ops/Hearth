# rhythm_helper fixture

`rhythm_helper_1.json` is the happy-path reply for `packs/ai/prompts/rhythm_helper.md` version 1. It
fits the household the S345 tests (`crates/hearth-api/src/ai_features/rhythm_helper.rs`) use, the
shared test `Kit`, and the demo household:

- `s1` is Eli and `s2` is June (the order of the request's `studentIds`); "Student A" in the summary
  is the label the gateway gives Eli, restored to his name in the stored draft.
- `g1` "Together", `g2` "Life skills & outdoor", `g3` "Meals" and `g4` "Co-op" are the household's
  shared default categories in order; Appointment and the students' own categories are never sent.
- With the request's co-op 09:00–12:00 and quiet time 13:00–14:30, nothing overlaps, so the draft has
  no "Check overlaps" warning.

The reply holds refs and words only: no dates, ids or names. Code checks every time, length and lane,
gives the one-student blocks ("Math practice", "Quiet reading") that student's own category, adds the
co-op block from the request's times and the household's Co-op category, sets the weekday in the name
("Co-op day Wednesday") and builds one `rhythms`/`create` draft that `rhythm.create` saves when the
guardian accepts it.
