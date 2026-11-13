# unit_study fixture

`unit_study_1.json` is the happy-path reply for `packs/ai/prompts/unit_study.md` version 1. It fits
the household the S325 tests (`crates/hearth-api/src/ai_features/unit_study.rs`) use, the shared
test `Kit`:

- `u1` is the unit "Ratios" of the course "Math 5" (`c1`), the only course; Eli and June are both
  enrolled, so the unit-linked activity becomes one lesson draft per chosen student.
- "Student A" is Eli, the oldest student; the gateway restores the name in the stored drafts.
- The three activities fall in weeks 1 and 2, so the reply fits any request of two weeks or more.

The reply holds refs, week numbers, minutes and words only: no dates, ids or real names. Code turns
the unit ref into a unit id, refuses a week past the unit's end, renders the unit document by week,
and builds each lesson as `lesson.create` will check it.
