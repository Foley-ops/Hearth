# worksheet fixture

`worksheet_1.json` is the happy-path reply for `packs/ai/prompts/worksheet.md` version 1. It fits the
3-item assignment the S333 tests (`crates/hearth-api/src/ai_features/worksheet.rs`) create for Eli in
the shared test `Kit`: original problems typed by hand (no `templateKey`, no `structureNodeId`), so
not work from a book's pages.

- The model refers to the problems only by ref (`it1`, `it2`, `it3`); code puts each problem's own
  text on the sheet, so the model can't alter, add or drop a problem. Every ref appears exactly
  once.
- The worked example is a new problem, not one of the assignment's, and uses no names.
- Accepting the worksheet writes nothing; `draft.pdf` then prints it
  (`fractions-practice-sheet.pdf`).
