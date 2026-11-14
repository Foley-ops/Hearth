# rubric fixture

`rubric_1.json` is the happy-path reply for `packs/ai/prompts/rubric.md` version 1. It fits the
household the S330 tests (`crates/hearth-api/src/ai_features/rubric.rs`) use, the shared test
`Kit`, with Eli's assignment "Section 4.3" in "Math 5" (`eli_assignment`) and the default of 4
levels.

- 2 criteria ("Ideas", "Organization") with 4 levels each ("Strong", "Good", "Developing",
  "Beginning"), best first, each with a descriptor.
- No points: Hearth sets them in code from the order of the levels (4, 3, 2, 1), so the model
  never writes a number that reaches a record.
- It describes the work and names no person, real or placeholder.
