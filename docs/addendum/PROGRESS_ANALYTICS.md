# Progress analytics — graphs, trends and early warnings

**Status:** Approved for build after S232 (see `IDEA_ADDENDUM.md`, R26–R27). Mockups: `design/mockups/Progress.dc.html` (parent) and `design/mockups/StudentProgress.dc.html` (student).

## 1. Purpose

Show a parent, early and plainly, whether each child is speeding up, slowing down or slipping, in the three places the owner named: **how long books take, how long textbook sections take, and how grades move across assignments, projects and tests**. Everything is computed in code from data Hearth already stores, with the evidence one click away. AI may explain a chart; it never produces the numbers.

## 2. Data capture (what must be recorded)

Most inputs already exist. Add:

| Signal | Source | New storage |
|---|---|---|
| Assignment lifecycle | portal: opened, first input, submitted; guardian: graded, returned | `assignment_event (id, assignment_id, student_id, kind, at)` with kinds `opened`, `started`, `submitted`, `graded`, `returned` |
| Active time on an assignment | student portal heartbeat every 30 s while the assignment is visible and input happened in the last 2 minutes | `work_time (assignment_id, student_id, on_date, active_seconds)` |
| First-try correctness per problem | auto-check at first submission | `item_attempt (id, assignment_item_id, student_id, attempt_no, result, at)` |
| Section completion | textbook structure node marked done | existing `structure_node.status` + `structure_event (node_id, student_id, kind, at)` |
| Reading | reading sessions and entries | existing tables |
| Schedule adherence | occurrence status changes | `block_status_event (block_id, occurrence_start, status, at)` |
| Assisted vs unassisted | whether the hint tutor was used on an item | `item_attempt.assisted` (0/1) |

Active time is an estimate; the UI always labels it "about" and shows elapsed calendar days next to it.

## 3. Metrics and charts (parent)

All charts have: a title that states the finding when there is one ("Sections are taking longer in Chapter 4"), a plain data table alternative, CSV export, and inclusion in the portfolio PDF on request. Colors use the student palette; flags use the danger color only for the flagged mark.

| # | Metric | Chart | Definition |
|---|---|---|---|
| A1 | Days to finish each book | Bar per finished book in order, with a rolling median line (last 5) | `finished_on − started_on + 1`; excludes abandoned; read-together books marked |
| A2 | Reading pace | Line: chapters (or pages) per week, 12 weeks | sum of session chapters/pages per ISO week |
| A3 | Reading minutes | Stacked weekly bars: independent vs read-together | from sessions |
| B1 | Time per textbook section | Bar per section in book order: active minutes (solid) and calendar days (dot), with the student's median band for that book | sum of `work_time` for assignments linked to the section; days from first `opened` to last `submitted` |
| B2 | Plan vs actual (burn-up) | Two lines: planned cumulative sections vs done; projected finish with an interval | plan from pacing; projection uses recent median pace and its spread |
| B3 | Mastery map | Grid: sections × status (first-try accuracy bands; gray when no data) | per section, share of items correct on first try |
| C1 | Grades over time per course | Dots per graded item colored and shaped by category (test, practice, project), EWMA line, shaded normal band | percent scores; mastery scale mapped to percent for plotting only |
| C2 | Category gap | Small multiples: practice accuracy vs tests/quizzes, last 8 weeks | mean by category per week |
| C3 | Assisted vs unassisted accuracy | Two bars per course | first-try accuracy on items with and without the hint tutor |
| D1 | Schedule adherence | Weekly bars per subject: planned vs done hours; carry-overs as a count line | from occurrences and status events |
| D2 | Time on task by subject | Weekly stacked bars | done block minutes by category |
| E1 | External results | Line of scale scores per test (after assessment features) | from `external_result` |

## 4. Early-warning flags

Flags are computed nightly and on demand. Each flag has: the rule that fired, the numbers, the chart it belongs to, the date range, and actions (open chart, ask AI to explain, dismiss, snooze 2 weeks). At most three active flags per student are shown; the rest wait in a list, ranked by severity.

Methods are chosen to be robust with small samples, per student, never comparing siblings by default.

| Flag | Rule | Minimum data |
|---|---|---|
| Section slowdown | Active minutes for a section > 2 × the student's median for that book, or the latest 3 sections all above the 75th percentile | 5 completed sections in the book |
| Behind plan | Done sections trail the plan by ≥ 3 sections or ≥ 1 week of pace | plan exists |
| Reading pace drop | Rolling 4-week chapters/week < 60% of the prior 8-week median | 8 weeks of sessions |
| Long book | Days to finish > 2 × rolling median and the book is not marked as harder/longer | 5 finished books |
| Grade drift | EWMA (λ = 0.3) of z-scored percent grades drops below baseline − 2σ, where baseline and σ come from the student's first 8 graded items in the course (re-baselined each term) | 8 graded items |
| Slow slide | One-sided CUSUM on z-scores exceeds h = 4 with k = 0.5 | 10 graded items |
| Consecutive declines | 3 consecutive graded items each lower than the previous, on the same category | 4 items |
| Practice/test gap | Practice accuracy − test accuracy ≥ 20 points over the last 4 weeks | 3 tests, 6 practice items |
| Crutch pattern | Assisted accuracy − unassisted accuracy ≥ 25 points on the same course | 10 assisted and 10 unassisted items |
| Carry-over build-up | Carried-over items in a subject rise for 3 consecutive weeks | 3 weeks |

Trend direction labels use the Theil–Sen slope over the last N points (N ≥ 6) with "steady" when the slope's 90% interval includes zero.

All thresholds are settings with these defaults, stored per household, and recorded on each flag so a flag can always be reproduced.

## 5. Parent page layout

Route `/progress` (new nav item between Gradebook and Books). Header with student toggle and range (4 weeks, term, year). Top row: flag cards (finding, numbers, "Explain" if AI is on, Dismiss). Then three sections in this order: **Reading** (A1, A2), **Textbooks** (B1 for the selected book, B2, B3), **Grades** (C1 for the selected course, C2), then **Habits** (D1). Each chart card has a "What am I looking at?" toggle with one plain sentence. See `Progress.dc.html`.

## 6. Student view

Route `/student/progress`, visible only when the guardian turns it on per student. It shows growth, not alarms:

- books finished this term (a shelf), current reading streak in days, personal best "fastest book" and "longest book";
- textbook progress bar and sections done this week;
- "getting faster" note when the student's own section time trend is down;
- for grades, only a simple per-course trend arrow (up, steady, down) if the guardian enables it; no red flags, no sibling comparison, no percentiles.

Younger-student mode shows only the shelf and a sticker-style count. See `StudentProgress.dc.html`.

## 7. Implementation notes

- Compute in `hearth-core/src/analytics/` as pure functions over plain structs; one module per metric family; snapshot results in `metric_snapshot (student_id, metric_key, range_key, computed_at, json)`.
- Charts in the web app with one small, well-maintained charting library (record the choice in DECISIONS.md) wrapped in Hearth chart components (`LineChart`, `BarChart`, `DotTimeline`, `Heatmap`, `BurnUp`) that take tokens for color and always render the accessible data table.
- Commands: `progress.summary {studentId, range}`, `progress.metric {studentId, metricKey, range}`, `progress.flags {studentId}`, `progress.dismissFlag`, `progress.settings.get/set`. Students get `progress.studentView` only.
- Tests: table-driven fixtures for every metric and every flag rule (fires, does not fire, insufficient data).
