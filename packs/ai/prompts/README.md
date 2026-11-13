# AI prompt templates

One file per AI feature, `<feature_key>.md`, in the format of AI_INTEGRATION §9: front matter
(`feature`, `version`, `tier`, `data_class`, `input_schema`, optional `output_schema`, `fallback`,
`max_tokens`, `plugins`) and the prompt body with `{{placeholders}}`. Schemas live in `schemas/`.

Templates are compiled into Hearth (`hearth_core::ai::prompts::BUILTIN`); a test fails when a file
here is missing from that list. Raise `version` whenever a prompt changes: the version is kept with
every AI draft and is part of the cache key, so old answers are never reused for a new prompt.

The features' prompts arrive with the features (Phase 24). Each feature's mock reply for tests lives in
`fixtures/ai/features/<feature_key>/<feature_key>_<version>.json`; bump both together.
