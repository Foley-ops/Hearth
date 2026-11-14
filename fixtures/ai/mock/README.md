# Mock model replies

Replies the mock provider (`hearth_core::ai::mock`) gives when a test did not queue one for the
request's prompt key. The file name is the prompt key with `@` written as `_`
(`test_echo@1` → `test_echo_1.json`). The file holds one `MockReply` as JSON, for example
`{ "text": "…" }`, `{ "json": { … } }`, `{ "invalid_json": "…" }`,
`{ "tool_call": { "name": "add", "args": { … } } }`, `{ "refusal": "…" }`, `"timeout"`, `"hang"`,
or `{ "http": { "status": 503, "body": "" } }`.

Tests never call a real model; these replies are written by hand.

AI features keep their replies in per-feature folders instead: `fixtures/ai/features/<feature_key>/` (see the README there).

The golden eval cases for AI features are in `fixtures/ai/features/<feature_key>/cases/*.json` (S344). `hearth-cli ai eval <feature|all>` runs them against this mock by default and scores them in code.
