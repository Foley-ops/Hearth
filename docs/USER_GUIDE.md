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
- **Deleting a block** removes it from the planner, Today, the student portal and the calendar feed. If any of its days were marked done or skipped, Hearth keeps that history: the done and skipped time still counts on Progress, and the block stays in **Download everything** and the CSV/JSON exports, marked deleted (with its title and notes). **Delete everything** (Settings → Privacy) removes it. The **Undo** right after adding a block removes it completely.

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

- Older students get a desktop or tablet layout: Today, Assignments, Books, My progress (only if you turned on their progress page, §10), My grades (only if allowed), Portfolio, About me. On a phone-sized screen the tabs move to the bottom.
- **About me** is where a child writes **My goals** in their own words: "Colleges I’m hoping for" and "After school, I’d like to…" (any path: college, a trade, the military, a job, travel, anything). Both are optional, up to 1,000 characters each, and saved with **Save**. Only the child can change them; you can read them under Settings → Students (§14). Siblings never see them. Younger students reach About me by tapping their picture at the top of their day. On a phone-sized screen it has no tab: add `/student/me` to Hearth’s address.
- Turning in work: type answers, **Add photo** (the tablet camera opens), record a narration, then **Turn in**.
- Younger students get big day tiles, **Hear it** (reads the plan aloud), **Take a photo**, and **I did it**.
- If you turned on AI helpers for a child (§11), they show in the portal with an **AI helper** label: a **Hint** button on problems, **Ask the writing coach** on typed work, **Practice quiz**, **Word help**, and **Speak instead of type**. They are built for tablets and desktop browsers. Word help and dictation have not yet been checked on real iPads and Android tablets. Each child's **Aa** button (**Reading options**) sets easier-to-read text and the **Hear it** button.
- The microphone (dictation) works only over a secure connection or on the computer Hearth runs on. On a tablet that opens the household server at a plain `http://` address, the child sees "The microphone needs a secure connection. Ask your parent."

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

Portfolio → **Transcript** lists courses, final grades and credits by school year. **Add this year’s courses** copies your courses with their gradebook averages; set each final grade and the credits you award, then **Build transcript PDF**. The high-school record, its PDFs and college targets are in §14.

### Community

**Community** appears in the sidebar only when your Hearth has a community server. Sign in with your community account (and agree to the code of conduct) to see your groups. Post a local event with a park or library, never a home address; other parents can add it to their calendar. Use **Report** or **Block** on any message that breaks the rules. Students never see the community.

Plugins are covered in §12.

## 9. Backups and moving your data

Hearth makes a backup every day (the database plus every photo and file) and keeps the last 14 days. **Settings → Backup** lets you choose the folder (an external drive or a synced folder is a good idea), change how many to keep, **Back up now**, and **Restore…** any backup after previewing what would change. A restore first saves a backup of how things are now.

**Settings → Export / Import** downloads everything in open formats: a full export (JSON plus every file) or one CSV per table. On a new computer, restore a full export from the first-run screen.

### Privacy

Settings → **Privacy** shows what you have agreed to and when. **Download everything** saves all of your household's data (JSON plus your files), including deleted planner blocks kept for their done or skipped history, marked deleted. **Delete everything** removes your household, your children's records and every file from this Hearth; type your household's name to confirm. It cannot be undone.

### Hosted Hearth

If you use a hosted Hearth instead of the desktop app, sign up with **Create a household** on the sign-in page. Under Settings → Students you will find your family's **student sign-in link**: open it once on each tablet or computer your children use. Backups and content packs are handled by the people who run the server.

## 10. Progress

**Progress** (in the sidebar, between Gradebook and Books) shows how each child is doing over time. Only guardians see it. Every chart, trend and flag is worked out on this computer from your own records. AI never makes these numbers. If you turn AI on, it can explain them, and that is all.

Pick a child and a range at the top: **4 weeks**, **Term** or **Year**.

### Worth a look

Hearth compares each child only with their own past work, never with a brother or sister. It checks every night and again when you open the page. When something stands out, a card appears under **Worth a look**. Each card shows:

