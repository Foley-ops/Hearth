# UI specification

The approved mockups are in `mockups/` (one file per screen). This document describes each screen in words so it can be built without running the mockup files. Colors, type, radii and sizes come from `tokens.json`. Wording in quotes is the exact copy to use.

## Global

**Look.** Cool light ground (`ground`), white cards with a 1px `border` and 14px radius, Space Grotesk for headings and Inter for everything else. One primary blue. Each student has a palette color (blue for the first student, amber for the second, then plum and teal) used for their chips, lanes, tints and avatar. Status colors: green = done/OK, red = overlap/gap/needs grading, amber = projected/optional, gray = neutral. No gradients, no emoji, no left-border accent cards. Icons are simple stroke SVGs.

**Guardian shell.** Left sidebar (white, right border): "Hearth" wordmark, household name ("[FAMILY NAME] Homeschool"), nav links in this order: Today, Week planner, Lessons, Gradebook, Books, Compliance, Library, Community, Plugins. Active link: `primaryTint` background, `primaryInk` text, bold. Below: "Students" list with colored initial avatars, name, "age · grade", then "Open student portal". Footer box: "Desktop mode · data stored on this computer · last backup 6:00 AM" (live values). Below 760px the sidebar stacks above content.

**Accessibility.** Real buttons and links, labels on every input, `aria-pressed` on toggle buttons, `aria-selected` on tabs, keyboard path for every drag, text contrast AA, 44px minimum targets (56px in the younger-student layout).

## Week planner — `Main.dc.html` (route `/week`)

Header: small "Fall term · week 13" (live), H1 "Week of Nov 9 – 13, 2026" (live). Toolbar: "Prev", "This week", "Next", segmented "Day | Week | Month" (Week selected = dark fill), "Shift unfinished forward", primary "Add block".

Legend row: swatches for each student, "Together", "Life skills & outdoor", "Meals", "From Google Calendar (read-only)" (dashed), and right-aligned hint "Drag a block to move it · drag from Unscheduled to place · tap the pill to cycle Plan → Now → Done".

Grid card: day header row (day name bold, date muted, blue "Today" pill on today), lane header row (student names in their ink color), then the time grid: a 56px time column labeled on the hour, and per day one column per student. Rows are 30 minutes, 34px tall, from household day start to day end. Hour lines slightly darker than half-hour lines; a darker line separates days; today's column has a faint blue tint.

