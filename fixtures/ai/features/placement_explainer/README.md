# placement_explainer fixture

`placement_explainer_1.json` is the happy-path reply for `packs/ai/prompts/placement_explainer.md`
version 1. It matches the finished fixture check the S345 tests
(`crates/hearth-api/src/ai_features/placement_explainer.rs`) build from `Kit.eli_attempt` on the
fixture pack `fixtures/assessment/math-sample`, with the same answers as the core test
`skills_profile_pending_items_and_placement` (`crates/hearth-core/src/assessment/report.rs`):
Counting 4 of 5 (passed), Adding 1 of 3 with the short answer scored 1 of 2 (not passed, so the
check stops), placement "Counting is solid"; Count to 20 secure (4 of 5 points), Add within 20
developing (2 of 4), Explain your thinking developing (1 of 2). Its skill refs `sk1`–`sk3` are the
pack's skills in order.

The reply names the child only by label ("Student A"); the gateway restores the name. Every number
it uses is in the prompt. The draft's title, headings, placement and path lines, and every skill's
level and points come from code; the model adds only the explanation, the skill notes, the limits
and the ideas worth checking.

`cases/basic.json` is the S344 eval case. It uses an outside test result (two MAP Growth results
recorded in the setup) because the demo household may have no placement check installed.