- the area (Reading, Textbooks, Grades or Habits) and when it started;
- a title that says what Hearth found, for example "Sections are taking longer in *book*";
- the numbers behind it, and **Rule:** the exact rule that was met.

The buttons on a card:

- **Show chart** jumps to the chart the flag comes from.
- **Snooze 2 weeks** hides it for two weeks.
- **Dismiss** removes it. It comes back only if things change and it happens again.
- **It's a harder or longer book** (on a long-book card) tells Hearth that book was expected to take longer.
- With AI features on (§11): **Explain (AI)**, **What could help? (AI)**, and on a behind-plan card **Catch-up plan (AI)**. Their answers are drafts for you to read. The flag itself never changes.

At most three cards show at once. The rest wait under "*n* more to look at", most serious first. When there is nothing to show, you see "Nothing unusual for *name*. Everything is within their usual range."

| Flag | What it means | Needs at least |
|---|---|---|
| Section slowdown | A textbook section took more than twice the child's usual time for that book, or the last 3 sections were all slower than most | 5 finished sections with time recorded |
| Behind plan | The child is 3 or more sections (or about a week) behind the book's plan | a plan: the book's start date and pace |
| Reading pace drop | Reading over the last 4 weeks fell below 60% of the usual weekly amount | reading logged in 8 of the last 12 weeks |
| Long book | A book took more than twice as long as recent books, and you didn't mark it as harder or longer | 5 finished books |
| Grade drift | The smoothed grade trend in a course dropped well below the child's usual range | 8 graded items in the course |
| Slow slide | Small drops in a course that add up over time | 10 graded items in the course |
| Grades dropped in a row | 3 graded items of the same kind in a row, each lower than the one before | 4 graded items of one kind |
| Tests lag behind practice | Practice scores are 20 or more points higher than quiz and test scores over 4 weeks | 3 tests and 6 practice items |
| Most right answers come with hints | Right-on-the-first-try is 25 or more points higher with the hint tutor than without it | 10 problems with hints and 10 without |
| Unfinished work piling up | Blocks left undone in a subject went up 3 weeks in a row | 3 whole weeks of schedule |

The usual range for grades comes from the child's first scored items in the course this term. Hearth uses built-in thresholds and saves the numbers and thresholds with every flag, so you can always see why it appeared.

### The charts

Every chart's title says what it shows. Under each one, **What am I looking at?** explains it in one plain sentence, **Show the numbers** shows the same data as a table, and **Download CSV** saves it.

- **Reading.** Days to finish each book: one bar per finished book, oldest first, with a line for the typical time of the last 5. Books you read together are marked. Next to it: chapters (or pages) read per week over the last 12 weeks.
- **Textbooks** (pick a book). Section times: one bar per section, in book order, for about how many minutes of active work it took, and a dot for how many calendar days it spanned. Minutes come from time in the student portal, so they are approximate. The shaded band is the child's usual range for that book. Plan vs. done: a dashed planned line, a solid done line, and the likely finish date with its range. Right on the first try, by section: one square per section, colored by how many auto-checked problems were right on the first try (gray means nothing checked yet). With AI on, **Make a review plan (AI)** sits here.
- **Grades** (pick a course). Grades over time: one mark per graded item (circles for practice, squares for quizzes and tests, diamonds for projects), a smoothed trend line, and a gray band for the usual range. Mastery levels are drawn as percent but are not used for the range or the flags. Practice and tests: weekly averages over the last 8 weeks; mastery levels count as percent in them, and the note under the chart says so when a shown week has one. The title compares the practice and quiz averages over those 8 weeks (mastery levels left out), and the sentence under the chart gives the gap (when a practice-and-tests flag is showing, both come from the flag instead). Right on the first try, with and without hints: this appears once a child has used the hint tutor. A problem counts as "with hints" when the hint tutor gave a hint on it before the child's try.
- **Habits.** Planned and done school hours per week. The line counts blocks whose time passed without being marked done.

Plugins you installed can add their own reports at the bottom, under **More reports** (§12).

### Your child's own progress page

Under **Settings → Students → Progress pages** you can give each child a page of their own:

