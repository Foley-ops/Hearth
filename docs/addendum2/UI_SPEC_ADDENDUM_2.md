# UI specification — Addendum 2 screens

Same look and rules as `docs/design/UI_SPEC.md` and `docs/addendum/UI_SPEC_ADDENDUM.md`: Inter for text, Space Grotesk for headings, white cards (`#FFFFFF`, border `#DDE1E8`, radius 14px) on `#F4F5F7`, ink `#161B26`, muted `#545D6E`, accent `#2952CC`, chips 11px bold uppercase, buttons 40px high. Tokens in `docs/design/tokens.json`. The guardian sidebar is unchanged (no new nav item: the record is reached from Portfolio → Transcript as today). The data in the mockups is sample data; the teen "Rowan" and both colleges are fictional and exist only in the mockups. Behaviour and rules are in `COLLEGE_PREP.md`.

## 1. Settings → Courses (changed) — no new mockup

- New card **Subjects** above the course list: one row per subject with its name, its compliance subjects (small grey text) and an **Area** select (the ten areas of COLLEGE_PREP §2.1, plus "No area"). Saving a row calls `subject.update`. A one-line note: "Areas group your courses on Progress → Subject balance and on the transcript. They're labels only."
- The new-subject dialog gains the same Area select, starting at "No area". Nothing is pre-selected; the guardian picks.
- The course dialog gains, under the existing fields: **Level** select (Not set, Standard, Honors, AP, IB, College, Other), **College prep** checkbox, and a collapsible **Record** section with **Description**, **Syllabus**, **Materials and booklist** (text areas with character counters; loaded with `course.get` when the dialog opens) and **Files** (the existing upload control, owner type `course`; "Save Word files as PDF first."). When any child enrolled in the course has a college target, the dialog also has a **Counts toward** multi-select of those children's target rows, labelled "<child> · <target> · <row>" (COLLEGE_PREP §4.5).
- Course rows show the **College prep** badge after the title, then any "Counts toward" chips (§5).

## 2. Progress → Subject balance — `SubjectBalance.dc.html` (route `/progress`, new section)

