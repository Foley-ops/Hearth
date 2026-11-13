# weekly_digest fixture

`weekly_digest_1.json` is the happy-path reply for `packs/ai/prompts/weekly_digest.md` version 1.
Its numbers match the household the S317 tests (`crates/hearth-api/src/ai_features/weekly_digest.rs`)
build on the fixture `Kit`, for `weekOf` = this week's Monday:

- Student A (`s1`, Eli): `testing::behind_textbook` adds "Sample Math 6", 2 chapters of 6 sections,
  started 21 days ago at 3 sections a week, with 2 sections done today. `burn_up` gives
  `doneThisWeek` 2, `planned` 9 and `behindBy` 7, so the real `behind_plan` rule raises a B2 flag
  when `progress.summary` refreshes the flags.
- Student B (`s2`, June): `testing::reading_this_week` logs one session today with 3 chapters.

The reply names the children only by ref and label ("Student A"). Names are restored by the
gateway, and the section headings come from code.
