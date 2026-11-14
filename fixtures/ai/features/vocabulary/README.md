# vocabulary fixture

`vocabulary_1.json` is the happy-path reply for `packs/ai/prompts/vocabulary.md` version 1: three
flashcards ("cell", "nucleus", "membrane") with plain meanings and one new example sentence each. It
fits both ways the S332 tests (`crates/hearth-api/src/ai_features/vocabulary.rs`) ask: a textbook
part of the shared test `Kit` (Eli's "Sample Math 5" section 1.1, titled for the test) and a topic
the guardian typed ("Cells") for Eli in "Math 5".

- No ids or refs: the answer names no record. Code attaches the drafts to the part or the course.
- The cards address the student as "you" and use no names: the prompt carries no student name, so a
  placeholder such as "Student A" would reach the child unrestored, and the mapper refuses one.
- The example sentences are the model's own; Hearth never has a book's text to copy.
- Review dates are never in the answer: code computes them (1, 3, 7 and 14 days after the list is
  made, moved onto school days) before the model is called.
