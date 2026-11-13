# Hearth user guide

Hearth runs your homeschool on your own computer: the week's schedule, lessons and assignments, grades, books, what each child turns in, and what your state asks of you. Your household's data stays on your machine unless you turn on something that sends it.

## 1. Install

**Desktop (Windows, macOS, Linux).** Run the installer for your system. Hearth opens as a normal app and keeps its data in your user profile (on Windows, `%APPDATA%\app.hearth.desktop`). Early builds are not code-signed yet, so Windows may show a SmartScreen prompt: choose "More info" → "Run anyway" if you trust where you got it.

**Household server (optional).** To let children use Hearth from a tablet or another computer at home, open **Settings → Household server** in the desktop app and turn it on. Hearth then serves the same app on your home network (the settings page shows the address, for example `http://192.168.1.20:8737`). Nothing is exposed to the internet.

**Self-hosted server.** `hearth-server` runs the same app without the desktop shell; configure it with `hearth.toml` (see `hearth.example.toml`). Point a browser at it.

## 2. First run

The first screen asks for your name, a login and password, your household's name, your state, and your time zone. That makes you the **guardian**: the one account that can see and change everything.

Moving from another computer? Choose **Restore from a Hearth export instead** on the same screen and pick an export file (see §9).

## 3. Add students

**Settings → Students → Add student**: name, birthdate, grade, and a color. For each student you can:

- set a **PIN** (4–6 digits) for the student sign-in keypad;
- turn on the **younger-student layout** (big buttons, read-aloud, one task at a time);
- choose whether they may **see their grades** and **check off their own blocks**;
- note whether they **left a public school** to homeschool, and when homeschooling started (Texas uses this for the withdrawal letter).

Add your **term** under **Settings → Terms** (dates, school days, breaks such as Thanksgiving week) and your **courses** under **Settings → Courses** (grading scheme, category weights, which students take it, and which subject it counts toward).

## 4. Plan a week

Open **Week planner**. Each day has a column per student plus a shared "together" lane.

- **Add block**: a lesson, a meal, chores, park time, co-op, an appointment. Blocks can repeat (every weekday, Mondays and Wednesdays, and so on).
- **Drag** a block to move it, or drag its bottom edge to change its length. Every move offers **Undo**. For repeating blocks Hearth asks whether you mean this one, this and the following ones, or all of them.
- **Keyboard:** focus a block, press Space or Enter to pick it up, move it with the arrow keys (Shift+Up/Down changes its length), press Enter to drop or Escape to cancel. Items in **Unscheduled** have a **Schedule…** button that asks for a day and time.
- **Day rhythms** (Settings → Day rhythms) are reusable day templates: apply "Standard weekday" or "Co-op Wednesday" to a week in one step.
- **Shift unfinished forward** moves anything not done to the next school day, skipping breaks and leaving pinned blocks alone.
- The status pill cycles **Plan → Now → Done**.

**Today** shows each child's now and next, what needs you (work to grade, overlaps, carried-over work, compliance items), what's coming up, and reading this term. **Add a note or photo** saves a dated note about a child, optionally straight into their portfolio.

## 5. Textbooks and the assignment builder

**Books → Textbooks → Add a book** (scan or type the ISBN). Hearth keeps a book's **structure** (chapters, sections, page ranges, problem numbers) and **your private answer key**. It never stores the book's text or problems.

Enter the structure by hand (**Structure**), or import a structure pack someone shared. Then open **Build assignments**:

1. Pick a template (AoPS section, AoPS chapter review, Beast Academy lesson, workbook pages, read and narrate, writing draft → revise, or custom).
2. Choose the range of problems or pages, how your child answers (final answer, photo of work, typed, audio) and how it's graded (auto-check against your key, you grade it, or self-check).
3. Set the pace (which weekdays) and **Generate and schedule**. Assignments land in the child's lane, around breaks.

Type the answer key once (fractions, decimals and mixed numbers compare by value) and auto-checked work is marked the moment it's turned in.

## 6. Student sign-in on a tablet or browser

On the child's device, open Hearth's address (household server) and choose **Student sign-in**: tap your name, enter your PIN. Students see only their own schedule, work, books and (if allowed) grades. They never see a sibling's work or anything of yours, and they cannot reach the community.