- Placed after "Worth a look" and before "Reading". H2 "Subject balance", subtitle "<Name> · school year" with a **school year** select (current year first, then earlier years that have data). The page's student pills choose the child; the 4 weeks / Term / Year control does not apply here and the card says "Whole school year".
- **Bar measure** segmented control: Work done (default) · Time · Credits.
- Table, one row per area with anything this year, in fixed area order: area name; a single-colour neutral bar (`#9FB2EA` fill on `#EEF0F3` track) sized to the chosen measure, with its value at the end; then columns Courses (titles, comma-separated, each with the College prep badge when tagged) · Lessons done · Assignments done · Linked time (h m) · Credits.
- Grey line under the table: "Nothing recorded in <school year> for: Science, World language, Computer science, Arts, PE & health, Electives, Other."
- Two notes in muted text, each only when non-zero: "1 subject has no area yet · Set areas" (link to Settings → Courses); "31 h of learning time isn't linked to a lesson or assignment, so it isn't in any area."
- "What counts here" toggle with one paragraph: courses through their subject's area, lessons and assignments done this school year, time from done blocks linked to a lesson or assignment, credits you entered on the transcript; reading log and unlinked blocks aren't counted.
- Selecting a row (button with the row's accessible name) opens the **evidence drawer** on the right (full-width sheet on narrow screens): heading "Math · 2026–27", a list grouped Courses / Lessons done / Assignments done / Time / Transcript lines with dates and amounts (courses with their College prep badge and, for a guardian, "Counts toward" chips), and the rule sentence. Close button and Esc.
- No red, amber or green; no targets; no AI button; no student-to-student view.

## 3. Transcript: the Record tab — `Transcript.dc.html` (route `/transcript/:studentId`, changed)

- Breadcrumb "Portfolio › Transcript". H1 stays "<Name>'s transcript" (`transcript.title`). Header facts: the grade label (the guardian's entry, as today). Two buttons: **Build transcript PDF** (primary) and **Export record** (secondary, downloads the zip of COLLEGE_PREP §3.7). A checkbox "High-school courses only" next to them applies to both.
- Tabs, for a guardian: **Record** (default) · **College targets** (`?tab=targets` opens it). A co-teacher sees the Record content with no tab bar.
- **Record tab:**
  - Filter pills: All · High school · College prep.
  - Card "High-school credits by area": one compact row per area with earned credits and, in blue, "+1 in progress"; Science shows "of which lab 2"; a total row; a muted line "3 lines aren't marked as high school and aren't counted." No bars, no targets.
  - Card "GPA and grading scale": three text fields (GPA, scale, grading scale) and the line "Hearth prints these exactly as you type them. It doesn't calculate a GPA."
  - One card per school year (newest first) headed "2026–27 · 11th grade" (the line's grade label): a table with columns Course (title, College prep badge, Counts-toward chips) · Area · Level · Where · Final grade · Credits · Completed (checkbox) · High school (checkbox). Lines with a syllabus or files show small "Syllabus" / "2 files" markers. Final grade and credits stay inline-editable as today.
  - Buttons: **Add this year's courses** (as today) and **Add a past course**.
  - Selecting a course title opens the **course drawer**: title, school year, Area, Level, Where taken + provider, Credits, Final grade, Completed, Counts for high school, College prep, Lab science (Science only); **Description**, **Syllabus**, **Materials and booklist** text areas; **Files** (upload, list with name, size and remove; course files listed under "From the course"); **Counts toward** multi-select of the child's target rows (shown only when the child has a target; links through the course appear as fixed chips "through the course"); Notes; Save / Delete line (deleting also removes the line's files). The AI "Course descriptions" draft is unchanged: it lands in the drafts inbox and the guardian pastes from it.
  - **Add a past course** dialog: the same fields as the drawer, with School year as a free field ("2024–25") and Completed checked by default.

## 4. Transcript: the College targets tab — `CollegeTargets.dc.html` (`/transcript/:studentId?tab=targets`, guardians only)

- With no target yet, the tab shows only the helper panel and **Add a target**. No other screen mentions or prompts for targets.
- **Find a college's requirements** panel (open by default until the first target exists): a "College name" field; three numbered steps; buttons **Search the web**, **Find its Common Data Set** (both external links, shown only when a college name is typed and `searchUrl` is set) and **Copy search text**. The text, exactly (COLLEGE_PREP §4.1 and the mockup use the same words):
  1. "**Start on the college's own admissions site.** Look for its page for homeschooled applicants and its first-year course requirements. Note any extra documents it asks homeschoolers for."
  2. "**Find the college's Common Data Set** for the newest year. Section C5 is a table of high-school units required and recommended in each subject."
  3. "**Copy the units, any courses they name** (like Algebra II), their test policy and the documents they ask for. Keep the page address and today's date; requirements change, so check again before applying."
  - Footer: "Search links open in your web browser; Hearth itself fetches nothing. Hearth doesn't know any college's requirements and doesn't check them. Nothing here is admissions advice."
- **Targets grid:** a card "<Name>'s targets" with **Add a target**. Columns: requirement (row header) then one column per target, headed by the college name, entry term, "Checked Nov 30, 2026 · source" link, and Edit. Row groups: Areas (one row per area any target names, plus Lab science and Total), Courses, Tests, Documents, Notes. An empty cell is "—". Stale column heads show the grey "Checked over a year ago. Colleges change requirements; check the source again." line.
- **Cell palette** (identical to COLLEGE_PREP §4.4 and the mockup's `P` map):

| Colour | Background / text | Cell texts |
|---|---|---|
| Green | `#DDF0E4` / `#1C5432` | "Met · 4 of 4", "Recorded · <test> <date>", "Ready" |
| Blue | `#E3EAFB` / `#1B3A94` | "3 of 3 with 1 in progress", "In progress · Algebra II (2026–27)" |
| Amber | `#FCEBD2` / `#7A4106` | "Short 1 · 2 + 1 in progress of 4", "Not linked yet" (required course), "Required · none recorded" (required test) |
| Grey | `#F1F2F5` / `#3C4556` | "Recommended · 3 of 4", "Recommended · not linked", "Optional", "Not considered", "Not yet", "Check by hand · …" |

- Under the grid, facts only, one line per target with a short required area: "Still to go after in-progress courses, for Sample State University: English 1."
- **Evidence drawer** for a cell: requirement as entered with Required/Recommended, source link and date checked, "Counted" list (title, year, credits, Completed / In progress, "linked by you" or "linked by you, through the course"), "Not counted" list (lines of that area not marked high school; "Linked course, no transcript line yet"), and the computation sentence. For a test row: the linked results with name and date (never the score) and an Unlink button, and a **Link a result** select listing the child's results by test name and date ("No results recorded for <Name> yet." when there are none).
- **Add/Edit target** (full-width card replacing the grid, with Cancel): Target fields (College name*, Program or entry term, Source address*, Date checked*, Common Data Set year); **Units by area** table shaped like C5 with Required and Recommended number inputs per area row, an indented "Lab science (of the science units)" row and a "Total academic units" row, plus the Social studies helper text; **Specific courses**, **Tests** and **Documents asked for** row lists with "+ Add" buttons (tests a policy select; documents a Ready checkbox and, under the list, chips labelled "Name shortcuts" that only fill in a new row's name); **Notes**; each row's "Same source" link expands to its own source address and date. Save / Delete target. Inline error for missing source or date: "Add where you found this and when you checked it."

## 5. College prep badge and "Counts toward" chips (everywhere courses are listed)

- **Badge:** pill "College prep" (`#E3EAFB` / `#1B3A94`, 11px bold uppercase, radius 999px), after the course title, in: Settings → Courses, Gradebook course list, Lessons course list, the Compliance coverage table, the record lines, the Subject balance table and drawer, the gap evidence drawer, and the student's My grades.
- **Chips:** "Counts toward: <college> · <row>" in grey (`#F1F2F5` / `#3C4556`), after the badge, **for guardians only**, where each course has its own row: Settings → Courses, Gradebook course list, Lessons course list, the record lines, the Subject balance drawer and the gap evidence drawer. Never on a student screen, never for a co-teacher; the Compliance coverage cells and the balance table's Courses column (comma-separated titles) carry the badge only.

## 6. Student portal → About me — `StudentGoals.dc.html` (route `/student/me`)

- Student top bar as in `StudentProgress.dc.html`, with a new last nav item **About me** (desktop and tablet). The younger layout's header avatar links here; the page then uses the younger type scale. The phone tab bar is unchanged.
- H1 "About me". Card **My goals**: the line "There's no wrong answer, and you can change it any time."; text area "Colleges I'm hoping for" (placeholder "Any you're thinking about. It's fine to leave this empty."); text area "After school, I'd like to…" (placeholder "Anything: college, a trade, the military, a job, an apprenticeship, travel, something else."); character counters (1,000 each); **Save** (primary); "Saved 2 minutes ago" after saving; footer "Your parent can read this. Nobody else sees it."
- No college list, no suggestions, no AI, no grades or credits on this page.

## 7. Settings → Students (changed) — shown in `StudentGoals.dc.html` (preview prop `view = guardian`)

Each student's card gains a read-only block "Goals, in <name>'s words": "Colleges" and "After school" as quoted text with "Written Nov 28, 2026", or "<Name> hasn't written any goals yet." No edit control. Nothing else on the card changes.
