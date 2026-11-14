# voice_logging fixtures (S348)

`voice_logging_1.json` is the happy-path reply for `packs/ai/prompts/voice_logging.md` version 1:
two activities, as the model would split "We did thirty minutes of fractions and an hour nature walk
with June." (`fixtures/speech/we-did-fractions.wav` says exactly this; `transcripts.json` holds it).

Refs follow the order the context builder hands them out, so they fit the shared test `Kit`
household when the day has one planned block that isn't done:

- `s1` is Eli and `s2` June (students in birthdate order).
- Categories in `categories::list` order: academic first, then the shared defaults by creation, so
  `g1` is Eli's lane, `g2` June's, `g3` Together, `g4` Life skills & outdoor, `g5` Meals,
  `g6` Appointment, `g7` Co-op. The walk points at `g3` (Together), which counts toward attendance.
- `o1` is the only planned occurrence that day not marked done: the case (`cases/typed.json`) and the
  tests create Eli's 45-minute Math block on the household's today, because the Kit's own blocks
  are on a fixed date.

The tests in `crates/hearth-api/src/ai_features/voice_logging.rs` don't rely on this file's refs:
they work out the Together category's ref from `categories::list` order (as the context builder
does) and queue their own replies. Times are words
the parent said ("thirty minutes", "an hour"); code turns them into minutes and checks they were
said. The plan has 45 minutes and the parent said 30, so the case expects three drafts: Math done,
Math's length as said (a move draft), and the walk logged as done.