Blocks: tinted background in the category color, 7px radius, title (12px semibold, one line, ellipsis), time range on a second line when the block is at least an hour, and a small status pill at top right ("Plan" outlined, "Now" / "Done" filled with the block's ink). Together blocks span all lanes of the day. External events: white with dashed gray border, no pill, not draggable. Overlapping blocks show a small red "Overlap" chip. While dragging, the dragged block fades to 45% and other blocks ignore the pointer so drop targets are reachable.

Right column: "Unscheduled" card (count; draggable item cards tinted by student/category with title, duration, student and a note like "carried over from Tue"; empty state "Everything is on the calendar."), "Day rhythms" card (name, "12 blocks · 8:00–3:00", "Apply" button per rhythm), "This week, as scheduled" card (Done x of y blocks; each student's own lessons hours; Together; Life skills & outdoor; note "Totals update as you move blocks. Google Calendar synced 2 min ago.").

## Today — `Today.dc.html` (route `/today`)

Header: "Fall term · day 58 of 180", H1 "Thursday, November 12". Actions: "Log reading", "Add a note or photo", primary link "Open week planner".

Student cards (one per student, auto-fit grid): avatar, name, "age · grade", "5 of 12 done" in student ink, progress bar, two tiles "Now" (student tint) and "Next" (gray) each with title and time range, footer "2 assignments due today · Reading *Treasure Island* · ch. 9 of 34".

Second row (auto-fit): "Needs you" (count "4 open"; rows with a colored tag — Grade / Overlap / Carry — title, detail, and an action button "Grade" / "Resolve" / "Schedule"; empty state "All caught up."), a stacked column with "Compliance · Texas" (green "No required filings due", recommended line, "Details" link) and "Coming up" (event, who, when, source), and "Reading this term" (big number tiles per student, "avg 11 days per book", last finished line).

## Gradebook — `Gradebook.dc.html` (route `/gradebook`)

Header "Fall term" / H1 "Gradebook"; student toggle pills ("Eli · 5th", "June · 1st"; selected = filled with student ink). Course cards row (course name, big average like "91% A-" or "3.5 / 4", scheme label; selected card has a 2px border in the student color). Assignments card: "Math 5 · assignments" with weights text ("Test 40% · Practice 30% · Project 30%" or the mastery scale description), table columns Assignment (title + sub line), Category, Due, Status (chip: Done green, In progress student tint, To do gray, Needs grading red), Score (number input + "/ max"), Grade (percent or "Level n", right-aligned). Note: "Type a score to see the course average update. Blank scores are excluded, not counted as zero." Side card "Lessons": unit name with "% of lessons done" bar, three mini columns To do / Doing / Done with lesson chips, link "See these lessons on the week planner".

## Books — `Books.dc.html` (route `/books`)

Header: "Textbooks drive assignments · reading log tracks everything else", H1 "Books", tabs "Textbooks | Reading log", primary "Add a book · scan ISBN".

Textbooks tab, one card per textbook: a colored spine block with a short title, chips ("Eli · Math 5", "In use since Aug 17"), title, "Publisher · authors · pages · ISBN", companions line ("Companion: Prealgebra Solutions Manual (owned) · answer key entered by you, kept private"), primary "Build assignments". Chapter strip: one cell per chapter (done = solid student color with white number, current = tint with 2px border, todo = gray), current chapter label and "21 of 83 sections done". Pace row: label, range slider (2–6), "4 sections / week", "Projected finish: Mar 25, 2027 (breaks included)". Links row: publisher videos/practice links and "Up next on the shelf: …". For a series book (e.g. Beast Academy 1B): three chapter tiles with status lines and a placement line. A dashed "has no textbook yet" card per course without one. Aside "Textbook shelf": rows with title, "student · course or note", status pill (In use green, Finished gray, Queued amber), and the note "Hearth keeps each book's structure (chapters, sections, page ranges, problem numbers) and your answer key. It never stores the book's text."

Reading log tab: one card per student with "N books this term", a tinted "Reading now" box (title, meta), and finished rows (title, "start – end · N days", check status: "Check waiting" amber / "Checked" or "Narrated" green).

## Assignment builder — `AssignmentBuilder.dc.html` (route `/books/textbooks/:id/builder`)

Header: "Back to Books" link, H1 "Assignment builder", book toggle pills ("Prealgebra · Eli", "Beast Academy 1B · June"). Template chips row ("Template": AoPS section, AoPS chapter review, Beast Academy lesson, Workbook pages, Read & narrate, Writing: draft → revise, Custom).

Three columns. Structure panel: chapter title, source note, list of units with status (Done green, Building = tint with border, Next gray). Form: title ("Section 4.3 · AoPS section template"), "Steps" checklist (template steps, each toggleable), range box ("Exercises 4.3. from [1] to [6]" with hint), "How the student answers" pills (Final answer + photo of work / Final answer only / Photo of work / Typed work; Beast Academy: Photo of pages / Tell me (parent checks off) / Typed answers), "Grading" pills (Auto-check against my key / I grade it / Self-check, I review) with a one-sentence explanation of the selected mode, "Pace and schedule": Mon–Fri toggle buttons, plan sentence ("One section per school day for the next 3 sections: about 1 week at 4 days a week, placed in Eli's Math block."), primary "Generate and schedule" and, after generating, a green link "3 assignments added to the week planner · view". Preview panel "What Eli sees": tinted header (course · due, assignment title), numbered steps, problem rows (label, "Answer" box, "Add photo" chip; "+ n more"), note "Problems are referenced by number. The student works from the physical book; Hearth stores only the structure and your answer key."

## Compliance — `Compliance.dc.html` (route `/compliance`)

Header: "Jurisdiction pack US-TX · v2026.11 · rules last verified Nov 12, 2026", H1 "Compliance · Texas", filter pills All / Required / Optional / Recommended. Green banner: "You're compliant. Texas treats a homeschool as a private school: no registration, no testing, no reporting." with source links (TEA, THSC).

Program-window card (shown for All and Optional): "Optional" chip, "Program window · synced from official sources", status pill (Not announced gray / Announced blue / Open now green / Closed dark). H2 "Texas Education Freedom Account · 2027–28 application". Bold headline and muted sub text by state (not announced: "Official 2027–28 dates have not been announced." / "Projected: opens early February 2027, based on how the 2026 cycle ran. Hearth will replace this estimate with official dates the day the Comptroller posts them."). Timeline: 44px track with month ticks (Nov → May), projected window as an amber diagonal-stripe band with dashed border, official window as a solid blue band, 2px dark "today" marker; month labels below; legend (Projected (estimate) / Official window / Today). "Where this comes from": source rows (name, kind, result, "checked 2 hours ago") — Texas Comptroller · TEFA program site (Official · primary), Comptroller news releases (Official · secondary), Texas Legislature 2027 session (Watch · rules may change). Buttons: "Check sources now" (shows "Checking sources…"), primary "Add projected window to calendar" → "On your calendar" with a confirmation sentence, official link ("Join the state's update list" / "Official announcement" / "Apply on the official site" / "Check award status"). "Change history" column (date + change) and "Program feed us-tx/tefa · signature verified".

Requirement cards: level chip (Required blue, Recommended gray), kind text, right-aligned state (Done green, "1 gap" red, "Due Nov 30", "58 days logged"), title, body, per-student chips, and the subject coverage table (Required subject | each student · covered by; gaps in bold red "Not mapped yet"), action button. Aside: "Withdrawal letter · generated" paper preview (serif, placeholders in brackets), "Export PDF", "Attach proof of delivery", note "Filled from household data. Template comes from the Texas pack and is not legal advice."

## Library — `Library.dc.html` (route `/library`)

Header "Curated packs · every link checked weekly", H1 "Library", tabs "Materials | Research". Search input plus chips (Materials: All, Math, Reading, Books, Placement; Research: "Peer-reviewed only" toggle).

Materials: card grid; each card has name, cost pill (Free green, other amber), description, tag chips, "Link OK · checked Nov 9", "Add to a course", primary "Open".

Research: left category list with counts (Overviews & reviews, Academic outcomes, Social & emotional, Demographics & trends, Teaching approaches, Reading instruction, Math instruction, Special education, Policy & regulation); right list of study cards with evidence chip (Peer-reviewed journal green, Government report blue, Advocacy organization amber), design chip, title, citation line, plain-language summary. Empty category: dashed box "No studies loaded in this category yet. Category curation is part of the research pack roadmap." Only real, verified studies are ever listed.

## Student portal — web — `StudentWeb.dc.html` (route `/student/*`, desktop layout)

Top bar: "Hearth", "Student portal · [HOUSEHOLD ADDRESS]", tabs Today / Assignments / Books / My grades / Portfolio, avatar, name, "Sign out". Main: assignment card (course line "Math 5 · Prealgebra · due today", H1 "Prealgebra 4.3", status pill In progress / Turned in), step checklist rows (checkbox square turns green with ✓), "Exercises" table (Problem | Final answer input with placeholder "e.g. 7/12" | "Add photo" → "Photo added"), "Upload all pages at once", primary "Turn in", status text ("3 of 6 answers · 2 photos" → "Sent to your parent. Answers are checked against their key."). Second card: typed assignment ("Book report outline · *Treasure Island*"), formatting toolbar (B, I, 1., "Attach file"), textarea, word count line "your parent can comment right on the text", "Saved just now". Right column: "Today" schedule list (done gray, now blue filled), "Reading now" tinted card with "Log today's reading", "Due this week" list.

## Student portal — tablet, younger student — `StudentTablet.dc.html` (1180×820)

Warm ground. Header: big avatar, "Hi, June!", "Thursday · 3 of 6 done today", "Hear it" (speaker icon, reads aloud), "Done for now". Left column "My day": six large tiles (title 20px, sub line), circle check that fills green with ✓ when done, current tile highlighted with amber border. Right: current task card with amber border ("Now" pill, "Beast Academy 1B · Addition", H2 "Math with a grown-up", numbered steps at 20px, big "Take a photo" button with camera icon → "Photo added", big "I did it" → "Great job!"). Story card: book spine, "Story time", title, status line, big green "Tell what happened" record button (mic icon) → red "Stop" while recording → "Record again", status "Saved! A grown-up will listen later."

## Student portal — phone — `KidPortal.dc.html` (390×844)

Header with avatar, "Hi, Eli", date, "Switch". Bottom tab bar: Today / My work / Reading. Today: list of large rows with a circle check, title, time, "Now" pill. My work: assignment card with typed outline textarea, "Add photo or file", "Turn in". Reading: tinted "Reading now" card with progress bar and "Log 20 minutes + 1 chapter", finished list with dates and check status.
