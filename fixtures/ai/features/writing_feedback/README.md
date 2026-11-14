# writing_feedback fixture

`writing_feedback_1.json` is the happy-path reply for `packs/ai/prompts/writing_feedback.md`
version 1. It fits the household the S334 tests (`crates/hearth-api/src/ai_features/writing_feedback.rs`)
build on the shared test `Kit`:

- Eli's typed assignment "Storm story" in "Math 5" (parent-graded, 20 points possible), with a
  3-line rubric attached: Ideas, Organization and Conventions, 4 levels each worth 4, 3, 2 and 1.
- Eli's turned-in typed work: `<p>The storm came at night. Then the boat rocked hard and we ran
  inside.</p>`.

The reply refers to the rubric lines only by their refs (`rc1` to `rc3`), suggests a level for
each (1 is the best), and quotes the work exactly. It has no scores or points: Hearth computes the
suggested score from the rubric (4 + 3 + 2 = 9 of 12) and keeps it in the draft's meta only. It
writes to the student as "you" and names no person, real or placeholder.
