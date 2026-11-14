# narration_prompts fixture

`narration_prompts_1.json` is the happy-path reply for `packs/ai/prompts/narration_prompts.md`
version 1. It fits the household the S329 tests (`crates/hearth-api/src/ai_features/chapter_prompts.rs`)
use, the shared test `Kit`, with Eli reading "Treasure Island" (`eli_reading`), chapter 3, narrated
aloud (`mode: "oral"`, so the check's kind is `narration_audio`) or in writing (`narration_text`).

- One narration prompt and one discussion question. Code builds the check's prompt from them
  ("Tell it back", "Talk about it"), numbered.
- No placeholder names and no book text, as for `comprehension_questions`.
