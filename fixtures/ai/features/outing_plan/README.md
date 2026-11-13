# outing_plan fixture

`outing_plan_1.json` is the happy-path reply for `packs/ai/prompts/outing_plan.md` version 1. It fits
the household the S326 tests (`crates/hearth-api/src/ai_features/outing_plan.rs`) use, the shared
test `Kit`:

- `k1` is the household's only reading book, "Treasure Island"; code fills in its title (and
  authors) from the book record, so the model can never put an invented title into a draft.
- `sj1` is the subject the tests create ("Science"); the household has no other subjects.
- The caption is written before the outing, for the guardian to complete afterwards: it describes
  no work that hasn't happened yet (planning C16).

The reply holds refs and words only: no dates, ids, names or book titles. Code turns each ref into a
record, dates the plan and every portfolio page from the request, renders the plan document, and
builds one `portfolio`/`create` note page per chosen student.
