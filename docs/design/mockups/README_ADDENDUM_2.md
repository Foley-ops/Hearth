# Addendum 2 mockups

| File | Screen | Route |
|---|---|---|
| `SubjectBalance.dc.html` | Progress → Subject balance section with its evidence drawer (preview prop `student`: Eli / June) | `/progress` |
| `Transcript.dc.html` | Transcript, Record tab ("Rowan's transcript"): credits by area, GPA and grading scale, year tables with area, level, where taken, completed and high-school ticks, the College prep badge and "Counts toward" chips, and the course drawer of a past course with description, syllabus, materials, files and Counts toward | `/transcript/:studentId` (Record tab) |
| `CollegeTargets.dc.html` | Transcript, College targets tab (guardians only): "Find a college's requirements" helper, the gap grid with its evidence drawer (a test cell shows "Link a result"), and the C5-shaped target form with "Name shortcuts" for documents (preview props `panel`: grid / form, `missingSource`) | `/transcript/:studentId?tab=targets` |
| `StudentGoals.dc.html` | Student portal → About me → My goals, and the read-only goals on Settings → Students (preview prop `view`: student / guardian) | `/student/me`, `/settings/students` |

Read them the same way as the original mockups (see `README.md`). Words and rules are in `docs/addendum2/UI_SPEC_ADDENDUM_2.md` and `docs/addendum2/COLLEGE_PREP.md`; the gap grid's colours follow the one palette table in COLLEGE_PREP §4.4.

Sample data:

- Subject balance and goals use the demo household (Eli, 11, 5th grade; June, 1st grade) and its courses (Math 5, Language Arts 5, Civics block; Math 1, Reading 1, Read-aloud & history). The numbers are illustrative.
- The high-school record and college targets need an older child, so they show **Rowan**, a fictional 11th grader who exists only in these mockups. Never add Rowan to the demo seed. Rowan's grade labels are the guardian's entries; Hearth stores no graduation year.
- **Sample State University** and **Example College**, their requirements and `example.edu` addresses are invented to show the layout. Hearth ships no college's requirements (non-negotiable 16); in the product every row is typed by the family.
