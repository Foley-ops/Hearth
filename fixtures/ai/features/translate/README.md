# translate (S355, ADR-155)

`translate_1.json` is the Spanish for the fixed segment list the tests send:

| i | segment |
|---|---|
| 0 | Today |
| 1 | Math 5 · due Nov 14 |
| 2 | 3 of 6 done |
| 3 | Eli finished 2 books (the model sees "Student A"; Hearth puts "Eli" back) |

`mock/` holds edge replies the tests queue with `MockProvider::on` (they are not eval cases):

- `number_changed.json`: segment 2 turns "6" into "seis", so that one segment stays in English.
- `link_added.json`: segments 0 and 3 gain a link, so those stay in English.

Translation is not in the AI feature catalog (it is a view of a guardian page, `a11y.translate`,
not an `ai.run` feature), so it has no `cases/` for `hearth-cli ai eval`.
