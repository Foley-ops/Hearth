# College prep — subject balance, the high-school record, college targets, a child's goals

**Status:** approved by the owner on December 1, 2026 ("For your plan, go for it and build it. Good ideas, NO DRIFTING!"). Applies from S363.
**North star:** `docs/addendum2/IDEA_ADDENDUM_2.md` (R28–R33, non-negotiables 16–18, drift questions 16–18), together with `docs/IDEA.md` and `docs/addendum/IDEA_ADDENDUM.md`. If this file conflicts with them, they win.
**Screens:** `UI_SPEC_ADDENDUM_2.md` and the mockups in `docs/design/mockups/README_ADDENDUM_2.md`. **Steps:** `BUILD_PLAN_3.md`.

Paths below are relative to the repository root. Line numbers are as of commit `646e65f` on `main` (four commits after the `v0.8.0` tag, which points to `c2d2a29`) and may drift by a few lines.

---

## 1. Overview

The owner relayed a homeschooled friend: his parents leaned on citizenship and social studies, he struggled with math in college, and colleges publish homeschool requirements that vary. The owner approved a plan and added four things in his own words: past courses can hold their syllabus "and whatnot"; Hearth helps families *find* a college's requirements themselves; a tag makes college-prep classes easy to tell apart; and children can write where they want to go or what they want to do after school.

| Req | What Hearth builds | Section | Phase |
|---|---|---|---|
| R28 | A **Subject balance** section on Progress: per child and school year, courses, lessons and assignments done, linked time and credits by subject area. Facts only. | §2 | 27 |
| R29 | The **high-school record**: transcript lines with area, level, where taken, "counts for high school", and a syllabus, description, materials and files on every course, past ones included. | §3 | 28 |
| R33 | **Application documents**: transcript PDF v2 with areas, levels and credits, a course-descriptions PDF with syllabi, and a record export (PDF, JSON, CSV, the attached files). | §3.6–3.7 | 28 |
| R30 | **College targets the family finds**: a "Find a college's requirements" helper, an entry form shaped like the Common Data Set's C5 table, and a per-child gap view computed in code. | §4.1–4.4 | 29 |
| R31 | The **College prep** tag on courses and lines, and a **Counts toward** link from a course or a line to a target's requirement, both shown wherever courses are listed. | §4.5 | 28–29 |
| R32 | **My goals** in the student portal: hoped-for colleges and/or plans after school, in the child's own words, readable by the guardian. | §5 | 30 |

What holds throughout:

- **Hearth knows no college's requirements** (non-negotiable 16). It ships no requirement sets, no "baseline", no NCAA rules, no pack kind, no feed for colleges. Every requirement row is typed by the household and carries a source address and the date it was checked. Hearth's help is about *where to look*.
- **Inform, don't prescribe** (non-negotiable 17). Subject balance has no default targets, no flags, no colours that judge, no sibling or norm comparison. Colours that mean "short" appear only in the gap view, and only against a target the guardian entered. "After school" accepts any path. Nothing asks for a graduation year or counts school years left.
- **Credits, levels, GPA and "completed" are the guardian's** (non-negotiable 18). Hearth stores and totals them. It never awards a credit, converts hours to credits, decides a level, or computes a GPA.
- **Local-first.** Nothing in this addendum sends data anywhere. The only network touch is a web-search link the guardian clicks, which opens in the system browser (§4.1).
- **Students** see only their own goals (§5). Nothing here reaches the community or a connected AI app (no `Mcp` annotation on any new command, `crates/hearth-api/src/registry.rs:45`).

---

## 2. Subject balance (R28)

### 2.1 Subject areas

A fixed vocabulary of **labels**, in this order, in a new `crates/hearth-core/src/courses/areas.rs`:

| Key | Label | Common Data Set C5 row it lines up with |
|---|---|---|
| `english` | English | English |
| `mathematics` | Math | Mathematics |
| `science` | Science | Science (lab is a per-line checkbox, §3.1) |
| `social_studies` | Social studies & history | Social studies + History |
| `world_language` | World language | Foreign language |
| `computer_science` | Computer science | Computer Science |
| `arts` | Arts | Visual/Performing Arts |
| `pe_health` | PE & health | — |
| `electives` | Electives | Academic electives |
| `other` | Other | Other |

The vocabulary carries no amounts, no required/recommended flags and no ordering by importance. `AREAS` is a `&[(&str, &str)]`; `area_label(key)` and `is_area(key)` are the only helpers.

**Where an area lives:** one nullable column `subject.area` (table from `crates/hearth-core/migrations/0003_courses.sql`). The guardian sets it once per subject in Settings → Courses → Subjects, and picks it in the new-subject dialog (UI_SPEC_ADDENDUM_2 §1). A course gets its area through `course.subject_id`. **Hearth never guesses an area**: nothing is pre-selected from compliance keys or titles, and after the migration every existing subject's area is empty; the balance card says how many subjects have no area yet, with a link to set them.

### 2.2 What counts, and why not schedule categories

Schedule-block categories carry **no subject**: academic categories are per student (`crates/hearth-core/src/categories/mod.rs`, `student_key`), and `schedule_block` links only to `lesson_id` / `assignment_id` (`migrations/0004_schedule.sql:6-11`). The demo rhythm (`crates/hearth-cli/src/seed_rhythms.rs`) has "Math (independent)" and "Science: simple machines" in category "eli" with no link. Subject balance is therefore built **only on what already links to a subject**:

```
enrollment ─► course ─► subject ─► subject.area
lesson (unit ─► course)        assignment.course_id        transcript_entry.area (§3)
schedule_block.lesson_id / .assignment_id  (done occurrences only)
```

For one child and one school year (August–July, `grading::transcript::school_year_of`, `crates/hearth-core/src/grading/transcript.rs:47`), per area. Every timestamp is turned into a date **in the household's time zone** before it is placed in a school year (`2027-08-01T03:00Z` is July 31 in America/Chicago, so it belongs to 2026–27).

