# message_draft fixture

`message_draft_1.json` is the happy-path reply for `packs/ai/prompts/message_draft.md` version 1.
It fits the household the S338 tests (`crates/hearth-api/src/ai_features/message_draft.rs`) set
up: a message to a tutor about Eli (masked as "Student A"), with or without how the term is going.

The reply greets "[NAME]" (code puts in the recipient's name, which is never sent) and signs
"[PARENT NAME]". Its only number is the "5" of the course title "Math 5", which Hearth sent, so
the draft has no "Check numbers" warning.
