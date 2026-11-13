# Start prompt for Addendum 1

Paste this into the coding agent after BUILD_PLAN.md is complete:

```text
The original Hearth build plan is finished. Now execute Addendum 1.

Read, in this order: CLAUDE.md, docs/IDEA.md, docs/addendum/IDEA_ADDENDUM.md, docs/addendum/README.md, docs/addendum/PLUGIN_API.md, docs/addendum/PROGRESS_ANALYTICS.md, docs/addendum/AI_INTEGRATION.md, docs/addendum/UI_SPEC_ADDENDUM.md, docs/addendum/BUILD_PLAN_2.md and docs/addendum/PROGRESS_2.md. IDEA.md and IDEA_ADDENDUM.md are the north star; if anything conflicts with them, they win.

Execute docs/addendum/BUILD_PLAN_2.md starting at the "Current step" in docs/addendum/PROGRESS_2.md (S233 on a fresh start), with the same loop and rules as before: do only the step, make its Check and scripts/check.sh pass, commit "S###: <title>", tick it in PROGRESS_2.md, set the next current step, and continue without stopping. At every phase gate answer drift questions 1–15. Never ask a question; log anything that needs a person in docs/DEFERRED.md and continue. Tests never call a real AI model or the live network; use the mock provider and fixtures.

Continue until S362 is complete and v0.8.0 is tagged, then write the final summary in PROGRESS_2.md.
```

Resume prompt:

```text
Resume Addendum 1. Read CLAUDE.md, docs/IDEA.md, docs/addendum/IDEA_ADDENDUM.md and docs/addendum/PROGRESS_2.md, then continue docs/addendum/BUILD_PLAN_2.md from the "Current step", following the same loop and rules. Do not redo completed steps.
```
