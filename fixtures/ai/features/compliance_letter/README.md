# compliance_letter fixture

`compliance_letter_1.json` is the happy-path reply for `packs/ai/prompts/compliance_letter.md`
version 1: the Texas withdrawal letter from `packs/compliance/us-tx/templates/` re-worded in a
warm voice. It fits the S338 tests (`crates/hearth-api/src/ai_features/compliance_letter.rs`):
Eli (masked as "Student A") is in 5th grade, was previously enrolled and starts homeschooling on
August 17, 2026.

It keeps every blank the parent fills (`[PRINCIPAL NAME]`, `[SCHOOL NAME]`, `[SCHOOL ADDRESS]`,
`[LAST NAME]`, `[PARENT NAME]`) and both tokens code fills (`[[DATE]]`, `[[START]]`). It writes no
date and no legal duty word ("must", "law", "register", …), so the requirement guard keeps it. The
refusal tests append a sentence that adds a requirement the pack doesn't state.
