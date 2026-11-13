# UI specification — addendum screens

Same look and rules as `docs/design/UI_SPEC.md`. Nav gains **Progress** between Gradebook and Books, and a **Settings** link at the bottom of the sidebar.

## Progress — `Progress.dc.html` (route `/progress`)

Header "Fall term · weeks 1–13", H1 "Progress", student toggle pills, range segmented control (4 weeks / Term / Year). "Worth a look" flag cards: area chip (red tint), when, title stating the finding, detail with numbers, "Rule: …", buttons "Show chart" (scrolls to the chart), "Explain (AI)" (only when AI is on), "Dismiss". Empty state: green box "Nothing unusual for <name>. Everything is within <his/her> usual range."

Sections with H2s: Reading (A1: bars of days per finished book, dashed running-median line, "What am I looking at?" toggle with one plain paragraph), Textbooks (B1: bars of active minutes per section with a shaded middle-half band, flagged bars in red; B2: burn-up with dashed planned line, solid done line, end dot, and a sentence with the gap and why it is or isn't flagged), Grades (C1: dots for practice, squares for quizzes/tests, diamonds for projects, black smoothed-trend line, gray usual-range band, legend; C2: two bars practice vs quizzes with a sentence), Habits (D1: grouped bars planned light vs done solid per week). Chart titles state the finding ("Sections are taking longer in Chapter 4").

## My progress (student) — `StudentProgress.dc.html` (route `/student/progress`)

Student top bar with "My progress" active. Bookshelf of finished books (spine height by days), dashed "+" slot, three tiles (reading streak with day squares, quickest finish, biggest read). Textbook card with sections done, progress bar, chapter strip and an encouraging green note. "My classes": trend arrows only when the guardian enables it; otherwise "Ask your parent about how your classes are going." No red, no percentiles, no sibling comparison.

## AI settings — `AISettings.dc.html` (route `/settings/ai`)

Breadcrumb "Settings › AI", H1 "AI", line "Off until you turn it on. Everything AI writes waits for your approval." Blue summary bar "What leaves this computer" with live counts. Tabs: Providers (local provider card with model rows and capability chips ✓/✗, cloud provider card with budget bar and data note, dashed "Add a provider" card), Features (table: feature with description, on/off switch, "Runs on" pill — green for local, amber for cloud — and "Data it sends"), Students (per student switches for Hint tutor, Writing coach, Read-aloud, Dictation, with limits note), Connected apps (MCP connections with scope pill and Revoke; "Connect an app" card with stdio command and HTTP URL; scope explanation; students can never connect), Drafts inbox (cards with "AI draft" chip, summary, provenance line, Accept / Edit / Discard).
