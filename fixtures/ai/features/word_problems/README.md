# word_problems fixture

`word_problems_1.json` is the happy-path reply for `packs/ai/prompts/word_problems.md` version 1. It
fits the household the S333 tests (`crates/hearth-api/src/ai_features/word_problems.rs`) use, the
shared test `Kit`, with Eli's section 1.1 of "Sample Math 5" (`eli_node`) titled "Adding unlike
denominators", Eli's interests set to `["horses", "baking"]` and a request for `count: 3`.

- Each problem is built around one of the interests and says which (`interest`); a problem whose
  interest isn't in the list adds the inbox warning `off_interest`.
- "Student A" is the label the gateway gives Eli's first name (the prompt carries it as `name`), so
  the gateway restores it to "Eli" before the problems become assignment items. Any other label
  (such as "Student B") would reach the child unrestored, so the mapper refuses it.
- The problems are original: none repeats the book's structure titles (the only book content
  Hearth has; it never stores book text or problems) or the request.
- The answers go only to the guardian's answer sheet (a document draft), never onto the
  assignment the student sees.
