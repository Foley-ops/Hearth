# PROGRESS 3 (Addendum 2)

Update after every step: tick the box, add the commit hash. At each phase gate, answer IDEA.md questions 1–10, IDEA_ADDENDUM.md questions 11–15 and IDEA_ADDENDUM_2.md questions 16–18.

**Current step:** none — BUILD_PLAN_3 complete, v0.8.1 tagged

## Final summary (S386)

BUILD_PLAN_3 is complete: S363–S386, every step ticked (each with its commit). The release was built as v0.9.0; on 2026-12-03 the owner chose to ship it as **v0.8.1** instead (ADR-198), so every workspace crate, `web/package.json`, `crates/hearth-desktop/tauri.conf.json`, the README status line and the release notes say 0.8.1. The tag `v0.8.1` is on the rename commit, after the review-fix commit that adds tests for the external-link scheme guard and the release version, counts About me in characters and logs opening attachments in the desktop app in DEFERRED.md. `CHECK_E2E=1 scripts/check.sh` passes at the release commit (2026-12-02): Rust 1,418 passed, 1 ignored, 0 failed (fmt and clippy clean); web 112 files, 641 tests; Playwright 20 specs. CI for S385 (`a30efda`, run 46992068319: postgres, check, docker and e2e on three OSes) is green.

**What was built in Addendum 2 (v0.8.0 → v0.8.1)**
- **Phase 27, subject balance (R28):** ten fixed subject areas set by the guardian per subject (never guessed); `progress.balance` counts lessons, assignments, linked time and credits per area from course links for one child and one school year (August–July), facts only; the Subject balance section on Progress with its evidence drawer.
- **Phase 28, the high-school record (R29, R31, R33):** record fields on transcript lines and courses (area, level, where taken, provider, completed, counts for high school, College prep, lab, description, syllabus, materials, files); past courses; credits by area and the GPA as typed; transcript PDF v2 and the course-descriptions PDF; the record export zip.
- **Phase 29, college targets (R30, R31):** target tables shaped like the Common Data Set's C5 with a source and date on every target; the gap engine with evidence for every cell; the "Find a college's requirements" helper (search links only, nothing fetched, nothing shipped); the target form; the gap view; Counts toward links for guardians.
- **Phase 30, a child's own goals and release (R32):** About me in the student portal, readable by the guardian only; user guide §14, privacy notes, DEFERRED rows and ADR-186–ADR-197; phase gate 30's desktop fix (links opened in a new window go to the system browser, ADR-197); v0.8.1.

**Added to DEFERRED.md in Addendum 2:** a reviewer's check of the helper's wording, the release default search site, areas on plugin courses (Plugin API v1.1), Word documents as attachments, and a hand check of external links in the macOS and Linux desktop builds.

