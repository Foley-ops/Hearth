# syllabus fixture

`syllabus_1.json` is the happy-path reply for `packs/ai/prompts/syllabus.md` version 1. It fits
the household the S321 tests (`crates/hearth-api/src/ai_features/syllabus.rs`) set up: a textbook
for Eli with three chapters of four sections, all still to do (sent as chapter refs `n1`, `n2`,
`n3`), and a term starting next Monday with a one-week break in its fourth week.

The reply holds no dates, numbers or page ranges (a test checks there is no date in it): it picks
`n1` for a review week and writes one focus line per chapter. It names nobody, because the
syllabus prompt carries no student. Everything the drafts hold beyond those words comes from code:
the weeks, which sections fall in each, the review and break weeks, page spans and, when asked, the
weekly blocks' days, times and dates.
