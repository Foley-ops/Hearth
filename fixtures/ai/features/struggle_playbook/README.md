# struggle_playbook fixture

`struggle_playbook_1.json` is the happy-path reply for `packs/ai/prompts/struggle_playbook.md`
version 1. It fits the household the S319 tests (`crates/hearth-api/src/ai_features/struggle_playbook.rs`)
set up: a stored `section_slowdown` (B1) flag on Eli's textbook (`testing::slowdown_flag`), its first
section ("1.1", sent as ref `n1`) marked done, and `testing::future_course_block`, a 40-minute
"Practice 1.2" session tomorrow linked to an Eli assignment in the textbook's course.

The reply picks two of the strategies Hearth offered: `retrieval_practice` on `n1` and
`smaller_chunks`. It names the child only by label ("Student A"; the gateway restores the name) and
cites only numbers that are in the prompt ("1.1"). Everything the drafts change comes from code: the
review assignment's course, student, due date (the next school day), modes and title, and the
session's new length (40 → 20 minutes).