- **Let *name* see their progress page** adds **My progress** to their portal: books finished this term on a bookshelf, reading streak, quickest finish, biggest read, textbook sections done, and a "Getting faster" note when their section times go down.
- **Show a trend arrow for each class** adds an up, steady or "a little lower lately" arrow per class. Without it the page says "Ask your parent about how your classes are going."
- **Younger-student page: just the bookshelf and stickers.**

The child's page never shows warnings, percentiles or brothers and sisters.

## 11. AI

AI is off until you turn it on, and all of Hearth works without it. When it is on, the **(AI)** buttons only make drafts. Nothing they write changes your records or is sent anywhere until you accept it. Student helpers you turn on (see Student helpers, below) answer your child directly: Hearth checks each reply first, and you can read every conversation. **Translate** and **Voice typing** (see Accessibility, below) show their result straight away.

Open **Settings → AI**. The box **What leaves this computer** counts how many features run on your own computer and how many may use the cloud. Names are replaced before anything is sent (your children become "Student A" and so on). The page has six tabs: **Providers**, **Features**, **Students**, **Connected apps**, **Drafts inbox** and **AI log**.

Hearth's AI features are tested with a stand-in model. How well a real model does each job has not yet been reviewed by educators or maintainers. Read every draft before you accept it.

### Providers: where the AI runs

- **Add local** connects a model running on this computer: Ollama, llama.cpp, LM Studio, or any OpenAI-compatible server. For Ollama the address is `http://localhost:11434/v1`.
- **Add cloud** connects Anthropic or any OpenAI-compatible service. The address must start with `https://`. Your API key is kept in your system keychain (or encrypted on the server), never in your data or exports.

Hearth lists each provider's models. **Check** tests what a model can do: **Tools**, **JSON output**, **Images**, and how much text it can take. **Use for** lets you pick a model for **Everyday tasks**, **Photos and pages** or **Long documents**.

For a cloud provider you can set a **Budget** per month. AI requests stop when it is used up and start again next month. Hearth doesn't ship a price list, so type the model's input and output prices ($ per million tokens). A cloud model that has a budget but no prices is not used.

**Words never to send**: one per line. Add your address, town, church or anything else private. Your family's names are already replaced.

On a hosted Hearth, providers must be public services.

**Speech on this Hearth** (on the same tab) turns recordings into text (whisper.cpp, for narrations and dictation) and reads text aloud (the Kokoro voice). Both run where Hearth runs, and recordings never leave it. **Not yet available out of the box:** the speech and voice programs aren't included with Hearth yet, so the card says "The speech program isn't installed with this Hearth yet." Whoever sets up your Hearth can put the programs next to it. After that:

- **Download a speech model**: Hearth downloads the file from whisper.cpp's official repository and checks that it has the exact size and fingerprint (SHA-256) of the official model; a file that doesn't match is deleted, and the card says why. Or choose **Use a model file on this computer**.
- **Use a Kokoro folder on this computer** adds the voice; **Try it** plays a sample.

Without the Kokoro voice, read-aloud uses your device's own voice. On a hosted Hearth, the server operator sets up speech.

### Features: what AI may do, and where

Each feature has its own row: an on/off switch, **Runs on** (**Automatic (local first)**, or a model you pick), and **Data it sends**. Every feature starts off. A local model is used first; the cloud is used only where you allow it. The kinds of data:

- **No household data** (for example, explaining a word).
- **Planning data**: schedules, course and textbook structure, book titles. Stays here unless you allow the cloud.
- **Student work**: answers, grades, reading logs, progress. Stays here unless you allow the cloud for that one feature.
- **Sensitive notes**: health, learning differences, behavior. These never leave this computer.

The cloud choice for each feature is **Never to the cloud** (the default), **Cloud for requests with no household data**, **Cloud, planning data only**, or **Cloud, student work too**. You only see the choices up to the kind of data that feature sends. The features that read your children's photographed work (reading answers from photos, handwriting) say "Photos are sent as they are: a name written on the page is not hidden." **Draft the structure from photos** sends its contents-page photos as they are too, without that note. Read aloud, Narration transcription and Voice typing use only the speech programs on this Hearth, so nothing leaves.

