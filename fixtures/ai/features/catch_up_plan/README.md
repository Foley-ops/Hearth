# catch_up_plan fixture

`catch_up_plan_1.json` is the happy-path reply for `packs/ai/prompts/catch_up_plan.md` version 1.
It fits the household the S323 tests (`crates/hearth-api/src/ai_features/catch_up_plan.rs`) set
up with `testing::behind_textbook`: Eli's "Sample Math 6" (2 chapters of 6 sections, 3 sections a
week, started 21 days ago, 2 sections done), so the real `behind_plan` rule fires with `behindBy`
7. With no term (Monday to Friday) and a pace of 3, Hearth offers two options: `op1` (one extra
session a week, on Wednesday) and `op2` (two, on Tuesday and Thursday, `weeks` 4).

The reply chooses `op2`. It names the child only by label ("Student A"; the gateway restores the
name) and cites only numbers that are in the prompt (`behindBy` 7, the option's `weeks` 4).
Everything the drafts change comes from code: the seven sections (1.3 to 2.3), the days (TU, TH),
the start date (next Monday) and the template (`custom`).
