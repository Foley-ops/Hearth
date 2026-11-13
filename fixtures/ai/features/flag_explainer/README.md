# flag_explainer fixture

`flag_explainer_1.json` is the happy-path reply for `packs/ai/prompts/flag_explainer.md` version 1.
Its numbers match the flag the S318 tests (`crates/hearth-api/src/ai_features/flag_explainer.rs`)
store with `testing::seed_flag(testing::slowdown_flag(..))`: a `section_slowdown` (B1) flag on Eli's
textbook with `numbers {section: "1.2", minutes: 42, median: 18}`. The tests store the flag directly
because the real rule needs five timed sections; nothing on the explainer's path refreshes flags.

The reply names the child only by label ("Student A"); the gateway restores the name. The draft's
title ("About: " + the flag's title), headings, flag id and chart link come from code.