On a hosted Hearth, student work is never sent to a cloud model yet. That needs a separate parental-consent step that hasn't been built.

**Plugins that can use AI** lists each installed plugin you allowed to ask a model. Each has its own switch, off until you turn it on (§12).

Each feature adds a button ending in **(AI)** where you need it. A button appears only when its feature is on and a model is set up. While AI works you see "Writing a draft…", then "Draft ready: … Nothing changes until you accept it." Co-teachers can use many of these buttons too. Their results go to your drafts inbox.

| Area | Buttons, and where to find them |
|---|---|
| Planning | Week planner → **Plan with AI**: **Draft a plan** for a week, **Plan a project**, **Build a unit study**, **Plan an outing**, **Suggest a day rhythm**. Week planner: **Co-op agenda (AI)**. Books → Textbooks: **Draft a syllabus (AI)**. Progress: **Catch-up plan (AI)**. |
| Making materials | A textbook's structure page: **Practice like this**, **Spaced review quiz**, **Decodable story**, **Vocabulary and flashcards**, **Word problems**, **Draft the structure from photos** (copies the contents page's titles and page numbers only). Gradebook: **Rubric**, **Vocabulary and flashcards**, **Word problems**, **Printable worksheet**. Books → Reading: **Chapter questions**, **Narration prompts**, **Adapt a passage**. |
| Grading and feedback | Review: **Suggest feedback** (a suggested score with quotes from the work; you set the grade), **Read answers from photos** (unclear answers are left for you), **Transcribe** (handwriting, or a recorded narration), **Look for a pattern** in wrong answers. |
| Progress | Today: **This week's digest**, drafted early each Monday while it is on, or **Write the digest now (AI)**. Progress cards: **Explain**, **What could help?**. Progress → Textbooks: **Make a review plan**. Assessments: **Explain this placement** and **Explain** for outside test results. |
| Letters and documents | Drafts inbox tab: **Draft message (AI)** for a tutor, co-op, school or relative (accepting never sends it). Gradebook: **Report comments**, also drafted on their own the Saturday before each term's last week while it is on and one of your models may take its data (once per student per term, skipped for a student who already has that term's comments). Portfolio: **Caption samples**, **Term narrative**. Transcript: **Course descriptions**. Compliance: **Write it in my words (AI)** for a letter; it can't add a legal duty that isn't in your state's pack. |
| Records, research and library | Drafts inbox tab: **Ask (AI)** answers questions about your own records and lists the records it used. Compliance: **Ask (AI)** answers only from your state's verified pack and cites it. It says when the pack doesn't answer the question, and program dates come from the signed program feed with the date they were last checked. Library: **Explain (AI)** for a research study, **Find materials (AI)**. Today: **Log by voice (AI)** turns "30 minutes of fractions and a nature walk" into suggested done blocks. |

For **Word problems**, list each child's interests under **Settings → AI → Students** (one per line, up to 10).

Some text boxes say "Don't include health or learning details: this may be sent to the AI model you set up." Please follow that. Hearth can't yet detect such details in what you type.

### Drafts inbox

Everything an **(AI)** button writes waits under **Settings → AI → Drafts inbox**. Each draft has a chip (**AI draft**, **Plugin draft**, or "From *app*" for a connected AI app), a summary, and where and how it was made: on this computer or in the cloud, the model and the prompt version.

- **Accept** applies it through the same steps and checks as making the change by hand.
- **Edit** opens **Edit before accepting**, then **Accept edited**.
- **Discard** throws it away.

Hearth marks things to check, such as **Check numbers**, **Check names** or **Check quotes**. A draft whose work starts on a day already past (such as catch-up work) says **Dates have passed**; you can still accept it. Accepted documents go to **Kept documents**, where **Print (PDF)** prints them.

### AI log

**AI log** lists every AI request and refusal: when, who asked, for which feature or app, what kind of data, where it went (local or cloud), tokens, cost and the result. It never stores the text itself. Filter it, or **Download CSV**.

### Student helpers

**Settings → AI → Students** has a card for each child. Every helper is off for every child until you turn it on:

