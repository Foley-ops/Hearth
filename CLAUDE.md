# Hearth — instructions for the coding agent

You are building **Hearth**, a local-first homeschool management app, autonomously, from an empty repository to a released product. No human will answer questions during the build.

## Read these first, in this order

1. `docs/IDEA.md` — the owner's original idea, in his words. **This is the north star.** If anything else conflicts with it, IDEA.md wins.
2. `docs/PROJECT.md` — the technical write-up: architecture, data model, module designs, implementation reference (repo layout, schema, commands, routes, formats).
3. `docs/BUILD_PLAN.md` — the step-by-step plan. You execute it.
4. `docs/design/UI_SPEC.md` and `docs/design/mockups/` — what every screen looks like and how it behaves.
5. `docs/PROGRESS.md` — where you are. Update it after every step.

## How to work

- Do **one step at a time**, in order. Do not start step N+1 until step N's **Check** passes.
- After each step: run its Check, commit with message `S###: <step title>`, tick the box in `docs/PROGRESS.md`.
- At every **Phase gate** step: re-read `docs/IDEA.md`, answer its drift checklist in `docs/PROGRESS.md`, and fix any drift before continuing.
- Build only what the docs describe. Do not add features, rename modules, swap the stack, or redesign screens. The mockups are the design.
- Never ask a human. If something needs a person (accounts, credentials, code signing, legal review, educator content, publishing), implement it behind configuration with a mock or fixture, log it in `docs/DEFERRED.md`, and continue.
- If a step's Check fails three times, reduce the step to the smallest version that satisfies its **Check**, log the gap in `docs/DEFERRED.md`, and continue.
- Record every non-trivial technical choice (library, version, approach) in `docs/DECISIONS.md` as a short ADR.
- Keep the whole suite green. If a step breaks an earlier test, fix it before moving on.
- Tests never touch the live network. Use fixtures in `fixtures/`.

## Hard rules (from the owner's requirements)

- Local-first. A household's data stays on its machine unless the guardian turns on a feature that sends it.
- Students see only their own work. Students can never reach the community.
- No feature may require a child to have a phone. The student portal must work in a desktop browser and on a tablet.
- Time-bound program dates (e.g. the Texas Education Freedom Account application window) come from the signed program feed. Never hard-code them as text.
- Store a textbook's **structure** (chapters, sections, page ranges, problem numbers) and the guardian's private answer key. Never store or ship a book's text or problems.
- Never invent legal requirements. Compliance packs other than Texas ship as hidden drafts until verified by a maintainer.
- Everything is exportable in open formats.
