# project_plan fixture

`project_plan_1.json` is the happy-path reply for `packs/ai/prompts/project_plan.md` version 1. It
fits the household the S324 tests (`crates/hearth-api/src/ai_features/project_plan.rs`) set up:

- `d1` to `d5` are next week's Monday to Friday (the range starts next Monday; the test household
  has no terms, so Monday to Friday are school days). The three sessions are all in that week, the
  most a week may hold.
- `g2` is "Life skills & outdoor": the shared categories in `categories::list` order, without Meals
  and Appointment, are Together (`g1`), Life skills & outdoor (`g2`) and Co-op (`g3`).
- `sj1` is the subject "Math" the test creates (the only subject).

The reply holds refs, times, minutes and words only: no dates, ids or names (the prompt sends only
the number of students). Code turns each day ref into a date, each time into a UTC start inside the
school day, and stores a `documents` draft (the plan) and one `schedule`/`batch` draft (the
sessions, in every chosen student's lane).