- **Hint tutor**: hints on assignment problems, never answers.
- **Writing coach**: asks questions about drafts, never rewrites.
- **Read-aloud**: reads pages and instructions out loud, and explains words (word help). It uses the natural Kokoro voice only once that is set up; otherwise the device's own voice.
- **Dictation**: speak instead of type. It works only once the speech program is set up (see **Speech on this Hearth**, above).
- **Practice quiz**: a short self-check on the current section.

Student helpers use only a model on this computer, never the cloud. If none is ready, the card says **Not set up yet**. A child in younger-student mode can have only Read-aloud and Dictation.

**Change limits** sets minutes a day for the hint tutor, writing coach and practice quiz (20 unless you change it) and hints per problem (3 unless you change it, up to 10). Each child can also use word help 40 times, start 10 quizzes, and dictate 60 times a day.

The hint tutor, writing coach, word help and practice quiz are always off on quizzes and tests and while a child is taking an assessment (dictation and **Hear it** stay). The hint tutor, writing coach and dictation stop once the work is turned in. You can also switch helpers off for a whole course or for single assignments under **Where helpers are off**, on the Helper conversations page (below).

What your child sees:

- **Hint** next to each problem on work answered with final answers or photos. Hearth gives the model your answer for that one problem privately, so it can steer. Hearth then checks every reply before your child sees it. A reply that gives the answer, works the problem, runs too long, uses a name, or is written in a way Hearth can't check is blocked, and your child gets a safe hint instead. The panel shows hints and minutes left. Without your key for that problem, the helper says it can't help with it yet.
- **Ask the writing coach** on typed work. It reads the last saved draft (at least 15 words) and only asks questions. A reply that rewrites the writing, or tells instead of asks, is replaced with a safe question.
- **Word help**: tap or select a word to see a plain meaning and an example, and hear it.
- **Practice quiz** on an assignment: a few questions that aren't graded, checked by Hearth.
- **Speak instead of type**: up to a minute, turned into text on this Hearth. Your child sees what was heard and chooses **Add it**.

Word help and the practice quiz say "The helper can make mistakes." and have **This looks wrong**, which shows up for you. The hint tutor and writing coach tell your child that you can read the conversation.

**Reading conversations.** Once a child has used a helper, their card shows **Read conversations (*n*)**. It opens **Helper conversations**. There you can pick a child, show **Only conversations with blocked replies**, and open each one. Blocked replies are labelled (for example "Blocked: gave the answer"). **Show what the AI wrote (hidden from *name*)** shows what was held back. Review also links to **Helper conversations on this work**.

### Accessibility

**Settings → Accessibility** sets things for you:

- **Display**: **Standard** or **Easier to read** (bigger letters, more space, a soft background). It uses Atkinson Hyperlegible, a font made to be easy to tell letters apart, which comes with Hearth and works offline.
- **Show a Read aloud button** adds **Read aloud: this page**. It uses the Kokoro voice when that is set up and the Read aloud feature is on, and otherwise your device's own voice. It works with AI off.
- **Voice typing** puts a microphone on text boxes. Your voice is turned into text on this computer and isn't kept. It needs the Voice typing feature on in **Settings → AI → Features** and speech set up.
- **Translate pages into** a language. It needs the Translate feature on. Then **Translate** turns the page you are on into that language. A banner says "It may have mistakes," and **Show original** brings the English back. Your notes and your children's own writing and answers stay in English and are never sent. Other text on the page, such as grades and progress, is sent to the model you chose for Translate, with names replaced. It goes to the cloud only if you chose **Cloud, student work too** for Translate. Community pages aren't translated, and children's pages have no translation. Hearth itself ships in English only.

**Reading options** on the same page sets each child's display and **Hear it** button. Children can change these themselves with the **Aa** button.

## 12. Plugins

Plugins add courses, assignment templates, library resources, research, calendar dates, textbook structures, and more. **Content packs** are data only. **Code plugins** run sealed off and can do only what you allow.

**Installing.** On **Plugins**, choose **Install from file** and pick a `.hpack` file. The install screen shows:

