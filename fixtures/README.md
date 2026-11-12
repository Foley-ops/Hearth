# Test fixtures

Tests never touch the live network. Everything a test needs from outside lives here.

| Folder | Contents |
|---|---|
| `households/` | Seeded household data used by core and e2e tests |
| `feeds/` | Program-feed files (`hearth-programs/1`) and signatures made with a test key |
| `html/` | Saved/handwritten HTML pages for the feed watcher's date extraction |
| `packs/` | Content packs, compliance packs and assessment packs for loader tests |
| `structure/` | Textbook structure packs (`hearth-structure/1`) — structure only, never book text |
| `uploads/` | Tiny files for upload tests (`tiny.png`, `tiny.pdf`) |
| `openlibrary/` | Open Library `api/books?jscmd=data` responses by ISBN-13 (metadata only; `key` is a placeholder) |