| Fact | Rule |
|---|---|
| **Courses** | Courses with an area through their subject, where the child is enrolled (current school year) or did a lesson or assignment in that year, or a transcript line of that year links the course. Each course counted once. |
| **Lessons done** | `lesson.status = 'done'` with `updated_at` in the year, for the child's own lessons and for course lessons with no `student_id` when the child is enrolled. |
| **Assignments done** | The child's assignments (`assignment.student_id`) whose **first** `submitted` or `graded` `assignment_event` (`migrations/0028_assignment_event.sql`) falls in the year; a resubmission does not count the assignment again. |
| **Linked time** | Minutes of **done** occurrences from `scheduler::expand::history_occurrences` (`crates/hearth-core/src/scheduler/expand.rs:170`, ADR-170, so deleted blocks keep their history) whose block has a `lesson_id` or `assignment_id`, credited to that lesson's or assignment's course area. Each occurrence goes to exactly one area; no splitting, no rounding loss. |
| **Credits** | Sum of `transcript_entry.credits` (the guardian's numbers) for lines of that year with that area, whether or not they count for high school. |

Two more facts sit under the table, never inside an area:

- **No area yet:** courses whose subject has no area or which have no subject, with their counts, and a link to Settings → Courses → Subjects.
- **Not linked to a course:** done minutes of blocks whose category kind is one of `analytics::habits` `LEARNING_KINDS` (`crates/hearth-core/src/analytics/habits.rs:21`) and which have no lesson or assignment. Blocks of other kinds are left out of this number. Shown as one number with the sentence "This time isn't linked to a lesson or assignment, so it isn't in any area." This keeps the card honest about what it cannot see.

Reading-log entries and `work_time` portal seconds are not counted: books have no subject, and portal time would double-count the linked block. The card says so in its "What counts here" note.

### 2.3 What the guardian sees

A **Subject balance** section on the Progress page (`/progress`, `web/src/features/progress/ProgressPage.tsx`), after "Worth a look" and before "Reading", for the student chosen in the page's student toggle, with its own **school year** picker (the page's 4 weeks / Term / Year range does not apply). Mockup: `SubjectBalance.dc.html`.

- One row per area that has anything that year, **in vocabulary order** (never sorted by size, so nothing reads as a ranking): area label, a neutral bar, then Courses · Lessons done · Assignments done · Linked time · Credits.
- A measure switch for the bar (Work done = lessons + assignments, Time, Credits). The bar is a single neutral colour; there is no red, amber or green anywhere in the section, no target line and no percentage of anything ideal.
- One grey line listing the areas with nothing that year: "Nothing recorded in <school year> for: Science, World language, …". A fact, not a warning.
- The two notes from §2.2 (no area yet; not linked).
- **Evidence drawer:** selecting a row opens a drawer listing every course, lesson, assignment, done block occurrence and transcript line counted, with dates, and one sentence of rule ("Counted because Math 5's subject *Mathematics* is in area Math."). Drift question 14.
- No AI action, no flag, no sibling view side by side, no comparison with any norm.

Not on the student's own progress page (not requested by R28).

### 2.4 Code

- `crates/hearth-core/src/analytics/balance.rs`: `pub fn balance(input: &BalanceInput, year: &str) -> Balance` (pure, unit-tested with fixtures) and `pub async fn load(pool, actor, student_id, year) -> CoreResult<Balance>` (tested on the database too: `load_reads_the_database`, BUILD_PLAN_3 S365).
- `Balance { school_year, rows: Vec<AreaRow{ area, label, courses, lessons_done, assignments_done, minutes, credits, evidence: Vec<Evidence> }>, empty_areas: Vec<String>, no_area: NoArea, unlinked_minutes: i64 }`. **There is no target, severity, threshold or flag field** in the type (drift test `facts_only`, §7.3).
- Not a Progress metric: no `METRICS` id (`analytics/summary.rs:179`), no snapshot, no rule in `analytics/flags.rs`. The doc comment at `flags.rs:4` is unchanged.
- Command `progress.balance` (§7).

---

## 3. The high-school record (R29, R33)

The transcript (`transcript_entry`, `migrations/0016_transcript.sql`; `crates/hearth-core/src/grading/transcript.rs`; `web/src/features/portfolio/TranscriptPage.tsx`, route `/transcript/:studentId`) carries the high-school record. The page keeps its title ("{name}'s transcript", `web/src/i18n/en.json:1210`) and gains a **Record** tab (default) and, for guardians, a **College targets** tab (§4). Mockup: `Transcript.dc.html`.

### 3.1 Transcript line fields

New columns on `transcript_entry`:

| Column | Values | Notes |
|---|---|---|
| `area` | an area key or NULL | Copied from the course's subject by "Add this year's courses"; chosen by hand for past courses. NULL lines appear under "No area" and count toward no area requirement. |
| `level` | `standard`, `honors`, `ap`, `ib`, `college`, `other`, or NULL | The guardian's choice. Printed on the PDF. Hearth never infers it from a title. |
| `where_taken` | `home`, `coop`, `online`, `dual_enrollment`, `other`, or NULL | Labels: Home, Co-op, Online, Dual enrollment, Other. |
| `provider` | text, default '' | The co-op, online school or college's name, when not home. |
| `counts_for_hs` | 0/1, default 0 | "Counts for high school". The guardian ticks it; Algebra I in 8th grade can count. Hearth never decides by grade or date. |
| `completed` | 0/1, default 1 | "Completed". Lines added by "Add this year's courses" start at 0 (in progress); a line added any other way defaults to 1. Existing lines migrate to 1. |
| `college_prep` | 0/1, default 0 | The R31 tag (§4.5). |
| `is_lab` | 0/1, default 0 | "Lab science", shown only when area is Science. |
| `description` | text, default '' | Course description, plain text, up to 4,000 characters. |
| `syllabus` | text, default '' | Syllabus or scope and sequence, plain text, up to 20,000 characters. |
| `materials` | text, default '' | Materials and booklist, one per line, up to 4,000 characters. |

`grade_label`, `final_grade`, `credits` (0–10, `transcript.rs:73`) and `notes` keep their meaning; `notes` is where a guardian writes "equivalent to Algebra II" or similar. A line has one area: a course that spans two areas is entered as two lines (for example two half-credit lines), and the user guide says so.

**Input and edits:** every §3.1 field on `EntryInput` is an `Option` (`completed: Option<bool>`, never a bare `bool` with `#[serde(default)]`). On insert, an absent field takes the column default above. On update (`id` set), an absent field **keeps the stored value**, so a caller that sends only a grade and credits never wipes a syllabus. The existing fields (`title`, `final_grade`, `credits`, `grade_label`, `notes`) behave as today.

**Past courses are first-class:** "Add a past course" creates a line with `course_id` NULL for any school year the guardian types (`check_year`, `transcript.rs:52`; the existing `UNIQUE(student_id, course_id, school_year)` allows any number of NULL-course lines). Everything a current course can hold, a past line can hold.

### 3.2 Course fields