- who made it, and its signature. "Hearth knows this key" means the Hearth maintainers' key, or a key your server operator chose to trust. A package signed with a key Hearth doesn't know is marked so, and the name isn't confirmed. An unsigned package needs you to tick **I understand the risk; install it anyway**. A package whose signature doesn't match never installs. (The key Hearth ships with is still a development key until the maintainers replace it.)
- **It asks to**: each permission in plain words, with a box you can untick. Permissions that read your children's work are marked **Student data**.
- **It wants to know when**: the events it listens for, like "Work is graded".

**Using.** A code plugin can add a page to the sidebar, a card on Today, a report on Progress (**More reports**), a section on a child's Portfolio page, or assignment templates. Its actions are buttons on the Plugins page. Anything a plugin wants to change comes to you as a **Plugin draft** in the drafts inbox. A message it drafts is never sent by Hearth.

**Updates.** If a new version asks for more permissions, it waits ("An update … is waiting for your approval") until you choose **Approve version …**. The current version keeps running until then.

**AI.** A plugin you allowed to "Ask the AI model you set up" gets its own switch under **Settings → AI → Features → Plugins that can use AI**, off until you turn it on. It follows your AI settings, can never send sensitive notes, and shows up in the AI log.

**Turning off and removing.** The **On** switch hides what a plugin added; nothing is deleted. **Uninstall** first shows what will be removed and what of yours stays. Then choose **Uninstall and keep my data**.

**Settings → Plugins** has:

- a **Kill switch** (**Turn off all code plugins**) that stops every code plugin at once;
- **Pause** for one plugin. A plugin that fails five times in a row is paused for you, with a notice on Today and a **Resume** button;
- **Settings** for a plugin that has its own settings. Change them and choose **Save settings**. Hearth checks them first and tells you under a setting what is wrong; the plugin then starts again with them. If it does not start, your old settings stay. While the kill switch is on, settings can be read but not changed. Only guardians see this;
- **Allow in AI apps**, for a plugin that offers its actions to AI apps. It starts off. Turned on, AI apps you connected with **Draft** access (§13) can run that plugin's actions. They can only propose changes, which wait in your drafts inbox; the plugin's files and messages stay in Hearth, and while an app runs it the plugin can't save its own data or reach the internet. Turning it off takes the actions away at once. While the plugin is paused or off, or the kill switch is on, the switch can stay on but apps can't run its actions, and the page says so. An update that adds actions turns it off until you turn it on again;
- **Host calls**: every time a plugin asked Hearth for something, whether it was allowed, and how much data moved.

**What plugins can't do.** Plugins never show anything to students: the student portal has no plugin pages. They can't read answer keys, settings, passwords, the community or another plugin's data. They can't change anything themselves. They reach the internet only for the sites you approved. A plugin that reads progress or compliance runs only for guardians, not co-teachers.

## 13. Connecting an AI app

Hearth can let an AI app (a desktop assistant or an agent that supports MCP, the Model Context Protocol) read your Hearth data and suggest changes. This is separate from §11: the app uses its own AI. Before you connect one, know this: "An AI app may send what it reads, including names, grades, reading logs and progress, to its own AI service."

Open **Settings → AI → Connected apps**. The **Connect an app** card shows how an app reaches Hearth:

- **Same computer (stdio)**, desktop app only: the app starts `hearth-mcp --household <your household id>`, which talks to Hearth while the desktop app is running. If the card says "The hearth-mcp program isn't installed next to Hearth yet", apps on this computer can't connect.
- **Another device on your network (HTTP)**: your household server's address followed by `/mcp`. Turn on the household server first (**Settings → Household server**). Web pages can't use this address.

**Making a connection.** Choose **Create connection token**, then fill in:

- **App name**;
- **Connects from**;
- **Access**:
  - **Read** can look at your data: students, schedule, textbook structure (never answer keys), assignments, gradebook, reading log, progress, compliance, and the library.
  - **Draft** can also suggest changes: assignments, schedule changes, messages, feedback, report comments and plans. They wait in your drafts inbox, marked "From *app*". It can also run the actions of plugins you allowed in AI apps (§12), which only make drafts too, marked "From *app* via *plugin*". If a plugin's action fails, the app is only told that it couldn't, and none of that run's drafts are kept.
  - **Admin** appears only after you tick **I understand what admin access allows**. It also lets the app check on drafts you already accepted. It can never accept a draft for you.

