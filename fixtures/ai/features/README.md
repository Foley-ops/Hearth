# AI feature fixtures

One folder per AI feature, `fixtures/ai/features/<feature_key>/`:

- `<feature_key>_<version>.json`: the hand-written happy-path reply for that prompt version, one
  `MockReply` in serde snake_case (`{"json": {...}}`, `{"text": "..."}`). The mock provider reads it
  by prompt key (`feature@version`, with `@` written as `_`), so bumping a template's `version`
  without a new fixture fails `every_feature_has_a_valid_fixture`.
- `README.md` (optional): what the household fixture must contain for that reply.
- `cases/<name>.json`: the golden eval cases (S344), `{name, setup, input, mock?, mockOnly?, expect}`.
  - `setup` runs commands as the guardian (`asStudent` runs one as a student; `as` keeps the result
    for `{"$ref": "<as>.<path>"}`).
  - Placeholders such as `{"$student": "Eli"}`, `{"$date": 7}` or `{"$file": "page.png"}` resolve in
    the household.
  - `mock` scripts this case's replies; without it the `<feature_key>_<version>.json` reply is used.
  - `expect` is scored in code (`hearth_api::ai_features::evals`).

  Every catalog feature has at least `basic.json`. Run the cases with `hearth-cli ai eval <feature|all>`
  (the mock by default; never a real provider in CI).

Replies refer to records only by the refs Hearth gave the model (`u1`, `s1`) and to students by
their labels (`Student A`), never by real names or ids. That proves names are restored and refs
resolved. Edge cases (invalid JSON, timeouts) are queued inline in tests with `MockProvider::on`.

`test_dummy/` belongs to the framework's own tests (`crates/hearth-api/src/ai_features/tests.rs`).