**Release tags:** v0.8.0 (`c2d2a29`), v0.8.1 (the rename commit after S386; pushed on 2026-12-03 at the owner's request, which starts `release.yml`).

**After the release (2026-12-03, owner's request, not a plan step):** attached files open in the desktop app (ADR-199, labelled S387 in the code). It replaces the DEFERRED row "Opening attached files in the desktop app"; the macOS and Linux hand check is the new row.

## Starting point (S363)

_The v0.8.0 commit (`git rev-parse "v0.8.0^{commit}"`), the HEAD this plan starts from (with the Addendum 2 docs committed), and the test counts from `CHECK_E2E=1 scripts/check.sh`._

- **v0.8.0:** `git rev-parse "v0.8.0^{commit}"` resolves to `c2d2a29` (c2d2a29f4e9b9f82c0d511e807757968b2a3920f). `docs/addendum/PROGRESS_2.md` has its final summary (S362): BUILD_PLAN_2 complete, S233–S362 ticked.
- **HEAD this plan starts from:** `646e65f` on `main`, four commits after the tag (`2335055` speech jobs leave one CPU free, `bad267e` and `646e65f` CI triggers, ADR-184/185, `0aeae0a` ADR-183 confirmed). The S363 commit adds the Addendum 2 documents (`docs/addendum2/`, `docs/design/mockups/README_ADDENDUM_2.md` and the four mockups) and ADR-186.
- **`CHECK_E2E=1 scripts/check.sh` at `646e65f` (2026-12-01): passes.** Rust: 1,349 tests passed, 1 ignored, 0 failed (fmt and clippy clean). Web: 105 test files, 549 tests. Playwright: 16 specs passed.

## Steps

### Phase 27 — Handoff and subject balance

- [x] S363 · Confirm the starting point — aed6371
- [x] S364 · Subject areas — 80cc8dd
- [x] S365 · Subject balance engine — 8821b72
- [x] S366 · Subject balance section — bbf719a
- [x] S367 · Phase gate 27 — 02ba325

### Phase 28 — The high-school record

- [x] S368 · Record fields — 7346db7
- [x] S369 · Record files — 7b0b08c
- [x] S370 · Course record fields and the College prep badge — 83677ae
- [x] S371 · Past courses and the course drawer — 23df899
- [x] S372 · Credits by area and GPA — 9531098
- [x] S373 · Transcript PDF v2 and the course-descriptions PDF — 5064650
- [x] S374 · Record export — e9186a0
- [x] S375 · Phase gate 28 — b3d500e

### Phase 29 — College targets

- [x] S376 · Target tables and commands — 8521fde
- [x] S377 · Gap engine — 10b026f
- [x] S378 · The finding helper and the College targets tab — c026de0
- [x] S379 · Target form — def81ae
- [x] S380 · Gap view — 5d55344
- [x] S381 · Counts toward — 6e24153
- [x] S382 · Phase gate 29 — 671d909

### Phase 30 — A child's own goals and release

- [x] S383 · My goals — 64d8df5
- [x] S384 · Docs — 3ca1f1b
- [x] S385 · Phase gate 30 and full check — a30efda
- [x] S386 · Release v0.8.1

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

```
Gate: S367  Date: 2026-12-01
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R33 / non-negotiables: yes
10 everything exportable: yes
11 works with all AI off: yes
12 every AI/plugin output goes through guardian approval: yes
13 student data to cloud only where enabled, visible in AI log: yes
14 charts/trends/flags computed in code, reproducible, with evidence: yes
15 plug-ins only through the documented API and approved capabilities: yes
16 every college requirement shown was entered by the household with source and date; Hearth ships none: yes
17 subject balance informs without prescribing (no default targets, no sibling/norm comparison, no college assumption): yes
18 credits, levels and GPA are only the guardian's entries; Hearth totals, never awards: yes
Drift-guard tests (COLLEGE_PREP §7.3) passing: analytics::balance::tests::facts_only; web SubjectBalance.test.tsx "uses no warning colours" (the others in §7.3 arrive in S368–S383)
Portable SQL (sqlite_only_sql_does_not_grow) and CI postgres job: green (sqlite_only_sql_does_not_grow passes; CI run 46773991772 for S366 bbf719a: postgres, check, docker and e2e on ubuntu, macOS and Windows all green)
Notes:
Phase 27 (S363–S366: subject areas, the balance engine, the Subject balance section) checked against IDEA.md, IDEA_ADDENDUM.md and IDEA_ADDENDUM_2.md. `CHECK_E2E=1 scripts/check.sh` passes: Rust 1,360 passed, 1 ignored, 0 failed (fmt and clippy clean); web 106 files, 558 tests; Playwright 17 specs. No drift found, nothing changed in code.
- 1–2: nothing new reaches the network; `progress.balance` reads only the local database.
- 3: `progress.balance` is guardian-only (matrix `[A, D, D, D]`, like `progress.summary`); `subject.list`/`subject.update` keep their rows. The section is only on the guardian `/progress` page, not the student's.
- 4–7: no student surface, schedule, program date or textbook content changed.
- 8: the section follows `SubjectBalance.dc.html` (headings, subtitle, year select, measure switch, columns, notes, "What counts here?" text word for word, drawer with groups and rule sentence, Esc closes); the College prep badge in the rows waits for S370 as planned (Noticed, S366). Settings → Courses has the Subjects card and note of UI_SPEC_ADDENDUM_2 §1.
- 9: subject areas and balance trace to R28.
- 10: `subject.area` exports with the subject table (export reads every column); the balance is computed, not stored.
- 11–13: no AI action in the section; nothing goes to a model.
- 14: every number is computed in `analytics::balance` from stored rows; the drawer lists every course, lesson, assignment, done occurrence and line counted, with the rule sentence.
- 15: no plug-in or MCP path reaches areas or `progress.balance`; Plugin API v1 is unchanged.
- 16: no college tables, packs, feed entries or seed rows exist; nothing college-related was built in Phase 27.
- 17: rows are in vocabulary order; one neutral bar colour (`#9FB2EA` on `#EEF0F3`); `Balance` has no target, flag, severity, threshold or norm; the empty-areas line is grey text; no sibling view. The demo seed leaves every subject's area empty (never guessed).
- 18: the balance only sums `transcript_entry.credits` as the guardian typed them; nothing awards or converts hours to credits.
```

```
Gate: S375  Date: 2026-12-02
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes (after the fix below)
9 every feature traces to R1–R33 / non-negotiables: yes
10 everything exportable: yes
11 works with all AI off: yes
12 every AI/plugin output goes through guardian approval: yes
13 student data to cloud only where enabled, visible in AI log: yes
14 charts/trends/flags computed in code, reproducible, with evidence: yes
15 plug-ins only through the documented API and approved capabilities: yes
16 every college requirement shown was entered by the household with source and date; Hearth ships none: yes
17 subject balance informs without prescribing (no default targets, no sibling/norm comparison, no college assumption): yes
18 credits, levels and GPA are only the guardian's entries; Hearth totals, never awards: yes
Drift-guard tests (COLLEGE_PREP §7.3) passing: grading::transcript::tests::credits_stay_the_guardians; grading::transcript::tests::gpa_is_stored_as_typed; analytics::balance::tests::facts_only; web SubjectBalance.test.tsx "uses no warning colours" (the college::*, seed::tests::demo_has_no_college_rows and AboutMe tests arrive in S376–S383)
Portable SQL (sqlite_only_sql_does_not_grow) and CI postgres job: green (sqlite_only_sql_does_not_grow passes; CI run 46873305372 for S374 e9186a0: postgres, check, docker and e2e on ubuntu, macOS and Windows all green; the S375 commit's run is checked before the step is reported done)
Notes:
Phase 28 (S368–S374: record fields, record files, course record fields and the College prep badge, past courses and the course drawer, credits by area and GPA, transcript PDF v2 and the course-descriptions PDF, the record export) checked against IDEA.md, IDEA_ADDENDUM.md and IDEA_ADDENDUM_2.md. `CHECK_E2E=1 scripts/check.sh` passes: Rust 1,389 passed, 1 ignored, 0 failed (fmt and clippy clean); web 107 files, 580 tests; Playwright 18 specs.
- Record tab against `Transcript.dc.html` (screenshots at 1440 px and 390 px with three lines, the GPA texts and the Chemistry drawer open): header (breadcrumb, H1, grade label, "High-school courses only", Export record, Build transcript PDF), the two record cards, the filter pills, Add this year's courses / Add a past course, the year cards with the eight columns, College prep badge and "Syllabus" / "n files" markers, and the drawer (subtitle, fields, the four ticks with Lab science for Science only, the three text areas with counters, Files, Save / Delete line) match. One drift fixed: each year card's summary ("High school: 2 credits earned" / "No high-school credits") sat on its own line under the heading; the mockup puts it beside the heading at 13 px, so it is now in the card's head (`TranscriptPage.test.tsx` "years, edits, fill and Build PDF" asserts it sits in the head of its year's heading). The tab bar (S378) and Counts toward chips and drawer field (S381) come later as planned; the "Course descriptions (AI)" button and the page's intro line predate Addendum 2 and stay (UI_SPEC_ADDENDUM_2 §3: the AI draft is unchanged).
- 1–2: the record, its files and the export are local; `transcript.pdf`, `transcript.descriptionsPdf` and `transcript.export` build files in memory and send them only to the browser that asked.
- 3: `transcript.*` and the record files are adults-only (matrix `[A, A, D, D]` to read, `[A, D, D, D]` to write); a student reaches neither the transcript, the record files nor `course.get`; `isolation::tests::no_cross_household_reads_or_writes` and the export scope test cover B's lines and files.
- 4: the only student-visible change is the College prep badge on My grades (S370), a plain web badge.
- 5–7: no schedule or program date changed; syllabus, description and materials are the household's own text about its course (titles of books it used), never a book's text or problems.
- 8: see above.
- 9: record fields, files, past courses, credits by area, GPA texts and the College prep tag trace to R29 and R31; the PDFs and the export to R33.
- 10: the record export is a zip of `record.json`, `record.csv`, the transcript PDF, the course-descriptions PDF and every attached file; the household export carries the new columns and record files.
- 11–13: the AI "Course descriptions" draft is unchanged (drafts inbox, guardian pastes); nothing new goes to a model.
- 14: the credits-by-area totals, year summaries and "aren't counted" count are sums in code over stored lines.
- 15: no plug-in or MCP path reaches the record; Plugin API v1 is unchanged.
- 16: no college tables, requirement sets, packs, feed entries or seed rows exist yet; "Counts toward" is not built yet.
- 17: Phase 28 did not change the balance except to read line areas and carry the College prep tag; no target, flag or colour was added.
- 18: credits are stored and printed exactly as entered (`credits_stay_the_guardians`); the GPA, its scale and the grading scale are free texts stored and printed byte for byte (`gpa_is_stored_as_typed`); nothing computes a GPA, converts hours to credits or awards a credit.
```

```
Gate: S382  Date: 2026-12-02
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes
9 every feature traces to R1–R33 / non-negotiables: yes
10 everything exportable: yes
11 works with all AI off: yes
12 every AI/plugin output goes through guardian approval: yes
13 student data to cloud only where enabled, visible in AI log: yes
14 charts/trends/flags computed in code, reproducible, with evidence: yes
15 plug-ins only through the documented API and approved capabilities: yes
16 every college requirement shown was entered by the household with source and date; Hearth ships none: yes
17 subject balance informs without prescribing (no default targets, no sibling/norm comparison, no college assumption): yes
18 credits, levels and GPA are only the guardian's entries; Hearth totals, never awards: yes
Drift-guard tests (COLLEGE_PREP §7.3) passing: college::tests::ships_no_requirements; seed::tests::demo_has_no_college_rows; college::tests::target_needs_source_and_date; analytics::balance::tests::facts_only; web SubjectBalance.test.tsx "uses no warning colours"; grading::transcript::tests::credits_stay_the_guardians; grading::transcript::tests::gpa_is_stored_as_typed; college::tests::gaps_never_read_a_score; also college::gaps::tests::cells (web AboutMe.test.tsx arrives in S383)
Portable SQL (sqlite_only_sql_does_not_grow) and CI postgres job: green (sqlite_only_sql_does_not_grow passes; CI run 46945745214 for S381 6e24153: postgres, check, docker and e2e on ubuntu, macOS and Windows all green; the S382 commit's run is checked before the step is reported done)
Notes:
Phase 29 (S376–S381: target tables and commands, the gap engine, the finding helper and the College targets tab, the target form, the gap view, Counts toward) checked against IDEA.md, IDEA_ADDENDUM.md and IDEA_ADDENDUM_2.md. `CHECK_E2E=1 scripts/check.sh` passes: Rust 1,406 passed, 1 ignored, 0 failed (fmt and clippy clean); web 111 files, 632 tests; Playwright 19 specs. No drift found, nothing changed in code.
- 8: the College targets tab compared with `CollegeTargets.dc.html` at 1440, 820 and 390 px (a scratch Playwright script, not committed: Rowan with English, Math, Science, Social studies, World language and Arts lines, two targets, one checked more than a year ago, the English and SAT or ACT drawers open, the Edit form). The tab bar; the "Find a college’s requirements" card (Show / Hide, College name, the three steps and the footer word for word, Search the web and Find its Common Data Set only once a name is typed, Copy search text); the "<Name>’s targets" card with Add a target; the column heads (name, term · CDS year, "Checked <date> · source · Edit", the grey stale line); the Areas · Courses · Tests · Documents · Notes groups with Lab science indented under Science and the total last; "—" for an empty cell; the four-colour palette with the chosen cell outlined; the still-to-go line; the evidence drawer beside the grid (below it at tablet and phone width) with the as-entered line, source and date, Counted / Not counted and the sentence; the test drawer's Link a result with the "Scores aren’t shown here" hint; and the full-width Edit target card (target fields, Units by area shaped like C5 with its helper text, Specific courses, Tests, Documents asked for with Name shortcuts, Notes, Save target / Delete target) all match. The differences already recorded under Noticed stand (S379: editable list rows with Remove; S380: the Counted heading only on area, total and course rows). At phone width the grid scrolls sideways inside its card, as the mockup's `overflow-x: auto` table does.
- 1–2: nothing in Phase 29 reaches the network; the two search links are plain links the guardian opens in the browser, and Hearth fetches nothing (ADR-189).
- 3: every `college.*` command is guardian-only (matrix `[A, D, D, D]`); a co-teacher gets the Record with no tab bar; no student screen or command reaches targets, links or Counts toward chips.
- 4: no student surface changed in Phase 29.
- 5–7: no schedule, program date or textbook content changed.
- 9: targets, the helper, the gap view and Counts toward trace to R30 and R31.
- 10: the college tables export with the household (`export::tests::addendum_2_tables_export_and_scope`).
- 11–13: no AI touches targets; nothing goes to a model or an AI app.
- 14: every cell is computed in `college::gaps` from stored rows and links, with its evidence and sentence.
- 15: no plug-in content kind, Plugin API change or MCP exposure for the college commands.
- 16: Hearth ships no college requirement (no pack, content kind, feed entry, feedwatch source or seed row: `ships_no_requirements`, `demo_has_no_college_rows`); every target needs a source address and a date checked, and a row without its own carries the target's (`target_needs_source_and_date`); the helper only says where to look.
- 17: the balance changed only by the Counts toward chips in its drawer (guardians only); targets appear only on the College targets tab the guardian opens; amber is used only for a row the guardian entered as required; no years-left count, odds or advice.
- 18: the gap view sums the guardian's credits as entered; tests are linked by name and date and a score is never read (`gaps_never_read_a_score`); no GPA, level or credit is computed.
```

```
Gate: S385  Date: 2026-12-02
1 offline ok: yes
2 data local unless guardian enabled sync: yes
3 students blocked from siblings/guardian data: yes
4 every student feature works in browser + tablet, no phone: yes
5 schedule changes by drag and drop, undoable: yes
6 program dates from feed/pack with source + last checked: yes
7 no textbook text or problems stored or shipped: yes
8 screens match mockups: yes (after the desktop fix below)
9 every feature traces to R1–R33 / non-negotiables: yes
10 everything exportable: yes
11 works with all AI off: yes
12 every AI/plugin output goes through guardian approval: yes
13 student data to cloud only where enabled, visible in AI log: yes
14 charts/trends/flags computed in code, reproducible, with evidence: yes
15 plug-ins only through the documented API and approved capabilities: yes
16 every college requirement shown was entered by the household with source and date; Hearth ships none: yes
17 subject balance informs without prescribing (no default targets, no sibling/norm comparison, no college assumption): yes
18 credits, levels and GPA are only the guardian's entries; Hearth totals, never awards: yes
Drift-guard tests (COLLEGE_PREP §7.3) passing: college::tests::ships_no_requirements; seed::tests::demo_has_no_college_rows; college::tests::target_needs_source_and_date; analytics::balance::tests::facts_only; web SubjectBalance.test.tsx "uses no warning colours"; web AboutMe.test.tsx "accepts any path and requires nothing"; grading::transcript::tests::credits_stay_the_guardians; grading::transcript::tests::gpa_is_stored_as_typed; college::tests::gaps_never_read_a_score (all of §7.3)
Portable SQL (sqlite_only_sql_does_not_grow) and CI postgres job: green (sqlite_only_sql_does_not_grow passes; CI run 46986714476 for S384 3ca1f1b: postgres, check, docker and e2e on ubuntu, macOS and Windows all green; the S385 commit's run is checked before the step is reported done)
Notes:
The whole addendum (Phases 27–30, S363–S384: subject areas and balance, the high-school record, college targets, a child's own goals, the docs) checked against IDEA.md, IDEA_ADDENDUM.md and IDEA_ADDENDUM_2.md. `CHECK_E2E=1 scripts/check.sh` passes: Rust 1,418 passed, 1 ignored, 0 failed (fmt and clippy clean); web 112 files, 641 tests; Playwright 20 specs.
- 8, browser: every new or changed screen compared with its mockup at 1440 px (desktop) and 820 px (tablet) in Chromium (a scratch Playwright spec, not committed: Eli's and June's About me, Settings → Students with Eli's goals and June's "hasn’t written any goals yet", Settings → Courses → Subjects with three areas, Progress → Subject balance and its drawer, Rowan's Record with three past English lines and Algebra II and a line's drawer, the College targets helper with a name typed, the target form, the grid and a test cell's drawer). About me (`StudentGoals.dc.html`, student view): H1, My goals card, the line above the fields, both labels, placeholders and counters, Save with "Saved just now" in green, the grey footer note; on a tablet the top bar wraps as the portal's does and the card fills the width; June's younger layout uses the larger type with Back to my day. Settings → Students (guardian view): "Goals, in Eli’s words" with Colleges and After school quoted and "Written Dec 2, 2026 · only Eli can change this", June's empty line, no edit control; the block sits inside the existing student row (UI_SPEC_ADDENDUM_2 §7: "Nothing else on the card changes"), white on the row's grey where the mockup's card is white with a grey block, so the block stays visible. The Phase 27–29 screens match as recorded at S367, S375 and S382; at 820 px the record's year tables scroll sideways inside their cards (the mockup's `min-width: 720px` table in `overflow-x: auto`) and the drawers wrap below the content (the mockup's `flex: 1 1 360px` aside).
- 8, desktop app: a desktop build from this tree (`cargo build -p hearth-desktop --features tauri/custom-protocol`, demo seed in a scratch data folder) was driven over WebView2's DevTools port: Progress, Settings → Students, Eli's Record and the College targets helper at 1440 and 820 px render as in the browser (WebView2 is the same Chromium engine). **Drift fixed:** with `HEARTH_COLLEGE_SEARCH_URL` pointed at a local listener, clicking **Search the web** and **Find its Common Data Set** did nothing at all (no request, no window; Tauri drops a new-window request without a handler), so neither the search links nor the Compliance page's source links opened in the system browser as COLLEGE_PREP §4.1 says. Now the main window's `on_new_window` handler (`hearth-desktop/src/external.rs`, ADR-197) hands an outside `http(s)` address to the system's opener and denies the window; rerun, the listener received both searches from the system browser (a Chrome user agent, not WebView2's) and the app window stayed on the tab. `external::tests` pin which addresses go out (the search links and a Compliance source do; the app's own pages, `file:`, `javascript:`, `mailto:`, `data:` and `about:` don't) and that the address is one argument to the opener. macOS and Linux run the same handler but were not clicked by hand: logged in `docs/DEFERRED.md`.
- 1–2: nothing in the addendum reaches the network; the search links are links the guardian clicks, opened by the system browser; Hearth fetches nothing (ADR-189).
- 3: `goals.mine` / `goals.setMine` are keyed by the student's own session (matrix `[D, D, A, A]`), `goals.get` is guardian-only; `transcript.*`, `college.*` and `progress.balance` stay adults- or guardian-only as recorded at S367–S382; students never reach the community.
- 4: About me works on a desktop browser and a tablet (`e2e/goals.spec.ts` at 1440 and 820); no student feature needs a phone (the phone tab bar is unchanged, as UI_SPEC_ADDENDUM_2 §6 says).
- 5–7: no schedule, program date or textbook content changed in the addendum.
- 9: R28 balance, R29 record, R30 targets, R31 College prep and Counts toward, R32 goals, R33 export; the desktop link fix serves COLLEGE_PREP §4.1.
- 10: every Addendum 2 table exports with the household (`export::tests::addendum_2_tables_export_and_scope`); the record export is its own zip (S374).
- 11–13: goals reach no AI feature, report, record export or AI app (`addendum_2_text_never_reaches_an_ai_app`); no new AI path.
- 14: balance, credits by area and gaps are computed in code from stored rows, each with its evidence.
- 15: Plugin API v1 and MCP are unchanged; no new command is exposed to plug-ins or AI apps.
- 16–18: as at S382; About me asks nothing about college and requires nothing (`AboutMe.test.tsx` "accepts any path and requires nothing"); nothing computes a GPA, level or credit.
```

## Noticed (not in the current step)

- S364: Hearth has no separate new-subject dialog; a subject is created from the course dialog's "New subject…" option. The Area select (starting at "No area") sits there, beside "New subject name". The bare `?` placeholders ported to `$N` in `courses/mod.rs` lowered the `bare_param` baseline from 1564 to 1554.
- S365: `transcript_entry.area` does not exist until S368 (migration 0048), so `analytics::balance::load` reads transcript lines with no area for now: a line of the year links its course, but its credits reach no area. When S368 adds the column, `balance::LINES_SQL` should select it (the pure `balance()` already sums `LineFact.area` credits). Done in S368 (`analytics::balance::tests::load_reads_line_areas`).
- S366: the balance rows and drawer show no College prep badge and no "Counts toward" chips yet: `course.college_prep` arrives in S368, `CollegePrepBadge` in S370 and Counts toward in S381; `balance::CourseRef` will need the course's `collegePrep` then. The school-year select lists the current year and those of the five school years before it that have anything recorded (`progress.balance` per year; the engine has no list of years). The Lessons page has no control to add a lesson, so `e2e/balance.spec.ts` creates the Math 5 lesson with `unit.create` / `lesson.create` and marks it done on the Lessons page.
- S368: `courses::get` now returns the `CourseRecord` (row plus description, syllabus and materials; guardians only) as COLLEGE_PREP §6 says, so the old household-scoped lookup that returns a list-row `Course` is `courses::find`; its callers were renamed, nothing else changed. On `transcript.upsert` and `course.update` a nullable record field (area, level, where taken) left out keeps the stored value and sent as `null` clears it (the same rule as `prefs`' `translateTo`). New flags are bound as integers so the `$N` statements also run on Postgres (`rewritten_statements_run_on_postgres` now writes a course, a filled line's copied fields, a past line and an edit with them). Porting the touched statements to `$N` lowered the `bare_param` baseline from 1554 to 1515.
- S368: the provider name has no length limit in COLLEGE_PREP §3.1, so none is enforced; the web course dialog and transcript page don't send the new fields until S370 and S371 (absent fields keep their stored values meanwhile).
- S369: opening a record file (`attachments::get`, which `GET /api/attachment/{id}` uses) follows listing: any adult of the household, never a student. Deleting a transcript line deletes its attachment rows in the same transaction and leaves the blobs (content-addressed, as for every attachment). The Kit's high-school line is a past course (`course_id` NULL, 2025–26, Mathematics, counts for high school, 1 credit) with `tiny.pdf`; the Math 5 syllabus text is `testkit::MATH5_SYLLABUS`, an isolation name marker. `export::tests::addendum_2_tables_export_and_scope` also checks that B's file is not in A's zip. Porting `transcript::delete` to `$N` lowered the `bare_param` baseline from 1515 to 1513.
- S370: the Lessons page's course list is a select, whose options can't hold a pill, so the College prep badge sits beside the select while a tagged course is chosen and after the course title on each lesson card. The course dialog's Files list needs a saved course to attach to, so a new course shows no Files until it is saved. Until `course.get` answers, the three text areas are disabled and a save leaves the texts out (stored values kept). `balance::CourseRef` carries `collegePrep` (done, as S366 noted): the Subject balance table and drawer show the badge (`analytics::balance::tests::course_refs_carry_the_college_prep_tag`, `SubjectBalance.test.tsx` "shows the College prep badge on tagged courses in the table and the drawer"); Counts toward chips stay for S381. Porting the coverage query to `$N` lowered the `bare_param` baseline from 1513 to 1512.
- S371: the "Syllabus" / "2 files" markers need each line's file count, which `transcript.list` did not carry, so it now also returns `fileCounts` (`transcript::file_counts`: a line's own files plus its course's, what the drawer's Files and "From the course" lists show; any adult, like listing files; `grading::transcript::tests::file_counts_cover_the_line_and_its_course`). The year card's "Credits this year" line became the mockup's summary ("High school: 1 credit earned · 1 credit in progress" / "No high-school credits"), and the old per-row Remove button is the drawer's **Delete line**. The Files list of the course dialog is now the shared `web/src/components/RecordFiles.tsx`, also used by the drawer (unchanged behaviour). "Add a past course" leaves Grade out (it is not among the drawer's fields). Fixed in the Phase 28 follow-up: `transcript::upsert` gives a line sent with no grade label the student's current one, so the dialog now sends the label of a line of that school year already on the record, or an empty label, and a past year never takes the current label (the current year keeps the server's default); a year whose label is empty is headed by the year alone on the record and the PDF (`TranscriptPage.test.tsx` "a past course takes the grade label of its year on the record, never the current one", `grading::transcript::tests::a_past_line_never_takes_the_current_grade_label`). The tab bar comes in S378, Export record and "High-school courses only" in S374, the credits-by-area and GPA cards in S372, Counts toward in S381.
- S372: COLLEGE_PREP §3.5 gives `credits_by_area` a `Vec<AreaCredits>` result "plus" the totals and the `not_high_school` count, so it returns a `CreditsByArea` holding `areas` (areas with a high-school line, in vocabulary order, "No area" last; `labEarned` / `labInProgress` set for Science only) with `totalEarned`, `totalInProgress` and `notHighSchool`. `transcript.list` is now built by `transcript::listing` (same keys as before plus `creditsByArea` and `meta`); `meta` is null until the guardian saves one, so the listing holds no "gpa" text at all before then. `transcript.setMeta` stores the three texts untrimmed (byte for byte) with no length limit (§3.4 names none). On the Record tab the GPA fields save on leaving a field (the mockup has no Save button) and are read-only for a co-teacher; the Science row reads "· of which lab 2" (UI_SPEC_ADDENDUM_2 §3 wording, the mockup's separator). The PDF still prints no GPA until S373.
- S373: the seven-column year table didn't fit the PDF writer's truncating `Doc::table` without cutting titles short, and §3.6 says a title is never changed, so `pdf::Doc` gained `table_wrapped` (cells wrap onto more lines; only one word too long for its column is cut) and the year tables use it. Where prints the place label with the provider's name under it for a non-home line ("Dual enrollment" / "Lone Star College", as the record's "Dual enrollment · …"); a home line prints "Home" and no provider. "Credits this year" now adds only that year's completed lines, like "Total credits". The credits-by-area table prints when a printed line counts for high school; the GPA line prints only when a GPA was typed ("GPA: 3.71 (unweighted, 4.0 scale), as reported by the home educator", without the brackets when no scale was typed) and "Grading scale" only when one was. `transcript::pdf` keeps its signature (hsOnly at its default, so `transcript_fills_edits_and_renders_by_year` changed only as the plan says); `transcript::pdf_with` takes `hs_only`. The course-descriptions PDF lists a line's facts on one line (school year · area · level · where, provider · credits), then each of Description, Materials and Syllabus that has text, then "Files" with the names of the line's files and its course's; with no high-school line it says "No high-school courses on the transcript yet." The web Record tab still calls `transcript.pdf` with no `hsOnly` (default) until the "High-school courses only" checkbox comes in S374; no button calls `transcript.descriptionsPdf` yet (S374's Export record bundles it).
- S374: COLLEGE_PREP §3.7 applies "High-school courses only" to the zip's `transcript.pdf` only ("v2, hsOnly as chosen"), so `record.json`, `record.csv` and `files/` carry every line, each with its `countsForHs` flag; `course-descriptions.pdf` is the high-school lines, as in S373. The web sends the checkbox's value as `hsOnly` with both **Build transcript PDF** and **Export record** (on by default when any line counts for high school, as `transcript.pdf`'s default). `record.json`'s `student` is the name, birthdate and grade label; `creditsByArea` is the §3.5 area list. `record.csv` names its columns as the database does (`school_year`, `title`, `final_grade`, `credits`, then the §3.1 columns in table order), with 0/1 flags and credits as entered. Zip path segments also replace the characters Windows can't hold in a name (`: * ? " < > |`) and drop trailing dots and spaces, so the zip unpacks on Windows; two lines with the same year and title get folders "… (2)", and a file with no name is "Unnamed file.<ext>".
- S375: a co-teacher saw the Record's inline Final grade and Credits inputs, the Completed / High school ticks, the drawer's Save and the Add buttons, though `transcript.upsert`, `transcript.fill` and `transcript.delete` are guardian-only (they answered with an error toast). Fixed in the Phase 28 follow-up: for a co-teacher the Record is read-only like the GPA card (S372): final grades and credits show as text, the ticks and the drawer's fields are disabled, and there is no Save, Delete line, file upload or remove, Add this year's courses or Add a past course; Build transcript PDF and Export record stay (`transcript.pdf` / `transcript.export` are Adult, matrix `[A, A, D, D]`). `TranscriptPage.test.tsx` "a co-teacher sees the record read-only; a guardian can edit it".
- S376: `college::save` drops area and total rows whose Required and Recommended are both empty (COLLEGE_PREP §4.2 "is not saved"), refuses a kept row whose id belongs to another target or whose kind changes, and refuses moving a target to another child. A course row's policy is Required or Recommended and a test row's Required, Optional or Not considered (§4.2); other rows carry none. `college::link` also refuses a link that doesn't fit the row: a result only on a test row, a line or course only on an area or course row (the S380/S381 multi-selects should offer only those). `college.unlink` returns `{ok, removed}` and is a no-op for a link that isn't there. Each target and row is checked against today in the household's time zone (`college.save`). Two rows for the same area (or two totals) on one target are refused. `db::dialect::tests::rewritten_statements_run_on_postgres` now also writes a requirement row and links of each kind twice (one row each, ON CONFLICT DO NOTHING on the partial indexes). The Kit's target is "Sample State University" with the Math area row (`$ELI_REQ`, Eli's Algebra I line linked), an "Algebra I" course row (Math 5 linked) and an "SAT or ACT" test row.
- S377: `college::gaps::gaps` takes the child's lines as `LineFact` (all of them, so a line not ticked "Counts for high school" can be listed as "Not counted: not marked as high school") and the links as `LinkFact`, which carries a linked course's title for "Linked course, no transcript line yet"; otherwise the signature is §4.4's. `college.gaps` returns `{targets: [TargetGaps]}`, one per target in order: each cell has `state` (snake_case, §4.4), `required` (the palette needs it for `not_linked` / `none_recorded`), the grid `text`, the grey `recommended` line, and `evidence` (effective source and date checked, `counted` with `via` matched / line / course, `notCounted` with its reason, linked `results` by name and date, the `sentence`). The target's notes give a `notes` cell (check by hand) only when there are notes. The engine also returns `stale` (date checked more than 12 months before today in the household's time zone) and the still-to-go list and sentence, which S380 shows. Texts follow the mockup's `R` table and UI_SPEC_ADDENDUM_2 §4 ("Met · 4 of 4", "3 of 3 with 1 in progress", "Short 1 · 2 + 1 in progress of 4", "Recommended · 0.5 of 1", a required row's grey line "Recommended 4 · 3 with in progress" / "Recommended 3 · 2 so far", "In progress · Algebra II (2026–27)", "Recorded · SAT Oct 4, 2026"). A course row met by a completed linked line reads "Met · <title> (<year>)" (the mockup has no met course).
- S378: `college.list` carries `searchUrl` beside the listing (`commands::college::tests::list_carries_the_configured_search_url`); `HEARTH_COLLEGE_SEARCH_URL` overrides it like every key. The tab bar is the shared `Tabs` with a `tabs-underline` class (arrow keys move between tabs); choosing Record drops `?tab`, College targets sets `?tab=targets`; a co-teacher at `?tab=targets` gets the Record. The record's header actions (High-school courses only, Export record, Build transcript PDF, Course descriptions (AI)) show on the Record tab only, as `CollegeTargets.dc.html` has none. The helper's copy uses the mockup's typographic apostrophes (’) for the spec's straight ones; the words are the same. **Copy search text** copies "<college> homeschool admission requirements" (the Search the web text) and is disabled until a name is typed; it stays when `searchUrl` is empty. **Add a target** shows but opens nothing until the form arrives in S379; with targets, the tab shows the collapsed helper and an empty "<Name>'s targets" card with Add a target until the grid arrives in S380. The two COLLEGE_PREP §8 items (helper wording, default search provider) are logged in `docs/DEFERRED.md`.
- S379: COLLEGE_PREP §4.2 limits both C5 columns to 0–8 on every row, and `college::validate` (S376) refuses more on the total too, so the form refuses a "Total academic units" above 8 inline like any row; the mockup's sample total of 16 can't be entered. Left as the spec says; if the owner wants totals above 8 (C5 totals are often 16–24), the limit changes in `college::check_units` and the form's `MAX_UNITS` together. **Resolved in the Phase 29 follow-up (ADR-191):** the Total academic units row takes empty or 0–40 and every other C5 row empty or 0–8, both in steps of 0.5 and as plain decimals in the form; `college::check_units`, the form's `unitsError` (inline text naming the row's maximum), migration 0049's CHECKs and COLLEGE_PREP §4.2 and §6 say so (`college::tests::units_limits_and_half_steps`, `TargetForm.test.tsx` "the total row takes 0 to 40 and says so" and "units are plain decimals in steps of 0.5"). The "Name shortcuts" chips leave out names already on a document row (the mockup shows only the ones not yet in the list); a chip adds a row with that name and Ready unticked. Course, test and document rows have a **Remove** link (the mockup shows none, but a row has to be removable to edit a list); a list row left without a name and a C5 row with both columns empty are not sent. "Same source" opens to the target's address and date; a row whose source is left equal to the target's is sent with none (stored as "Same source"); **Use the target's source** closes it again. The date checked starts at today in the household's time zone. Until the grid arrives in S380, the targets card lists each target's name with an **Edit** button that opens the form; **Add a target** and Edit replace the card with the form and collapse the helper; Cancel and a save or delete return. Delete target asks no confirmation, as Delete line.
- S380: the grid's columns are `college.list`'s targets (so a column head and its Edit show even before `college.gaps` answers) and its cells come from `college.gaps`. Rows are grouped Areas · Courses · Tests · Documents · Notes, a group shown only when some target has a row in it; areas follow the vocabulary order with Lab science under Science and the total last; courses, tests and documents get one row per name (as typed, compared without case) in the order they first appear. The evidence opens beside the grid (below it on a phone) as in the mockup, only once a cell is chosen; choosing the cell again, × or Esc closes it. The stale note shows where `college.gaps` returns the engine's `stale` flag (Phase 29 follow-up: the web no longer works the rule out again from the date checked and today; `TargetGrid.test.tsx` "the stale note follows the engine’s stale flag, not the date"); the rule itself (more than 12 months before today; a year to the day is not stale) is pinned in `college::gaps::tests::cells` at 13 months, 12 months and a day, exactly 12 months and 11 months. `stillToGoSentence` stays in `college.gaps` and the web builds the still-to-go line from `stillToGo` (label and amount) with the same words. The drawer's "as entered" line is built from the row in `college.list` ("Required 4 units (years). Recommended: not listed.", "Required course.", a test's policy, a document "Asked for.", each with its note; the Notes cell shows the target's notes). Counted lines carry the College prep badge (UI_SPEC_ADDENDUM_2 §5, from `transcript.list`); the Counts toward chips stay for S381. **Link a result** lists only the child's results not yet linked to the row (`college.list` `results`: id, test name and date, no score) and links on choosing one; each linked result has **Unlink**. The cell colours are set inline from `TargetGrid`'s `PALETTE` so the unit test can read them. `e2e/a11y.spec.ts` also scans the tab with a target for Eli (made through `college.save` in the spec, never in the seed) and a test cell's drawer open.
- S381: `college.courseLinks` returns `{courseId, studentId, requirementId, target, row}` (the row id keys the chips and drops a row linked twice); `row` is the grid's row name (`gaps::label_of`: the area's label, "Lab science" or the course name as typed). Both **Counts toward** multi-selects (`web/src/components/CountsToward.tsx`) link or unlink as soon as a row is chosen or its × is pressed, like **Link a result**, not on the dialog's Save, and offer only area (with lab) and course rows, the rows `college.link` accepts for a course or a line. The course dialog shows the field only for a saved course, from its stored enrollment (`college.link` needs the child enrolled), reading `college.list` for each enrolled child; the record drawer shows it only when the child has a target. Settings → Courses shows every child's links on a course; the Gradebook, the Lessons cards (and beside the course select while that course is chosen) and the Subject balance drawer show the chosen child's; the record lines and the gap evidence's counted lines take theirs from `college.list` (the line's own links and its course's). The Record tab therefore calls `college.list` for a guardian, so `TranscriptPage.test.tsx` "the College targets tab shows for guardians only" now expects only `college.list`, never `college.gaps`, before the tab opens (co-teachers still make no `college.*` call). Counts toward chips on the Subject balance drawer (noted at S366 and S370) are done: `SubjectBalance.test.tsx` "the drawer shows Counts toward chips on its courses for a guardian; the table carries the badge only".
- S383: `goals.mine`, `goals.setMine` and `goals.get` return `{goal}` (`studentId`, `colleges`, `afterSchool`, `updatedAt`), `goal` null until the child first saves. Both texts are stored exactly as typed (no trimming); 1,000 is counted in characters, not bytes (`goals::tests::limits_and_empty_ok`), and the web counts and cuts at 1,000 like the mockup's `slice(0, 1000)`. A student's row is keyed by her own session's student id, never by anything in the payload; the audit row (`goals.setMine`) names who saved, never the text. Settings → Students shows the block inside each student's row, for guardians only (a co-teacher sees no block and makes no `goals.*` call, as `goals.get` is guardian-only); a child who saved two empty texts reads "<Name> hasn’t written any goals yet.", and an empty one of the two is left out. The "Written … · only <Name> can change this" line is the mockup's (the spec says "Written Nov 28, 2026"), dated in the household's time zone. The copy uses the mockup's typographic apostrophes (’), as S378 did. The younger layout has no portal bar, so its About me page carries a **Back to my day** link (to `/student/today`); its avatar in the Today header is the link to About me. The phone tab bar is unchanged, so on a phone About me is reached by its address only. "Saved" reads "Saved just now", "Saved 1 minute ago", "Saved <n> minutes ago", then "Saved <Mon D>", and clears as soon as either text is changed (the mockup's `saved: ''`). The Kit's goal texts are `testkit::ELI_GOAL_COLLEGES` / `ELI_GOAL_AFTER_SCHOOL` (isolation name markers and `eli_markers`); the Kit's target name and source are `testkit::KIT_TARGET_NAME` / `KIT_TARGET_SOURCE`, which `addendum_2_text_never_reaches_an_ai_app` looks for. `db::dialect::tests::rewritten_statements_run_on_postgres` also saves a goal twice (one row, the second save).
- S384: the narrower decisions COLLEGE_PREP §8 lists were not yet recorded, so they are ADR-192 (areas as labels mirroring CDS C5, never guessed), ADR-193 (record fields on the line, course defaults copied once, `Option` inputs, `completed`, Total credits earned only, `course.get`), ADR-194 (Counts toward through lines; the gap engine reads only ticked and linked lines, never a score), ADR-195 (`goals.*`, not `student.*`) and ADR-196 (`household_id` on every new table, `$N` placeholders); ADR-186 to ADR-189 already existed. USER_GUIDE §8's transcript paragraph now points to §14, and §6 says how a younger child and a phone reach About me. `docs_addendum_2` also checks that §14 covers each topic S384 lists, that the guide's sections run 1–15 in order, that each DEFERRED row has three cells and cites COLLEGE_PREP §8, and that DECISIONS.md records each narrower decision.
- S385: the desktop app's main window is now built in `setup` from its `tauri.conf.json` entry (`"create": false`) so it can carry the `on_new_window` handler (ADR-197); every `target="_blank"` link and `window.open` to an outside web address in the desktop app now opens in the system browser, including the AI answer sources, Library resources and the calendar sign-in address (`CalendarSettings.tsx`), which also did nothing there before. Kiosk (student) windows have no handler, so a locked student window still opens nothing. The app's own addresses (attachments under `tauri.localhost`) are still refused in a new window, as before.