Hearth then shows the token and a setup snippet to paste into your AI app. **Copy this token now. Hearth won't show it again.** For a same-computer connection, anyone who uses this computer account can use it, so connect apps only on your own account.

**Apps only make drafts.** Whatever access you give, a connected app never changes your records, sends a message or grades work. You accept each change yourself.

**Managing connections.** The list shows each app, how it connects, when it was last used, when it expires, and its access. Tokens expire after 90 days; after that, make a new connection. **Revoke** stops an app at once, even in the middle of a session. Every call an app makes is in the AI log. Students can never connect an app. A connection acts as the guardian who made it, and stops working if that person is no longer a guardian.

**Hosted Hearth.** Tokens aren't offered. The page says "On a hosted Hearth, connect from your AI app with sign-in." **Not yet available** until the server operator sets up an authorization service: that sign-in is off until they do. Even then, an app can't read your children's work (grades, reading logs, progress and similar) on a hosted Hearth yet. That needs a separate parental-consent step that hasn't been built.

## 14. Subject balance, the high-school record and college targets

These pages help you see how a child's work spreads across subjects, keep a high-school record a college can read, and compare that record with what the colleges your family is looking at ask for. Only guardians see them (a co-teacher can read the record but not change it, and sees no college targets). Hearth states facts and totals your entries: it never sets a target, awards a credit or calculates a GPA. Everything here works with AI off, and nothing here is sent anywhere.

### Subject areas

Each subject can belong to one **area**: English, Math, Science, Social studies & history, World language, Computer science, Arts, PE & health, Electives or Other. They line up with the rows colleges use in the Common Data Set (section C5). Set them under **Settings → Courses → Subjects** with the **Area** select on each row, or pick one when you make a new subject in the course dialog. Areas are labels only. Hearth never guesses one: every subject starts at "No area" until you choose.

### Subject balance

**Progress → Subject balance** (after "Worth a look") shows, for the child chosen at the top and one **school year** (August to July), one row per area with anything that year: the courses, lessons done, assignments done, linked time and credits. Pick the year in the section's own select; the 4 weeks / Term / Year range doesn't apply here. **Bar shows** switches the bar between **Work done**, **Time** and **Credits**. Rows are always in the same order, never sorted by size, and there are no targets, warnings or colors that judge.

- A course counts in the area you gave its subject. Lessons and assignments count when they were done that school year. Time counts from done calendar blocks that are linked to a lesson or an assignment. Credits are the ones you entered on the transcript.
- A grey line lists the areas with nothing recorded that year. If some subjects have no area yet, a note says which, with **Set areas**. Learning time on blocks with no lesson or assignment is one separate number, because it has no subject.
- Select a row to see everything counted for that area, with dates and the rule that counted it. **What counts here?** explains the rules. The reading log isn't counted (books have no subject).

### The high-school record

**Portfolio → Transcript** opens on the **Record** tab. Each school year is a card of lines with Course, Area, Level, Where, Final grade, Credits, **Completed** and **High school**. You decide every one of them:

- **Add this year's courses** copies your courses with their area, level, College prep tag, description, syllabus and materials. They start in progress, with 0 credits: set the final grade and the credits you award, and tick **Completed** when the course is finished.
- **Add a past course** adds a course for any school year you type (for example "2024–25"): courses from before you used Hearth, or taken at a co-op, online or through dual enrollment.
- Tick **High school** on every line that belongs on the high-school record. Algebra I in 8th grade can count; Hearth never decides by grade or date.
- Select a course's title to open it: area, level, where it was taken and the provider, credits, final grade, Completed, Counts for high school, **College prep**, **Lab science** (for Science), **Description**, **Syllabus**, **Materials and booklist**, **Files** and notes. Files can be PDFs, images or text; save Word files as PDF first. A course's own files, added in its course dialog under **Record**, are listed under "From the course". **Delete line** also removes the line's files.
- A line has one area. **A course that spans two areas is entered as two lines**, for example two half-credit lines, one in each area.
- The **All · High school · College prep** pills filter the lines.

