# practice_set fixture

`practice_set_1.json` is the happy-path reply for `packs/ai/prompts/practice_set.md` version 1. It fits
the household the S327 tests (`crates/hearth-api/src/ai_features/practice_set.rs`) use, the shared
test `Kit`, with Eli's section 1.1 of "Sample Math 5" (`eli_node`) titled "Adding unlike
denominators" and a request for `count: 3`.

- The problems are original: none repeats the book's structure titles (the only book content Hearth
  has; it never stores book text or problems) or the request.
- They address the student as "you" and use no names: a placeholder label such as "Student A"
  would reach the child unrestored, because the prompt carries no student name (materials C1), so
  the mapper refuses one.
- The answers go only to the guardian's answer sheet (a document draft), never onto the
  assignment the student sees.
