# week_plan fixture

`week_plan_1.json` is the happy-path reply for `packs/ai/prompts/week_plan.md` version 1. It fits
the household the S322 tests (`crates/hearth-api/src/ai_features/week_plan.rs`) set up for next
week, with Eli in scope:

- `tw1` is the first item of Eli's Unscheduled tray: the assignment "Section 4.3". (The lesson
  "4.1" is not in the tray, because the carry-over block links it.)
- `o1` is the only carry-over: last week's unfinished one-off block "Math 4.1", linked to the
  lesson "4.1".
- `d1` and `d2` are next week's Monday and Tuesday. The test household has no terms, so Monday to
  Friday are school days.

The reply holds refs, times and minutes only: no dates, ids or names. Code turns each ref into the
record, the day into a date, and the time into a UTC start inside the school day, and stores the
whole plan as one `schedule`/`batch` draft.