**High-school credits by area** totals the credits of lines ticked High school: earned (completed lines) and, in blue, in progress. Science also shows how much of it is lab. Lines not ticked High school aren't counted, and the card says how many there are.

**GPA and grading scale** holds three texts: GPA, Scale and Grading scale. Hearth stores and prints them exactly as you type them. It doesn't calculate a GPA, and until you type one, no GPA appears anywhere.

### The PDFs and the record export

- **Build transcript PDF** prints each school year with Course, Area, Level, Where, Final grade, Credits and Status ("In progress" for a line not completed). "Total credits" adds completed lines only; in-progress credits are on their own line. Then come credits by area, and your GPA and grading scale if you typed them. The College prep tag and "Counts toward" links aren't printed.
- **High-school courses only**, next to the buttons, leaves out lines not ticked High school. It starts on when any line is ticked.
- **Export record** downloads `<name>-high-school-record.zip`: the transcript PDF, a course-descriptions PDF (each high-school course with its facts, description, materials, syllabus and file names), `record.json`, `record.csv`, and every file attached to each line and to its course. It is meant for a college, so targets and goals aren't in it; they are in your household export (§9).

### College targets

The **College targets** tab on the transcript is where you keep what each college your child is looking at asks for. **Hearth doesn't know any college's requirements.** It ships none and checks none. Every requirement on this tab is one you typed, with where you found it and when.

**Find a college's requirements** says where to look: the college's own admissions pages for homeschooled applicants, and its Common Data Set, whose section C5 lists the high-school units it requires and recommends in each subject. Type a college's name to get **Search the web** and **Find its Common Data Set**, which open a web search in your browser; **Copy search text** copies the words instead. Hearth itself fetches nothing.

**Add a target** opens a form shaped like C5:

- the college's name, the program or entry term, the **source address** and **date checked** (both required: "Add where you found this and when you checked it."), and the Common Data Set year;
- **Units by area**: Required and Recommended years for each area, a Lab science row under Science, and **Total academic units**. Leave a row empty if the college doesn't list it. If the college lists Social studies and History separately, add them together;
- **Specific courses** (like Algebra II), **Tests** (Required, Optional or Not considered; put any score expectations in the note) and **Documents asked for** (tick **Ready** once you have one). The name shortcuts only fill in a row's name;
- **Notes** for anything else (deadlines, essays, interviews). A row can have its own source and date instead of the target's ("Same source").

**The gap view.** Each target is a column and each requirement a row. Cells are worked out on this computer from the lines you ticked High school and the links you made: green when met, recorded or ready; blue when it will be met once courses in progress are completed; amber only for something the college **requires** that isn't there yet; grey for recommended rows, test policies, documents not ready, and things to check by hand (the total and your notes). Select a cell to see the requirement as you entered it, its source and date, the lines counted and not counted, and how the number was worked out. On a test row, **Link a result** links one of your child's recorded results by test name and date; scores are never shown or used. Under the grid, "Still to go after in-progress courses" names any short required area. A target checked more than a year ago says so: colleges change their requirements, so check the source again.

### Counts toward

Some requirements can't be matched by area, such as a specific course. **Counts toward** links a course or a record line to a target's row. Set it in the course dialog (Settings → Courses) for the enrolled children who have a target, or in a record line's drawer. Linking a course covers all of its lines, now and later; removing the link uncovers them. Links show as grey "Counts toward: *college* · *row*" chips after the course's **College prep** badge in Settings → Courses, the Gradebook, Lessons, the record and the Subject balance drawer. Only guardians see the chips. Your child sees the College prep badge on My grades, and never targets or chips.

### Your child's goals

In the student portal, **About me** (§6) lets your child write the colleges they're hoping for and what they'd like to do after school, in their own words, any path at all. You can read them under **Settings → Students** ("Goals, in *name*'s words"). You can't change them, and nothing else in Hearth reads them.

## 15. Getting help

If something looks wrong, check **Settings → Backup** first: a restore can undo almost anything. Hearth never sends your data anywhere unless you turn on a feature that says so.
