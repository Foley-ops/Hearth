# decodable_text fixture

`decodable_text_1.json` is the happy-path reply for `packs/ai/prompts/decodable_text.md` version 1.
The S331 tests (`crates/hearth-api/src/ai_features/text_transform.rs`) give it a phonics textbook
with "Short a" and "Digraph sh" marked done (and "Vowel team ee" not yet taught), or typed patterns.

- A short story with two questions; code turns the questions into a "Questions" section.
- "Sam" is a character in the story, not a placeholder for the reader. No placeholder names.
- Code cannot check phonics: the draft keeps the patterns it was written with and asks the parent
  to check that it decodes.