New columns on `course`, edited in the course dialog (`web/src/features/settings/CoursesSettings.tsx`): `college_prep` (0/1), `level` (as above, NULL), `description`, `syllabus`, `materials` (same limits).

- `courses::CourseRow`, which `course.list` returns to Today, the Gradebook, Lessons and the student portal, gains only `college_prep` and `level`. The three long texts are **not** in list rows; the course dialog loads them with `course.get {id}` (Guardian), and `course.update` saves them (absent fields keep their stored value, as in §3.1).
- "Add this year's courses" (`fill_from_gradebook`, `transcript.rs:153`) copies `area` (from the subject), `level`, `college_prep`, `description`, `syllabus` and `materials` into each **new** line and sets `completed = 0`; it never overwrites a line that exists. Credits stay 0 (unchanged: "Hearth never decides credits"). `SEED_ENTRY_SQL` (`transcript.rs:148`, also run against Postgres by `db::dialect::tests::rewritten_statements_run_on_postgres` with exactly 9 arguments) stays unchanged: when its insert affected a row, a second portable statement `UPDATE transcript_entry SET area=$1, … , completed=0 WHERE id=$N` writes the copied fields.

### 3.3 Files

Hearth's existing attachment store is reused unchanged: `attachment` rows (`migrations/0005_work.sql:20`) over the content-addressed blob store (`crates/hearth-core/src/blobs/mod.rs`, `<data_dir>/blobs/<first2>/<sha256>`), with type sniffing and `ALLOWED_MIME` (`crates/hearth-core/src/attachments/mod.rs:13`: images, PDF, audio, plain text). Changes:

- `attachments::check_household` (`attachments/mod.rs:91`) accepts two new owner types, `course` and `transcript_entry` (both tables have `household_id`). Upload and delete on them require `Role::Guardian`; listing is any adult.
- `STUDENT_OWNER_TYPES` (`attachments/mod.rs:65`) is unchanged, so students can't attach to or read them.
- A line's Files list shows its own files and, labelled "From the course", the files of its course (when `course_id` is set).
- `transcript::delete` (`transcript.rs:137`) also deletes the line's `attachment` rows, the same way `attachments::delete` does (rows only; blobs are content-addressed and shared, as for every attachment). No orphaned rows are left.
- Word documents are not added to `ALLOWED_MIME`; the dialog says "Save Word files as PDF first" (§8).

The existing AI course-description draft (S339, `crates/hearth-api/src/ai_features/course_descriptions.rs`) is **unchanged**: ADR-138 stands, accepting it writes nothing, and the guardian pastes the text into Description by hand (§8).

### 3.4 GPA and grading scale

New table `transcript_meta` per student: `gpa` (text, as typed, e.g. "3.62 unweighted"), `gpa_scale` (text, e.g. "4.0 scale"), `grading_scale` (text, e.g. "A 90–100, B 80–89 …"). Hearth stores and prints these exactly; it never parses `final_grade` or computes anything from them. With no meta entered, no "GPA" text appears anywhere, even when final grades are entered.

Grade labels ("11th grade") stay the guardian's `grade_label`; Hearth stores no graduation year and derives no grade level (§8).

### 3.5 Credits by area

`transcript::credits_by_area(lines: &[Entry]) -> Vec<AreaCredits>` (pure): for lines with `counts_for_hs = 1`, per area, `earned` (sum of credits of `completed` lines), `in_progress` (sum of credits of not-completed lines) and, for Science, `lab_earned` / `lab_in_progress`. Plus `total_earned`, `total_in_progress`, and a separate `not_high_school` count of lines left unticked. Shown as the "High-school credits by area" totals card on the record.

### 3.6 Transcript PDF v2

`transcript::pdf` (`transcript.rs:185`) keeps its current layout and strings and adds:

- Per year table columns: Course · Area · Level · Where · Final grade · Credits · Status. Where prints the provider's name for non-home lines. Status prints "In progress" for a line not marked completed and is blank otherwise; the course title is never changed.
- An option **High-school courses only** (`hsOnly`, default on when any line counts for high school): leaves out unticked lines.
- **Totals:** "Total credits: n" is the sum of credits of the **completed** lines printed. When any printed line is in progress, a separate line "In progress: n credits" follows; in-progress credits are never added to the total.
- After the years: a "Credits by area" table (earned, from §3.5), then "GPA: <as typed> (<scale as typed>), as reported by the home educator" and "Grading scale: <as typed>" when entered.
- The college-prep tag and "Counts toward" links are **not** printed (they are planning aids inside Hearth).
- The signature line and "Prepared by the parent or guardian as the student's home educator." stay.

The existing test `grading::transcript::tests::transcript_fills_edits_and_renders_by_year` (`transcript.rs:251`) fills Prealgebra (now `completed = 0`) and asserts `(Total credits: 1.5)`. When the totals change in S373, that test's Prealgebra edit adds `completed: Some(true)`; that is its only change, and every other assertion stays.

### 3.7 Course descriptions and the record export (R33)

- `transcript::descriptions_pdf`: one section per high-school line, by year: title, school year, area, level, where taken/provider, credits, then Description, Materials and Syllabus as plain paragraphs, and a list of attached file names. Lines with nothing written print "No description entered."
- `transcript::export_zip`, command `transcript.export`, file `<name>-high-school-record.zip`:

```
transcript.pdf               (v2, hsOnly as chosen)
course-descriptions.pdf
record.json                  {"format":"hearth-hs-record/1", student, meta, lines[], creditsByArea[]}
record.csv                   one row per line, every §3.1 column plus schoolYear, title, finalGrade, credits
files/<year> <title>/<original name>   every attachment of each line and of its course
```

