# Start prompt for Addendum 2

Paste this into the coding agent after BUILD_PLAN_2.md is complete:

```text
BUILD_PLAN_2 is finished and v0.8.0 is tagged. Now execute Addendum 2.

Read, in this order: CLAUDE.md, docs/IDEA.md, docs/addendum/IDEA_ADDENDUM.md, docs/addendum2/IDEA_ADDENDUM_2.md, docs/addendum2/README.md, docs/addendum2/COLLEGE_PREP.md, docs/addendum2/UI_SPEC_ADDENDUM_2.md, docs/design/mockups/README_ADDENDUM_2.md and the four mockups it lists, docs/addendum2/BUILD_PLAN_3.md and docs/addendum2/PROGRESS_3.md. IDEA.md, IDEA_ADDENDUM.md and IDEA_ADDENDUM_2.md are the north star; if anything conflicts with them, they win.

The owner said "NO DRIFTING": build R28–R33 exactly as COLLEGE_PREP.md describes and nothing more. Hearth ships no college's requirements, never awards credits or computes a GPA, and subject balance states facts only. New SQL uses `$N` placeholders and never raises a count in `crates/hearth-core/dialect-baseline.txt`.

Execute docs/addendum2/BUILD_PLAN_3.md starting at the "Current step" in docs/addendum2/PROGRESS_3.md (S363 on a fresh start), with the same loop and rules as before: do only the step, make its named tests and scripts/check.sh pass, commit "S###: <title>", tick it in PROGRESS_3.md, set the next current step, and continue without stopping. At every phase gate answer drift questions 1–18. Never ask a question; log anything that needs a person in docs/DEFERRED.md and continue. Tests never touch the live network; use fixtures.

Continue until S386 is complete and v0.8.1 is tagged, then write the final summary in PROGRESS_3.md.
```

Resume prompt:

```text
Resume Addendum 2. Read CLAUDE.md, docs/IDEA.md, docs/addendum/IDEA_ADDENDUM.md, docs/addendum2/IDEA_ADDENDUM_2.md and docs/addendum2/PROGRESS_3.md, then continue docs/addendum2/BUILD_PLAN_3.md from the "Current step", following the same loop and rules. NO DRIFTING. Do not redo completed steps.
```
