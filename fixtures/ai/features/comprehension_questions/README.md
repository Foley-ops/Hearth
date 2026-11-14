# comprehension_questions fixture

`comprehension_questions_1.json` is the happy-path reply for
`packs/ai/prompts/comprehension_questions.md` version 1. It fits the household the S329 tests
(`crates/hearth-api/src/ai_features/chapter_prompts.rs`) use, the shared test `Kit`, with Eli
reading "Treasure Island" (`eli_reading`, no author on record), chapter 3.

- One literal, one inferential and one evaluative question. Code builds the check's prompt from
  them ("Remember", "Think", "What do you think?"), numbered; the model writes only the questions.
- `knowsChapter` is true. A reply with false is stored with the inbox warning "General questions".
- No placeholder names ("Student A"): the prompt carries no student name, so one could not be
  restored before the child sees it, and the mapper refuses one. Book characters may be named.
- No book text: Hearth never has any, and the template forbids quoting the book.
