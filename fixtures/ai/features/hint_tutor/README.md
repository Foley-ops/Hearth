# hint_tutor fixtures (S350)

`hint_tutor_1.json` is the happy-path reply for `packs/ai/prompts/hint_tutor.md` version 1: one
short hint that names no number, no name and no answer, so the checker (`hearth_core::tutor::check`)
lets it through for every key the tests use (`7/12`, `SECRET-ANSWER-42`, `42`).

The tests in `crates/hearth-api/src/commands/tutor/tests.rs` queue their own replies inline for
everything else (a reply that gives the answer, works the problem, runs long, names someone), with
`MockReply::Json({"reply": …})`. The reply schema is `{"reply": string}`; there is no fallback, so a
reply that doesn't fit becomes Hearth's "can't answer right now" turn.

The hint tutor is a student helper, so it has no `cases/` for the evals CLI (which runs the
guardian features of the catalog).
