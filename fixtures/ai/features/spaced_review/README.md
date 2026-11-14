# spaced_review fixture

`spaced_review_1.json` is the happy-path reply for `packs/ai/prompts/spaced_review.md` version 1. It
fits the household the S328 tests (`crates/hearth-api/src/ai_features/spaced_review.rs`) use, the
shared test `Kit`, with Eli's "Sample Math 5" sections 1.1 and 1.2 titled "Adding unlike
denominators" and "Subtracting unlike denominators" and marked done 7 and 2 days ago (household
time), so both are due on the review schedule (the 7-day and 2-day intervals) and become `n1` and
`n2` in book order.

- Two problems per part, tagged with the part's ref (`n1`, `n2`), never an id. Code mixes them
  (one from each part in turn) and resolves each ref; an unknown ref refuses the whole answer.
- The problems are original: none repeats the book's structure titles (the only book content Hearth
  has; it never stores book text or problems).
- They address the student as "you" and use no names: the prompt carries no student name, so a
  placeholder such as "Student A" would reach the child unrestored, and the mapper refuses one.
- The answers go only to the guardian's answer sheet (a document draft), never onto the
  assignment the student sees.
