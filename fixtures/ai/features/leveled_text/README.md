# leveled_text fixture

`leveled_text_1.json` is the happy-path reply for `packs/ai/prompts/leveled_text.md` version 1 in
`level` mode: a rewrite of the parent's lighthouse passage used by the S331 tests
(`crates/hearth-api/src/ai_features/text_transform.rs`), for a "Grade 2" reader.

- It never repeats the passage's own sentences (the tests check that the passage is never stored,
  and refuse an answer that copies 16 or more words of it in a row).
- No glossary and no questions, so the document has no sections.
- The `scaffold` mode reply (no body, words to know, questions) is queued inline in the tests.
