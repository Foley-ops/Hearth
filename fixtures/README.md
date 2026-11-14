# Test fixtures

Tests never touch the live network. Everything a test needs from outside lives here.

| Folder | Contents |
|---|---|
| `households/` | Seeded household data used by core and e2e tests |
| `feeds/` | Program-feed files (`hearth-programs/1`) signed with the deterministic test key (`test.pub`; regenerate with `UPDATE_FEED_FIXTURES=1 cargo test -p hearth-core fixtures_are_signed`): `us-tx.{projected,announced,open,closed}.json` for the four window states (projected = what was known on 2026-11-12), plus `valid` / `tampered` / `older` / `newer` for verification tests |
| `html/` | Saved/handwritten HTML pages for the feed watcher's date extraction |
| `packs/` | Content packs, compliance packs and assessment packs for loader tests |
| `structure/` | Textbook structure packs (`hearth-structure/1`) — structure only, never book text |
| `uploads/` | Tiny files for upload tests (`tiny.png`, `tiny.pdf`) |
| `openlibrary/` | Open Library `api/books?jscmd=data` responses by ISBN-13 (metadata only; `key` is a placeholder) |
| `openalex/` | An OpenAlex work record shaped like the API response (a made-up example, not a real paper) for the research-pack CLI test |
| `ai/mock/` | Hand-written replies for the mock model provider, by prompt key (see its README) |
| `ai/openai/` | Hand-written OpenAI-compatible Chat Completions replies (SSE streams, a plain JSON body, errors, a model list) and golden request bodies for the adapter tests |
| `ai/anthropic/` | Hand-written Anthropic Messages API replies (SSE streams with thinking, tool use, JSON, refusal and error events; a 401 body; two model-list pages) and a golden request body |
| `ai/prompts/` | A sample prompt template with its schemas, a `good/` folder that loads as a library, and `bad_*.md` templates that must be refused (one rule each) |
| `ai/features/` | Per AI feature (`<feature_key>/`): the mock model's hand-written happy-path reply for the current prompt version (`<key>_<version>.json`) and a README saying what household it fits; `photo_answers/` also holds two worksheet images and `handwriting/` one lined page, drawn for Hearth (no real book page, no names), that the vision tests send and compare byte for byte |
| `ai/sessions/` | One stored student-helper conversation per kind (hint tutor, writing coach, word help with read-aloud, practice quiz, dictation) and the guardian's read of each, shared by the API and web viewer tests (see its README) |
| `tutor/` | `crutch.json`: a made-up section of 22 fraction problems (labels, the guardian's key and a student's answer, never problem text), 10 done with a hint (9 right) and 12 without (6 right), for the assisted-flag, C3 and crutch-pattern test (S354) |