- Older students get a desktop or tablet layout: Today, Assignments, Books, My grades, Portfolio. On a phone-sized screen the tabs move to the bottom.
- Turning in work: type answers, **Add photo** (the tablet camera opens), record a narration, then **Turn in**.
- Younger students get big day tiles, **Hear it** (reads the plan aloud), **Take a photo**, and **I did it**.

On the desktop app, **Hearth → Open student window…** opens a window locked to one child's portal; closing it needs a guardian password.

Grading: **Gradebook** lists everything turned in. **Review** shows each answer with its auto-check result, photos you can zoom, recordings, typed work you can comment on, a grade box shaped by the course's scheme, and **Return for revision**.

## 7. Compliance (Texas)

**Compliance** shows what your state asks, with sources and the date the rules were last checked. Texas treats a homeschool as a private school: no registration, no testing, no reporting. What Hearth tracks:

- **Written withdrawal letter** (for a child who left a public school): Hearth fills in the letter from your household data; attach proof of delivery and mark it done.
- **Bona fide curriculum**: Hearth maps your courses to reading, spelling, grammar, mathematics and good citizenship and shows any gap.
- **Program windows** such as the Texas Education Freedom Account application. Dates come only from Hearth's signed program feed: "Projected" until the state announces them, then the official dates, with every source and when it was last checked. **Add projected window to calendar** puts it on your planner; it moves by itself when official dates arrive.
- **Recommended**: attendance and a portfolio of work samples. Hearth builds attendance from completed blocks.

Other states' packs ship hidden until a maintainer verifies them. Nothing here is legal advice.

## 8. Portfolio, reports and calendars

Star any submission or photo (**☆ Star to portfolio**) or save a note from Today. **Portfolio** (click a child in the sidebar) shows samples by term with a monthly nudge when a subject is thin; **Build PDF** makes a portfolio with a cover, samples by subject, the reading log, attendance and hours, and grades if you want them. Report cards and the withdrawal letter also print to PDF.

**Calendar feeds:** subscribe to a household or per-child calendar (ICS) from your phone's calendar app; you can rotate the link at any time.

### Assessments and transcripts

Gradebook → **Assessments** keeps results from outside tests (scale score, percentile, the score report) and charts them over time. Install an assessment pack from Plugins to give a placement check: pick the child and **Give to…**; it appears on their My Work. Answers to written, upload and read-aloud items wait for you under **Needs your scoring**; then the report shows the skills profile and the pack’s placement. The bundled Demo Math Check is only a demonstration and says so.

Portfolio → **Transcript** lists courses, final grades and credits by school year. **Add this year’s courses** copies your courses with their gradebook averages; set each final grade and the credits you award, then **Build transcript PDF**.

### Community and code plugins

**Community** appears in the sidebar only when your Hearth has a community server. Sign in with your community account (and agree to the code of conduct) to see your groups. Post a local event with a park or library, never a home address; other parents can add it to their calendar. Use **Report** or **Block** on any message that breaks the rules. Students never see the community.

On **Plugins**, **Install code plugin** shows what the plugin asks to do; untick anything you do not want to allow. A plugin's reports have a **Run** button.

## 9. Backups and moving your data

Hearth makes a backup every day (the database plus every photo and file) and keeps the last 14 days. **Settings → Backup** lets you choose the folder (an external drive or a synced folder is a good idea), change how many to keep, **Back up now**, and **Restore…** any backup after previewing what would change. A restore first saves a backup of how things are now.

**Settings → Export / Import** downloads everything in open formats: a full export (JSON plus every file) or one CSV per table. On a new computer, restore a full export from the first-run screen.

### Privacy

Settings → **Privacy** shows what you have agreed to and when. **Download everything** saves all of your household's data (JSON plus your files). **Delete everything** removes your household, your children's records and every file from this Hearth; type your household's name to confirm. It cannot be undone.

### Hosted Hearth

If you use a hosted Hearth instead of the desktop app, sign up with **Create a household** on the sign-in page. Under Settings → Students you will find your family's **student sign-in link**: open it once on each tablet or computer your children use. Backups and content packs are handled by the people who run the server.

## 10. Getting help

If something looks wrong, check **Settings → Backup** first: a restore can undo almost anything. Hearth never sends your data anywhere unless you turn on a feature that says so.
