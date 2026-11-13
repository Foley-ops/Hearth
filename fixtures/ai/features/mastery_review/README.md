# mastery_review fixture

`mastery_review_1.json` is the happy-path reply for `packs/ai/prompts/mastery_review.md` version 1.
It fits the household the S320 tests (`crates/hearth-api/src/ai_features/mastery_review.rs`) set
up with `testing::seed_first_tries`: in Eli's "Sample Math 5", section 1.1 has 2 of 6 problems
right on the first try (weak, 33%, sent as ref `n1`), and section 1.2 has 3 of 4 (solid, so it is
not sent).

The reply reviews `n1` only. It names the child only by label ("Student A"; the gateway restores
the name) and cites only numbers that are in the prompt (`firstTryPct` 33, `problems` 6,
`rightFirstTry` 2). Everything the drafts change comes from code: the review assignment's course,
student, title, items (the problems missed on the first try: 3, 4, 5, 6), modes and due date (the
next school day).
