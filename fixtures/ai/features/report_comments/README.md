# report_comments fixture

`report_comments_1.json` is the happy-path reply for `packs/ai/prompts/report_comments.md`
version 1. It fits the household the S339 tests (`crates/hearth-api/src/ai_features/report_comments.rs`)
set up: Eli (masked as "Student A") in one course, Math 5, sent as ref `c1`.

The comment has no numbers, so the draft has no "Check numbers" warning, and it states no grade:
the parent decides grades.
