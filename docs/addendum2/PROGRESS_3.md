# PROGRESS 3 (Addendum 2)

Update after every step: tick the box, add the commit hash. At each phase gate, answer IDEA.md questions 1–10, IDEA_ADDENDUM.md questions 11–15 and IDEA_ADDENDUM_2.md questions 16–18.

**Current step:** S367

## Starting point (S363)

_The v0.8.0 commit (`git rev-parse "v0.8.0^{commit}"`), the HEAD this plan starts from (with the Addendum 2 docs committed), and the test counts from `CHECK_E2E=1 scripts/check.sh`._

- **v0.8.0:** `git rev-parse "v0.8.0^{commit}"` resolves to `c2d2a29` (c2d2a29f4e9b9f82c0d511e807757968b2a3920f). `docs/addendum/PROGRESS_2.md` has its final summary (S362): BUILD_PLAN_2 complete, S233–S362 ticked.
- **HEAD this plan starts from:** `646e65f` on `main`, four commits after the tag (`2335055` speech jobs leave one CPU free, `bad267e` and `646e65f` CI triggers, ADR-184/185, `0aeae0a` ADR-183 confirmed). The S363 commit adds the Addendum 2 documents (`docs/addendum2/`, `docs/design/mockups/README_ADDENDUM_2.md` and the four mockups) and ADR-186.
- **`CHECK_E2E=1 scripts/check.sh` at `646e65f` (2026-12-01): passes.** Rust: 1,349 tests passed, 1 ignored, 0 failed (fmt and clippy clean). Web: 105 test files, 549 tests. Playwright: 16 specs passed.

## Steps

### Phase 27 — Handoff and subject balance

- [x] S363 · Confirm the starting point
- [x] S364 · Subject areas
- [x] S365 · Subject balance engine
- [x] S366 · Subject balance section
- [ ] S367 · Phase gate 27

### Phase 28 — The high-school record

- [ ] S368 · Record fields
- [ ] S369 · Record files
- [ ] S370 · Course record fields and the College prep badge
- [ ] S371 · Past courses and the course drawer
- [ ] S372 · Credits by area and GPA
- [ ] S373 · Transcript PDF v2 and the course-descriptions PDF
- [ ] S374 · Record export
- [ ] S375 · Phase gate 28

### Phase 29 — College targets

- [ ] S376 · Target tables and commands
- [ ] S377 · Gap engine
- [ ] S378 · The finding helper and the College targets tab
- [ ] S379 · Target form
- [ ] S380 · Gap view
- [ ] S381 · Counts toward
- [ ] S382 · Phase gate 29

### Phase 30 — A child's own goals and release

- [ ] S383 · My goals
- [ ] S384 · Docs
- [ ] S385 · Phase gate 30 and full check
- [ ] S386 · Release v0.9.0

## Phase gate log

```
Gate: S___  Date: ____
1–10 (IDEA.md): yes/no each
11 works with all AI off: yes/no
12 every AI/plugin output goes through guardian approval: yes/no
13 student data to cloud only where enabled, visible in AI log: yes/no
14 charts/trends/flags computed in code, reproducible, with evidence: yes/no
15 plug-ins only through the documented API and approved capabilities: yes/no
16 every college requirement shown was entered by the household with source and date; Hearth ships none: yes/no
17 subject balance informs without prescribing (no default targets, no sibling/norm comparison, no college assumption): yes/no
18 credits, levels and GPA are only the guardian's entries; Hearth totals, never awards: yes/no
Drift-guard tests (COLLEGE_PREP §7.3) passing: list
Portable SQL (sqlite_only_sql_does_not_grow) and CI postgres job: green/red
Notes:
```

## Noticed (not in the current step)

- S364: Hearth has no separate new-subject dialog; a subject is created from the course dialog's "New subject…" option. The Area select (starting at "No area") sits there, beside "New subject name". The bare `?` placeholders ported to `$N` in `courses/mod.rs` lowered the `bare_param` baseline from 1564 to 1554.
- S365: `transcript_entry.area` does not exist until S368 (migration 0048), so `analytics::balance::load` reads transcript lines with no area for now: a line of the year links its course, but its credits reach no area. When S368 adds the column, `balance::LINES_SQL` should select it (the pure `balance()` already sums `LineFact.area` credits).
- S366: the balance rows and drawer show no College prep badge and no "Counts toward" chips yet: `course.college_prep` arrives in S368, `CollegePrepBadge` in S370 and Counts toward in S381; `balance::CourseRef` will need the course's `collegePrep` then. The school-year select lists the current year and those of the five school years before it that have anything recorded (`progress.balance` per year; the engine has no list of years). The Lessons page has no control to add a lesson, so `e2e/balance.spec.ts` creates the Math 5 lesson with `unit.create` / `lesson.create` and marks it done on the Lessons page.
