# writing_coach fixtures (S351)

`writing_coach_1.json` is the happy-path reply for `packs/ai/prompts/writing_coach.md` version 1: one
question about the test draft ("The storm came at night. We ran inside and hid under the table. My dog
was scared too."), with no name, no rewrite and at most one short quote, so the coach's checker
(`hearth_core::tutor::check::coach`) lets it through.

The tests in `crates/hearth-api/src/commands/tutor/tests/coach.rs` queue their own replies inline for
everything else (a reply that rewrites two of the student's sentences, a statement without a question),
with `MockReply::Json({"reply": …})`. The reply schema is `{"reply": string}`; there is no fallback, so
a reply that doesn't fit becomes Hearth's "can't answer right now" turn.

The writing coach is a student helper, so it has no `cases/` for the evals CLI (which runs the guardian
features of the catalog).