- **Zip paths are sanitized:** in `<year> <title>` and `<original name>`, `/`, `\`, control characters and a leading `.` are replaced, `..` can't occur, and a repeated name in one folder gets " (2)", " (3)" before its extension.
- **CSV** follows RFC 4180: fields holding a comma, quote or newline (descriptions, syllabi, materials) are quoted, with quotes doubled.

Targets, links and goals are **not** in this zip (it is meant for a college). They are in the household export (`export.json` / `export.csv`, `crates/hearth-core/src/export/mod.rs`) like every table.

---

## 4. College targets (R30, R31)

A **College targets** tab on the transcript page (`/transcript/:studentId?tab=targets`), per child, **shown to guardians only**: `college.*` is guardian-only, so a co-teacher sees the Record without a tab bar. With no target yet, the tab shows the helper (§4.1) and **Add a target**; no other screen mentions or prompts for targets. Mockup: `CollegeTargets.dc.html`.

### 4.1 "Find a college's requirements" helper

A panel at the top of the tab, open until the first target exists, then collapsed. It explains where to look; it never says what any college requires. Its text is exactly this (UI_SPEC_ADDENDUM_2 §4 and the mockup carry the same words):

1. "**Start on the college's own admissions site.** Look for its page for homeschooled applicants and its first-year course requirements. Note any extra documents it asks homeschoolers for."
2. "**Find the college's Common Data Set** for the newest year. Section C5 is a table of high-school units required and recommended in each subject."
3. "**Copy the units, any courses they name** (like Algebra II), their test policy and the documents they ask for. Keep the page address and today's date; requirements change, so check again before applying."

Buttons, each a plain external link the guardian clicks (`<a target="_blank" rel="noreferrer">`, as the Compliance page's source links, `web/src/features/compliance/CompliancePage.tsx:190`), opening in the system browser:

- **Search the web** → `<search_url><college> homeschool admission requirements`
- **Find its Common Data Set** → `<search_url><college> common data set`
- **Copy search text** (clipboard, no link)

`search_url` is config `college.search_url` in `crates/hearth-core/src/config.rs` (new `College` section, also documented in `hearth.example.toml`), default `https://duckduckgo.com/?q=`; empty hides both search links. The query is `encodeURIComponent` of the college name the guardian typed and nothing else. **Hearth itself fetches nothing**: no request from the server or desktop app, no scraping, no feed, no cache. Footer, exactly: "Search links open in your web browser; Hearth itself fetches nothing. Hearth doesn't know any college's requirements and doesn't check them. Nothing here is admissions advice."

### 4.2 Entering a target

"Add a target" opens a form shaped like C5. Fields:

- **Target:** college name (required), program or entry term (optional text, e.g. "Fall 2029"), **source address** (required; `http(s)://` URL), **date checked** (required; ISO date, not in the future, default today), Common Data Set year (optional text, e.g. "2025–26").
- **Units by area** (the C5 table): one row per area in §2.1 order plus "Lab science (of the science units)" under Science and **Total academic units**. Two number columns, **Required** and **Recommended** (each empty or 0–8, step 0.5; on the **Total academic units** row each empty or 0–40, step 0.5, since a real C5 total is often 16–24; ADR-191). Helper text: "If the college lists Social studies and History separately, add them together." A row with both columns empty is not saved.
- **Specific courses:** rows of name (e.g. "Algebra II"), Required / Recommended, note.
- **Tests:** rows of name (free text, e.g. "SAT or ACT"), policy Required / Optional / Not considered, note. No score field: score expectations go in the note.
- **Documents asked for:** rows of name, each with a "Ready" checkbox the guardian ticks. Under the list, chips labelled "Name shortcuts" (Transcript, Course descriptions, School profile, Counselor letter, Portfolio, Reading list, Transcripts from outside courses, Diploma) only fill in a new row's name; they are typing aids, not a list of what colleges ask for.
- **Notes:** free text (GPA minimums, deadlines, essays, interviews…).
- Every requirement row has its own optional source address and date checked, defaulting to the target's (shown as "Same source" until changed).

Validation (`college::validate`): a target without a source address or date checked is refused ("Add where you found this and when you checked it"); unknown area keys and policies are refused; units outside 0–8 (0–40 on the Total academic units row), or not in steps of 0.5, are refused, and the refusal names the row's maximum.

### 4.3 Data the gap view reads

For the target's child: transcript lines with `counts_for_hs = 1` (area, credits, completed, is_lab, course_id), the target's requirement rows, `college_link` rows (§4.5: links to a line, a course or a result), and the child's `external_result` rows linked to test rows, read as `id`, `test_name` and `taken_on` only (the query selects no score column). Nothing else.

### 4.4 The gap view

`crates/hearth-core/src/college/gaps.rs`, pure, modelled on `compliance/coverage.rs:49`: `pub fn gaps(lines, links, results, target, today) -> TargetGaps`. One `Cell` per requirement row, with a `state`, a sentence and its `evidence`.

**Linked:** a line is linked to a row when the guardian linked the line itself, or linked the line's course (`transcript_entry.course_id`). Nothing is copied: linking a course covers its existing and future lines, and unlinking it uncovers them. The engine counts **transcript lines only**; a linked course with no high-school line yet appears in the evidence under Not counted as "Linked course, no transcript line yet".

| Row | State rule (computed in code, every number from the data) |
|---|---|
| Area, required `r` | `earned` = credits of completed high-school lines in the area (Science + lab row: `is_lab` lines only) plus completed lines linked to this row; `in_progress` likewise for not-completed lines. **met** if earned ≥ r; **in_progress** if earned < r ≤ earned + in_progress; **short** otherwise, with "short n" = r − (earned + in_progress). A line is counted once even if both area-matched and linked. |
| Area, recommended only | **recommended**: "Recommended · 3 of 4". Never short. When a row has both, the cell shows the required state and a grey recommended line under it. |
| Total academic units | **check_by_hand**, showing the fact "All high-school credits: 18.5 earned, 3 in progress". Which areas a college calls "academic" is the guardian's call. |
| Specific course | Only linked lines count (Hearth never matches titles): **met** if a linked line is completed, **in_progress** if one is linked but not completed, otherwise **not_linked** ("Not linked yet" when required, "Recommended · not linked" when recommended). |
| Test | Required: **recorded** when a result is linked (shows test name and date only), else **none_recorded** ("Required · none recorded"). Optional / Not considered: **policy** (the label). **Scores are never read**: the engine takes no score field and the query selects none. |
| Document | **ready** if the guardian ticked it, else **not_yet**. |
| Notes | **check_by_hand**. |

