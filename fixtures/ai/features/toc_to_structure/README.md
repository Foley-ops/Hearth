# toc_to_structure fixture

`toc_to_structure_1.json` is the happy-path reply for `packs/ai/prompts/toc_to_structure.md`
version 1. It fits the textbook the S343 tests (`crates/hearth-api/src/ai_features/toc_to_structure.rs`)
add on the shared test `Kit`: "Sample Math 5" from "Example Press", with no structure yet.

- `contents-page.png`: a contents page drawn for Hearth (grey bars for words, dot leaders and
  page-number blocks; no real letters, no book text, no names). It is sent inline as base64 and
  never stored.

The reply is modelled on `fixtures/structure/sample-math-5.structure.json` (two chapters, four
sections and a "Review Problems" set), with section titles and start pages that a contents page
would print. It lists start pages only: Hearth computes the page ranges (chapter 1 is pages 1–23,
section 1.1 pages 2–7, and so on). The mock never decodes the image: the tests compare its bytes
and media type with what reached the model. Realistic photographed contents pages for the S344
evals are in `docs/DEFERRED.md`.
