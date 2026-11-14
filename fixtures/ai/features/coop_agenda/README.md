# coop_agenda fixture

`coop_agenda_1.json` is the happy-path reply for `packs/ai/prompts/coop_agenda.md` version 1: a
nature-journaling session for a 60-minute co-op block, as the S338 tests
(`crates/hearth-api/src/ai_features/coop_agenda.rs`) set it up. Its items add up to 55 minutes, so
code's line reads "Total: 55 of 60 minutes" and the draft is not marked over time. It names roles,
never a child.
