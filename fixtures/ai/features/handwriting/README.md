# handwriting fixture

`handwriting_1.json` is the happy-path reply for `packs/ai/prompts/handwriting.md` version 1. It
fits the household the S336 tests (`crates/hearth-api/src/ai_features/handwriting.rs`) build on the
shared test `Kit`:

- Eli's narration assignment in the kit's course, turned in with one photo, `narration-page.png`:
  a lined page drawn for Hearth with two lines of pen strokes (no real letters, no names), uploaded
  under a file name the tests check is never sent.

The reply is the page's text as written, with its line break kept and one word the model couldn't
read written as `[?]` (so the drafts inbox says "Unclear words: 1"). The mock never decodes the image: the
tests compare its bytes and media type with what reached the model. Realistic photographed pages
of children's handwriting for the S344 evals are in `docs/DEFERRED.md`.
