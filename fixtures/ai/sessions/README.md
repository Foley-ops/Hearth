# Helper conversations (S353)

One stored student-helper session per kind, as the helpers write `tutor_session` (ADR-149):
`<kind>.json` holds the `transcript_json` turns (what the student saw) and the `withheld_json`
entries (for the guardian only), plus the row's student, start, end, time used and hints.

`<kind>.guardian.json` is what `tutor.session` returns to the guardian for that row, with the
household's ids replaced by stable names (`id` = the kind, `studentId` = `eli` / `june`,
`assignmentId` = `a1`). The API test `guardian_reads_match_the_web_fixtures` stores each `<kind>.json`
in a test household and compares the guardian's read with the file; the web viewer's tests
(`HelperConversations.test.tsx`) render the same files. Regenerate them after a change to the
guardian's read with `UPDATE_SESSION_FIXTURES=1 cargo test -p hearth-api viewer`, and check the diff.

| Kind | Student | What it shows |
|---|---|---|
| `hint_tutor` | Eli, Section 4.3 | a model hint, a reply blocked for giving the answer (original withheld), a failed call; problem labels |
| `writing_coach` | Eli, Section 4.3 | a model question and a reply blocked as a rewrite |
| `word_help` | June, no assignment | a read-aloud turn, a word with its page sentence and the model's meaning, a meaning blocked for an answer |
| `practice_quiz` | Eli, Section 4.3 | the questions, a dropped question, the quiz key, three answers (right and not), a student's "This looks wrong" |
| `dictation` | Eli, no assignment | two dictated pieces |

All of it is made up for Hearth: no book text or problems, no real names.
