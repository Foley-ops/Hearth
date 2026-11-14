# photo_answers fixture

`photo_answers_1.json` is the happy-path reply for `packs/ai/prompts/photo_answers.md` version 1.
It fits the household the S335 tests (`crates/hearth-api/src/ai_features/photo_answers.rs`) build
on the shared test `Kit`:

- Eli's auto-checked assignment "Practice 4.3" (from his textbook's first section), with six
  problems labelled 4.3.1 to 4.3.6 and no typed answers, turned in with two photos:
  - `page-4.3.png`: a worksheet drawn for Hearth (no real book page, no names) with the final
    answers written for 4.3.1 to 4.3.4, "(see work)" for 4.3.5 and nothing for 4.3.6;
  - `4.3.5-work.jpg`: the work for 4.3.5, faint, uploaded as "4.3.5 · work.jpg", so Hearth tells
    the model that photo 2 shows problem `pb5`.
- The textbook's answer key (never sent): 4.3.1 `2/4`, 4.3.2 `3/4`, 4.3.3 `5`, 4.3.4 `8/3`,
  4.3.5 `7/12`, 4.3.6 `355/113`.

The reply refers to the problems only by their refs (`pb1` to `pb6`) and copies the answers as
written. 4.3.1 to 4.3.4 are read clearly; 4.3.5 is read with low confidence (0.55) and 4.3.6 isn't
found, so both stay for the guardian to check by hand. The mock never decodes the images: the
tests compare their bytes and media types with what reached the model. Realistic photographed pages
for the S344 evals are in `docs/DEFERRED.md`.