**Palette** (one table; UI_SPEC_ADDENDUM_2 §4 and the mockup's `P` map use exactly these):

| Colour | Background / text | States |
|---|---|---|
| Green | `#DDF0E4` / `#1C5432` | met, recorded, ready |
| Blue | `#E3EAFB` / `#1B3A94` | in_progress |
| Amber (the Compliance "due" palette) | `#FCEBD2` / `#7A4106` | short; not_linked on a **required** course; none_recorded on a **required** test |
| Grey | `#F1F2F5` / `#3C4556` | recommended, not_linked on a recommended course, policy (optional / not considered), not_yet, check_by_hand |

No red anywhere. Amber appears only for a requirement the guardian entered as required.

Grid: rows grouped Areas · Courses · Tests · Documents · Notes; one column per target of the child (scrolls sideways past three).

Each cell opens an **evidence drawer**: the requirement as entered, its source link and date checked, the lines counted (title, year, credits, completed or in progress, "linked by you" or "linked by you, through the course"), high-school-unticked lines of that area listed as "Not counted: not marked as high school", linked courses with no line listed as "Linked course, no transcript line yet", and the sentence of computation ("2 earned + 1 in progress = 3 of 3 required"). In a **test** cell the drawer has a **Link a result** select listing the child's results by test name and date (never the score), and the linked results with an Unlink button (`college.link` / `college.unlink` with `externalResultId`).

Under the grid, **facts only**: for each target with a short required area, "Still to go after in-progress courses, for <target>: English 1." No claim that anything can or can't fit, no per-year pacing, no count of years left.

**Date checked older than 12 months:** a grey line on the target's column head: "Checked over a year ago. Colleges change requirements; check the source again."

### 4.5 The college-prep tag and "counts toward" (R31)

- **The tag:** `course.college_prep` and `transcript_entry.college_prep` (§3.1–3.2), set by a checkbox labelled "College prep". "Add this year's courses" copies the course's tag.
- **The badge:** a shared `web/src/components/CollegePrepBadge.tsx` pill ("College prep", blue tint `#E3EAFB` / `#1B3A94`, 11px bold uppercase like existing level chips) wherever courses are listed: Settings → Courses list, the Gradebook course list (`web/src/features/gradebook/GradebookPage.tsx`), the Lessons course list (`web/src/features/lessons/LessonsPage.tsx`), the Compliance coverage table (`CompliancePage.tsx:146-170`; `compliance::coverage::StudentCover` gains `college_prep: Vec<String>`, the titles in `covered_by` whose course is tagged), the record lines, the Subject balance table and evidence drawer, the gap view evidence, and the student's own **My grades** class list (`web/src/features/student/StudentGrades.tsx`). The record has a "College prep" filter pill.
- **Counts toward** is a `college_link` from a requirement row to a **course** or to a **line** (and, for test rows, to a result, §4.4). The guardian sets it:
  - in the course dialog (Settings → Courses): a multi-select of the target rows of the children enrolled in the course, labelled "<child> · <target> · <row>";
  - in the record's line drawer: a multi-select of that child's target rows. Links the line has through its course are shown there as fixed chips "through the course".
- **The chip** "Counts toward: <target> · <row>" (grey) sits next to the College prep badge, **for guardians only**, wherever each course has its own row: Settings → Courses, the Gradebook course list, the Lessons course list, the record lines (line and course links), the Subject balance evidence drawer and the gap view evidence. The Compliance coverage cells and the balance table's Courses column are comma-separated title summaries and carry the badge only. The chip never appears on a student screen (My grades shows the badge only) and never for a co-teacher, who gets no college data. Lists get the chips from `college.courseLinks {}` (Guardian), which the web calls only for a guardian; the record gets them from `college.list`.

### 4.6 What Hearth ships for colleges

Nothing. No `packs/college`, no content kind in `crates/hearth-core/src/plugins/content.rs` `KINDS`, no Plugin API change, no program-feed entries, no `hearth-feedwatch` sources, no demo-seed target. Drift tests `college::tests::ships_no_requirements` (hearth-core) and `seed::tests::demo_has_no_college_rows` (hearth-cli) (§7.3).

---

## 5. A child's own goals (R32)

**Student side** (route `/student/me`, "About me", in the student portal's desktop and tablet nav `web/src/features/student/StudentShell.tsx:56-61`; the younger layout's header avatar links to it; mockup `StudentGoals.dc.html`):

- Card **My goals**, two optional text areas, each up to 1,000 characters:
  - "Colleges I'm hoping for" — placeholder "Any you're thinking about. It's fine to leave this empty."
  - "After school, I'd like to…" — placeholder "Anything: college, a trade, the military, a job, an apprenticeship, travel, something else."
- Line above the fields: "There's no wrong answer, and you can change it any time."
- Line below: "Your parent can read this. Nobody else sees it." and "Saved <time>".
- **Save** button; no autosave, no required field, no suggestions list of colleges, no AI.

**Guardian side:** Settings → Students (`web/src/features/settings/StudentsSettings.tsx`) shows, per child, "Goals, in <name>'s words" with both texts read-only and the date saved, or "<Name> hasn't written any goals yet." The guardian can't edit them. Nothing else in Hearth reads them: not the gap view, not AI features, not reports, not the record export, not a connected AI app.

**Rules:** a student reads and writes only her own row; siblings never see each other's; students never reach the community (unchanged); works on a desktop browser and a tablet (no phone needed); included in the household export and deleted with the household (scope rule by `household_id`).

Table `student_goal(student_id PK, household_id, colleges, after_school, updated_at)`.

---

## 6. Data model

Four SQLite migrations in `crates/hearth-core/migrations/` (after `0046_household_catalogs.sql`). The PostgreSQL mirror in `crates/hearth-core/migrations-postgres/` is **generated**, never hand-written: `UPDATE_PG_MIGRATIONS=1 cargo test -p hearth-core postgres_migrations_are_in_sync` (`crates/hearth-core/src/db/postgres.rs:59`). The schema snapshot `fixtures/schema.snapshot.sql` is regenerated with `UPDATE_SCHEMA_SNAPSHOT=1 cargo test -p hearth-core schema_snapshot` (`src/db/migration_tests.rs:125`). Each migration gets an `mNNNN_*` test in `migration_tests.rs`.

**Testing a migration from the older schema:** `open_in_memory` runs every migration, so a test that needs rows written before a migration uses a new test helper `migrate_to(pool, n)` in `migration_tests.rs`: it runs a `sqlx::migrate::Migrator` built from `MIGRATOR.iter()` (`crates/hearth-core/src/db/mod.rs:29`) with versions ≤ n, the test inserts the old rows, then runs the full `MIGRATOR`. `m0047_subject_area` uses `migrate_to(46)`; `m0048_hs_record` uses `migrate_to(47)`.

**PostgreSQL is checked for real only in CI:** `db::postgres::tests::postgres_schema_applies` and `db::dialect::tests::rewritten_statements_run_on_postgres` run only with `--features postgres` and `HEARTH_PG_URL` (`.github/workflows/ci.yml:107-109`) and return early locally. Every step that adds a migration or changes SQL names both and is done only when the CI `postgres` job is green.

```sql
-- 0047_subject_area.sql
ALTER TABLE subject ADD COLUMN area TEXT CHECK (area IS NULL OR area IN
  ('english','mathematics','science','social_studies','world_language','computer_science','arts','pe_health','electives','other'));

-- 0048_hs_record.sql
ALTER TABLE course ADD COLUMN college_prep INTEGER NOT NULL DEFAULT 0 CHECK (college_prep IN (0,1));
ALTER TABLE course ADD COLUMN level TEXT CHECK (level IS NULL OR level IN ('standard','honors','ap','ib','college','other'));
ALTER TABLE course ADD COLUMN description TEXT NOT NULL DEFAULT '';
ALTER TABLE course ADD COLUMN syllabus TEXT NOT NULL DEFAULT '';
ALTER TABLE course ADD COLUMN materials TEXT NOT NULL DEFAULT '';
ALTER TABLE transcript_entry ADD COLUMN area TEXT CHECK (area IS NULL OR area IN (…same ten keys…));
ALTER TABLE transcript_entry ADD COLUMN level TEXT CHECK (level IS NULL OR level IN ('standard','honors','ap','ib','college','other'));
ALTER TABLE transcript_entry ADD COLUMN where_taken TEXT CHECK (where_taken IS NULL OR where_taken IN ('home','coop','online','dual_enrollment','other'));
ALTER TABLE transcript_entry ADD COLUMN provider TEXT NOT NULL DEFAULT '';
ALTER TABLE transcript_entry ADD COLUMN counts_for_hs INTEGER NOT NULL DEFAULT 0 CHECK (counts_for_hs IN (0,1));
ALTER TABLE transcript_entry ADD COLUMN completed INTEGER NOT NULL DEFAULT 1 CHECK (completed IN (0,1));
ALTER TABLE transcript_entry ADD COLUMN college_prep INTEGER NOT NULL DEFAULT 0 CHECK (college_prep IN (0,1));
ALTER TABLE transcript_entry ADD COLUMN is_lab INTEGER NOT NULL DEFAULT 0 CHECK (is_lab IN (0,1));
ALTER TABLE transcript_entry ADD COLUMN description TEXT NOT NULL DEFAULT '';
ALTER TABLE transcript_entry ADD COLUMN syllabus TEXT NOT NULL DEFAULT '';
ALTER TABLE transcript_entry ADD COLUMN materials TEXT NOT NULL DEFAULT '';
CREATE TABLE transcript_meta (student_id TEXT PRIMARY KEY REFERENCES student(id),
  household_id TEXT NOT NULL REFERENCES household(id), gpa TEXT NOT NULL DEFAULT '',
  gpa_scale TEXT NOT NULL DEFAULT '', grading_scale TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL);

-- 0049_college_target.sql
CREATE TABLE college_target (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  student_id TEXT NOT NULL REFERENCES student(id), name TEXT NOT NULL, entry_term TEXT NOT NULL DEFAULT '',
  source_url TEXT NOT NULL CHECK (length(source_url) > 0), checked_on TEXT NOT NULL,
  cds_year TEXT NOT NULL DEFAULT '', notes TEXT NOT NULL DEFAULT '', position INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE INDEX college_target_student ON college_target(student_id, position);
CREATE TABLE college_requirement (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  target_id TEXT NOT NULL REFERENCES college_target(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK (kind IN ('area','total','course','test','document')),
  area TEXT CHECK (area IS NULL OR area IN (…same ten keys…)),
  lab INTEGER NOT NULL DEFAULT 0 CHECK (lab IN (0,1)), label TEXT NOT NULL DEFAULT '',
  required_units REAL CHECK (required_units IS NULL OR (required_units >= 0 AND required_units <= 40)),
  recommended_units REAL CHECK (recommended_units IS NULL OR (recommended_units >= 0 AND recommended_units <= 40)),
  policy TEXT CHECK (policy IS NULL OR policy IN ('required','recommended','optional','not_considered')),
  ready INTEGER NOT NULL DEFAULT 0 CHECK (ready IN (0,1)), note TEXT NOT NULL DEFAULT '',
  source_url TEXT, checked_on TEXT, position INTEGER NOT NULL DEFAULT 0,
  CHECK (kind <> 'area' OR area IS NOT NULL),
  -- Units are 0–40 on the Total academic units row and 0–8 on every other row (ADR-191).
  CHECK (kind = 'total' OR ((required_units IS NULL OR required_units <= 8)
                            AND (recommended_units IS NULL OR recommended_units <= 8))));
CREATE TABLE college_link (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  requirement_id TEXT NOT NULL REFERENCES college_requirement(id) ON DELETE CASCADE,
  course_id TEXT REFERENCES course(id) ON DELETE CASCADE,
  transcript_entry_id TEXT REFERENCES transcript_entry(id) ON DELETE CASCADE,
  external_result_id TEXT REFERENCES external_result(id) ON DELETE CASCADE,
  CHECK ((CASE WHEN course_id IS NULL THEN 0 ELSE 1 END)
       + (CASE WHEN transcript_entry_id IS NULL THEN 0 ELSE 1 END)
       + (CASE WHEN external_result_id IS NULL THEN 0 ELSE 1 END) = 1));
-- NULLs are distinct in a UNIQUE constraint on both SQLite and PostgreSQL, so uniqueness is one
-- partial index per kind of link. college::link inserts with ON CONFLICT DO NOTHING.
CREATE UNIQUE INDEX college_link_course ON college_link(requirement_id, course_id) WHERE course_id IS NOT NULL;
CREATE UNIQUE INDEX college_link_line ON college_link(requirement_id, transcript_entry_id) WHERE transcript_entry_id IS NOT NULL;
CREATE UNIQUE INDEX college_link_result ON college_link(requirement_id, external_result_id) WHERE external_result_id IS NOT NULL;

-- 0050_student_goal.sql
CREATE TABLE student_goal (student_id TEXT PRIMARY KEY REFERENCES student(id),
  household_id TEXT NOT NULL REFERENCES household(id), colleges TEXT NOT NULL DEFAULT '',
  after_school TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL);
```

**Portable SQL (ADR-178).** `crates/hearth-core/src/db/dialect.rs` counts SQLite-only constructs in all non-test code of hearth-core and hearth-api, per file, against `crates/hearth-core/dialect-baseline.txt`; `db::dialect::tests::sqlite_only_sql_does_not_grow` fails as soon as any count rises, and counts may only go down. Bare `?` (`bare_param`) and `?N` (`numbered_param`) placeholders are counted. So:

- Every new or changed SQL literal uses `$1, $2…` placeholders (SQLite binds them by number: `db::dialect::tests::sqlite_binds_dollar_placeholders_by_number`). When an existing statement gains columns, the whole statement is rewritten to `$N`.
- No new construct the dialect counts: `INSERT OR …` / `REPLACE INTO`, `IS`/`IS NOT` before a value or column, `ifnull`, `iif`, `LIMIT -1`, `BEGIN IMMEDIATE`, `strftime`/`datetime`/`date('now')`, `json_*`, `group_concat`, `instr`, `rowid`, `LIKE`, `PRAGMA`, `sqlite_master`/`pragma_*`, `VACUUM`, `ATTACH`. Upserts use `ON CONFLICT … DO …`.
- `UPDATE_DIALECT_BASELINE=1` is never run to raise a count.

**Export scope** (`crates/hearth-core/src/export/scope.rs`): every new table has a `household_id` column, so the generic `household_id=?1` rule covers it and **no new match arm is added** (a new arm with `?1` would raise the `numbered_param` count for `scope.rs`). `export::tests::every_table_has_a_scope_rule` (`export/mod.rs:286`) passes for any table with `household_id`, and `round_trip_is_identical_except_timestamps` (`:313`) leaves the new tables empty, so neither proves the new tables are exported. A new test `export::tests::addendum_2_tables_export_and_scope` does: households A and B each get a `transcript_meta`, a line with an attachment, a target, a requirement, a link and a goal (each added in the step that creates its table); A's export holds exactly A's rows; a round trip into a fresh database keeps them; `privacy::delete_household` (`crates/hearth-core/src/privacy.rs:78`) removes them.

**Rust types:** `transcript::Entry` / `EntryInput` (`transcript.rs:15-44`) gain the §3.1 fields (`Option` on input, §3.1); `courses::CourseRow` gains `college_prep` and `level`; `CourseInput` gains those plus `description`, `syllabus`, `materials` (`Option`, absent keeps the stored value on update); a new `courses::CourseRecord` (the row plus the three texts) is returned by `courses::get`; `Subject` / `SubjectInput` (`crates/hearth-core/src/courses/mod.rs:17-48`) gain `area`. `students::Student` is unchanged. New modules: `courses/areas.rs`, `analytics/balance.rs`, `college/{mod.rs,gaps.rs}`, `goals.rs`. Plugin course content (`crates/hearth-core/schemas/plugin/v1/courses.schema.json`) is **not** changed in this addendum (Plugin API v1 stays as documented; §8).

---

## 7. Commands and permissions

### 7.1 Commands (registry `crates/hearth-api/src/registry.rs`; handlers in `crates/hearth-api/src/commands/`)

Columns are the authorization matrix's: guardian, co-teacher, own student (Eli), sibling (June). A = allowed, D = `Forbidden`.

| Command | Handler file | MinRole | Matrix | Notes |
|---|---|---|---|---|
| `subject.create`, `subject.update` (+`area`) | `courses.rs` | Guardian | unchanged | existing rows |
| `course.create`, `course.update` (+`collegePrep`, `level`, `description`, `syllabus`, `materials`) | `courses.rs` | Guardian | unchanged | existing rows |
| `course.list` (+`collegePrep`, `level`; no long texts) | `courses.rs` | Member | unchanged | existing row |
| `course.get` `{id}` (row + description, syllabus, materials) | `courses.rs` | Guardian | A D D D | for the course dialog |
| `compliance.coverage` (+`collegePrep` titles per student) | `compliance.rs` | unchanged | unchanged | existing row |
| `progress.balance` `{studentId, schoolYear?}` | `progress.rs` | Guardian | A D D D | like `progress.summary` |
| `transcript.list` (returns new fields, `creditsByArea`, `meta`) | `transcript.rs` | Adult | unchanged (A A D D) | |
| `transcript.upsert` (+§3.1 fields) | `transcript.rs` | Guardian | unchanged | absent fields keep stored values on edit |
| `transcript.delete` (also deletes the line's attachments) | `transcript.rs` | Guardian | unchanged | §3.3 |
| `transcript.setMeta` `{studentId, gpa, gpaScale, gradingScale}` | `transcript.rs` | Guardian | A D D D | |
| `transcript.pdf` (+`hsOnly`) | `transcript.rs` | Adult | unchanged (A A D D) | |
| `transcript.descriptionsPdf` `{studentId}` | `transcript.rs` | Adult | A A D D | |
| `transcript.export` `{studentId, hsOnly?}` | `transcript.rs` | Adult | A A D D | zip, §3.7 |
| `attachment.upload` with `ownerType` `transcript_entry` (`$ELI_LINE`) and `course` (`$COURSE`) | `work.rs` | Member + `check_owner` | A D D D (each) | guardian only for these owner types (§3.3) |
| `attachment.list` on `transcript_entry` and `course` | `work.rs` | Member + `check_owner` | A A D D (each) | |
| `attachment.delete` on `$ELI_LINE_FILE` | `work.rs` | Member + `check_owner` | A D D D | |
| `college.list` `{studentId}` (targets, rows, links, the child's results as id/testName/takenOn, `searchUrl`) | new `college.rs` | Guardian | A D D D | never a score |
| `college.save` `{target, requirements[]}` | `college.rs` | Guardian | A D D D | validation §4.2 |
| `college.delete` `{id}` | `college.rs` | Guardian | A D D D | cascades rows and links |
| `college.gaps` `{studentId}` | `college.rs` | Guardian | A D D D | §4.4; registered with the engine (BUILD_PLAN_3 S377) |
| `college.link` / `college.unlink` `{requirementId, courseId? , transcriptEntryId?, externalResultId?}` | `college.rs` | Guardian | A D D D | exactly one id; the line or result must be the target's child's, the course must have that child enrolled |
| `college.courseLinks` `{}` | `college.rs` | Guardian | A D D D | `[{courseId, studentId, target, row}]` for the "Counts toward" chips |
| `goals.mine` `{}` | new `goals.rs` | Member, student actor only | D D A A | adults get `Forbidden`; June gets her own row |
| `goals.setMine` `{colleges, afterSchool}` | `goals.rs` | Member, student actor only | D D A A | writes the caller's row only |
| `goals.get` `{studentId}` | `goals.rs` | Guardian | A D D D | read-only for the guardian |

Goal commands are deliberately **not** named `student.*`: the student sweep treats every `student.*` write as guardian-only (`crates/hearth-api/src/student_ai_matrix.rs:624`). No new command gets an `Mcp` annotation, so none is reachable from a connected AI app.

### 7.2 How the test suites cover them

- **Authorization matrix** (`crates/hearth-api/src/matrix.rs`): one row per new command and per new attachment owner type with the expectations above. `every_command_has_a_row` (`:476`) fails until each exists; `matrix_holds` (`:484`) checks them. `unfiltered_lists_never_leak_a_sibling` (`:491`) gains `goals.mine` as June, asserting Eli's goal text never appears.
- **Test kit** (`crates/hearth-api/src/testkit.rs`): the Kit seeds for Eli one high-school transcript line with a file, a syllabus on Math 5, one target with an area row, a course row and a test row, a line link, a course link, and a goal, each in the step that creates its table. New placeholders `$ELI_LINE`, `$ELI_LINE_FILE`, `$ELI_TARGET`, `$ELI_REQ` are replaced in `matrix::fill` (`matrix.rs:416`) **before** `$ELI`.
- **Hosted isolation** (`crates/hearth-api/src/isolation.rs`): `no_cross_household_reads_or_writes` (`:367`) runs every registered command as household B's guardian and student against A's ids from the matrix payloads. `a_markers` (`:207`) gains the Kit ids `eli_line`, `eli_target`, `eli_req`, the syllabus text and Eli's goal text, so a leak of any of them fails.
- **Student sweep** (`student_ai_matrix.rs` `GUARDED`, `:582`): add `"transcript."` (S372, with `transcript.setMeta`), `"college."` (S376) and `"goals.get"` (S383); `never_mcp_drafts_or_community_for_students` (`:829`) then asserts students get `Forbidden` for each. `progress.balance` is already covered by `"progress."`. `eli_markers` (`:332`) gains Eli's goal text, `june_uses_everything` (`:561`) gains `goals.mine`, and `siblings_see_nothing_of_each_other` (`:958`) then covers goals.
- **Connected AI apps:** `commands::mcp::tests::addendum_2_text_never_reaches_an_ai_app` (`crates/hearth-api/src/commands/mcp.rs`, using its `as_app` helper) calls `mcp.tool.getProgress`, `mcp.tool.getGradebook` and `mcp.resource.studentSummary` for Eli with the Kit above and asserts their output holds none of the goal, syllabus or target text.
- **Export:** `export::tests::addendum_2_tables_export_and_scope` (§6).
- **Portable SQL:** `db::dialect::tests::sqlite_only_sql_does_not_grow` in every step that touches SQL; `db::postgres::tests::postgres_schema_applies` and `db::dialect::tests::rewritten_statements_run_on_postgres` with the CI `postgres` job green in every migration step (§6).
- **E2E:** `e2e/a11y.spec.ts` runs axe on every route at desktop, tablet and phone; `/student/me` and `/transcript/<eli>?tab=targets` are added to its lists.

### 7.3 Drift-guard tests (run at every phase gate)

| Question | Tests |
|---|---|
| 16 | `college::tests::ships_no_requirements` (hearth-core: a fresh database holds no `college_*` rows; there is no `packs/college` directory; `plugins::content::KINDS` equals the literal ten-entry list of v0.8.0); `seed::tests::demo_has_no_college_rows` (hearth-cli: the demo seed holds no `college_*` rows); `college::tests::target_needs_source_and_date` |
| 17 | `analytics::balance::tests::facts_only` (serialized `Balance` has no key containing target, flag, severity, threshold or norm); web `SubjectBalance.test.tsx` "uses no warning colours"; web `AboutMe.test.tsx` "accepts any path and requires nothing" |
| 18 | `grading::transcript::tests::credits_stay_the_guardians`; `grading::transcript::tests::gpa_is_stored_as_typed`; `college::tests::gaps_never_read_a_score` |

---

## 8. Out of scope, and DEFERRED items

**Not built (NO DRIFTING):**

- Any college's requirements shipped by Hearth: no sets, no baseline, no drafts, no plugin content kind, no feed windows, no feedwatch sources, no community sharing of targets.
- NCAA eligibility, Common App integration, admission odds, college search or rankings, deadlines tracking.
- GPA calculation, weighting, credit-from-hours, automatic level or "counts for high school" decisions.
- A graduation-year field, a count of school years left, or grade levels derived from any date (not in R28–R33; a planning field on every child leans toward assuming college).
- An area guessed for a subject (no pre-selection from compliance keys or titles); several areas on one line (a two-area course is two lines).
- A subject-balance flag, floor or target; balance on the student's progress page; sibling comparison.
- A "My plan" or gap view for students; "Counts toward" chips on any student screen; any prompt that assumes college.
- A school-profile or counselor-letter generator; household school-profile fields; diploma generation; the reading list or portfolio in the record zip. R33 names the transcript, course descriptions and syllabi; the reading list and portfolio already export on their own (Portfolio, reports).
- The AI course-description draft writing into a description: ADR-138 stands (accepting writes nothing); the guardian pastes the text.
- Changing Plugin API v1 (`courses.schema.json` gains no `area`); MCP exposure of any new command.
- Word/ODF uploads (`ALLOWED_MIME` unchanged); a phone tab for About me.

**Log in `docs/DEFERRED.md` (need a person):**

| Item | Why a person |
|---|---|
| Wording of the "Find a college's requirements" helper | A homeschool-admissions-literate reviewer should confirm the three steps and the C5 description against current college pages. |
| Default `college.search_url` | The maintainer picks the default search provider for releases (ADR records DuckDuckGo as the build default). |
| Plugin courses carrying an area | Adding `area` to `courses.schema.json` changes Plugin API v1; needs a v1.1 decision. |
| Word documents as attachments | Safe sniffing for `.docx` / `.odt` (zip containers) needs a reviewed approach. |

**ADRs to record in `docs/DECISIONS.md`** (from ADR-186; ADR-185 is the last one at the starting point): ADR-186 Addendum 2 scope, with the built list of §1 and the not-built list above with its reasons; ADR-187 subject balance built on course links, not categories; ADR-188 college targets are household-entered only; ADR-189 search link only, default DuckDuckGo, Hearth fetches nothing. Also recorded (in ADR-186 or their own ADRs, by S384): areas as labels mirroring CDS C5, never guessed; record fields on the transcript line with course defaults copied once, `Option` fields that keep stored values on edit; `completed` flag instead of reading `final_grade`, and "Total credits" as earned only; `course.list` carries no long texts (`course.get`); "Counts toward" links to a course count through its lines, nothing copied; gap engine counts only guardian-ticked and guardian-linked lines and never reads scores; goals under `goals.*` not `student.*`; new tables all carry `household_id` (export scope without new `?1`); new SQL uses `$N` placeholders (ADR-178).
