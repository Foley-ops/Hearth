# IDEA — the north star

**Owner:** Nicholas Foley
**Captured:** November 12, 2026
**Status:** Approved direction ("Exactly what I'm looking for." / "Perfect.")

This file preserves the original idea so the build can check itself for drift. If `PROJECT.md`, `BUILD_PLAN.md` or any code disagrees with this file, this file wins. Re-read it at every phase gate.

---

## 1. Where it came from

The owner was weighing homeschooling two children of different ages, a 5th grader and a 1st grader, in Texas. Math is taught from Art of Problem Solving books: *Prealgebra* for the 5th grader and the comic-style *Beast Academy* books for the 1st grader. His children do not use smartphones. He wants one application that runs the whole homeschool, that anyone can run themselves, and that grows into a community of homeschooling parents.

## 2. The idea, in his words

These are his messages, unedited. Spelling is his.

> I want to build a fully self deplorable (locally for anyone, also we could host it on a website if need be, perhaps we make it a downloadable thing like notion or discord msaning its a self sustained app on its own) home school application.
>
> What lets you do
> - add students and their ages
> - build a schedule, especially useful in cases of activities, lessons planned, etc etc.  Should also be easily changeable if need be, meaning you can adjust the calendar easily by drag and drop
> - fully integrates with other calendars as well
> - easily find materials for their grade levels/age levels
> - easily find documents related to homeschooling, also has built in links to websites to get resources
> - easily find academic studies on homeschooling, methods, all broken into categories
> - keeps track of lessons, so what you need to do, are doing, have done
> - allows you to keep grades for each student on each assignment
> - allows you to test students to test progress and placement (this will be critical, but will need to be developed heavily from people who are not me, I am not an educator)
> - allows you to connect with other parents using the app, the idea is to build a homeschooling community
> - keeps track of what paperwork needs to be done in your state/city/county for homeschooling
> - keeps track of reoccurring paperwork you need to do for homeschooling, based on same things as above.
> - allows plug-ins, so if you wanted to lets say teach religion, it would also be there
> - allows book reading tracking, so we can track how many books a student has read, what books, how long it took them(start-end dates), so we can track how they are doing with reading
> - a portal for kids to enter, but they can only see themselves and their assignments and classes, they can also do things like upload/type in English assignments, or upload the books and other things they have done.  This way we can test comprehension as well.
> - has slots for non-academic things like yard work, working on the car, excersizing, snack time, lunch, gardening, park time, etc etc.

After seeing the first design, he added:

> on the compliance page, where the filings for the texas education freedom acount stuff like the application is closed right now but will open during x-y dates, that should not be just a text bubble, and you should make it sync with whereever that information comes from.
>
> I also dont understand the portfolio work samples, but i like the idea.
>
> Also, for people like me who dont allow kids to use smartphones, an online web portal for students is also needed, and also an ipad/tablet sized web page as well.  For assignments typing them or uploading is good.
>
> Also, for books, we should also have textbook section on there.
> For math I've been working through books from AOPS, 1st grader has the comic book typed ones, and 5th grader has pre algebra, something that allows me to format assignments based off that would be highly ideal. I think something like that would also be helpful for other subjects too.
>
> Also also, textbook section should be added in the books so we can track what textbooks we're using.

## 3. What it must do (distilled)

| # | Requirement |
|---|---|
| R1 | Add students with their ages (birthdate, so age stays correct). |
| R2 | Build a schedule of lessons and activities; change it easily by drag and drop. |
| R3 | Integrate fully with other calendars (Google, Microsoft, iCloud/CalDAV, any ICS). |
| R4 | Find materials by grade or age. |
| R5 | Find homeschooling documents, with built-in links to resource websites. |
| R6 | Find academic studies on homeschooling and methods, organized into categories. |
| R7 | Track lessons: to do, doing, done. |
| R8 | Keep a grade for each student on each assignment. |
| R9 | Test students for progress and placement. Critical. The test content must come from educators, not the developer. |
| R10 | Connect with other parents: a homeschooling community. |
| R11 | Track the paperwork required by the family's state, county and city. |
| R12 | Track recurring paperwork the same way. |
| R13 | Plug-ins, e.g. for teaching religion. |
| R14 | Reading tracker: how many books, which books, start and end dates, how long each took. |
| R15 | Student portal: each child sees only themselves, their assignments and classes; they type or upload work (English assignments, books they've done) so comprehension can be checked. |
| R16 | Non-academic time on the schedule: yard work, car work, exercise, snack, lunch, gardening, park time. |
| R17 | Time-bound filings and program windows (like the TEFA application) show live dates synced from the official source, never a static text note. |
| R18 | A student web portal for a normal browser and a tablet-sized page. No child needs a phone. |
| R19 | A textbook section in Books to track which textbooks each child uses. |
| R20 | Build assignments from a textbook's structure (AoPS Prealgebra, Beast Academy), and the same approach for other subjects. |
| R21 | A portfolio of work samples (explained to him and liked). |

## 4. How it must be built (non-negotiables)

1. **Self-deployable.** A downloadable app that runs on its own, like Notion or Discord. The same product can also be self-hosted, or hosted as a website.
2. **Local-first.** The household's data lives on the household's computer by default. Networked features are opt-in.
3. **Kids are protected.** Students see only their own things. Students never reach the community.
4. **No phone required.** Desktop browser and tablet are first-class student surfaces.
5. **Easy to change.** Drag and drop everywhere a schedule appears. Rescheduling is cheap.
6. **Real-world dates are live.** Program windows come from official sources through the signed program feed and show when they were last checked.
7. **Books drive work.** Textbooks have structure; assignments are generated from that structure with templates. The book's content is never stored.
8. **Educators own assessment content.** The app provides the engine; tests are content packs written by educators.
9. **Nothing is locked in.** Everything exports in open formats.
10. **The parent is in control.** Every automated action (generated assignments, rescheduling, synced dates) is visible and reversible.

## 5. Out of scope

The app is not a curriculum publisher. It does not run live video classes or take payments. It does not give legal advice. It does not write placement tests itself.

## 6. Approved design

The owner approved the UI concepts on the design canvas (private link: https://claude.ai/artifact/TPZcsiXSAgo3FGW97YCqMn). The source of every screen is in `docs/design/mockups/`, and `docs/design/UI_SPEC.md` describes each one. Screens: Week planner, Today, Gradebook, Compliance (with live program-window card), Books (textbooks + reading log), Assignment builder, Library (materials + research), Student portal (web), Student portal (tablet, younger student), Student portal (phone).

"Hearth" is a working name.

## 7. Drift checklist (answer at every phase gate)

Answer each with yes or no in `docs/PROGRESS.md`. Every answer must be yes; fix any "no" before continuing.

1. Does everything built so far work with no internet connection?
2. Is all household data stored only on the local machine unless a guardian turned on a sync feature?
3. Is every student blocked from seeing anything that belongs to a sibling or a guardian?
4. Can every student feature be used from a desktop browser and from a tablet, with no phone?
5. Can every schedule change be made by drag and drop and undone?
6. Are all program/deadline dates read from the program feed or the compliance pack, with a visible source and last-checked time?
7. Is textbook text (and every textbook problem) absent from all stored data and shipped packs?
8. Do the screens match the approved mockups in layout, wording and behavior?
9. Is every feature traceable to a requirement R1–R21 or a non-negotiable above?
10. Can everything built so far be exported?
