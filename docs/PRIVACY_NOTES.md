# Privacy notes

> **Engineering notes, not legal advice.** This page says what the code in this repository does with a household's data. It has not been reviewed by a lawyer or privacy professional. That review is logged in `docs/DEFERRED.md` ("Legal and privacy review of `docs/PRIVACY_NOTES.md` and the consent flows (S360)"). Until it is done, nothing here is a promise to families, and a hosted Hearth must not open to the public.

Hearth is local-first. A household's data lives in Hearth's data folder on the computer that runs it (or on the server, for a self-hosted or hosted Hearth). It leaves only when a person turns on something that sends it. This page lists every such thing.

Sources in the code: `crates/hearth-core/src/ai/` (`features.rs`, `policy.rs`, `gateway.rs`, `pseudo.rs`, `ledger.rs`, `providers.rs`, `speech/`), `crates/hearth-core/src/tutor/`, `crates/hearth-core/src/privacy.rs`, `crates/hearth-core/src/export/`, `crates/hearth-core/src/goals.rs`, `crates/hearth-core/src/college/`, `crates/hearth-core/src/programs/`, `crates/hearth-core/src/calendar/`, `crates/hearth-core/src/plugins/`, `crates/hearth-core/src/mcp/`, `crates/hearth-mcp/`, `crates/hearth-community-client/`, `crates/hearth-api/src/commands/`, `crates/hearth-server/` and the ADRs in `docs/DECISIONS.md` (ADR-041, 042, 091, 094, 101, 109–112, 146–157).

---

## 1. Data classes

Every AI request is tagged with a data class. The class decides where the request may go. A single request can only be raised to a higher class, never lowered (`AiCall.class` is raised to the feature's class).

| Class | What it means | Examples | Where it may go |
|---|---|---|---|
| **D0** | No household data | "Explain the distributive property"; a word for word help (with no sentence); a study's citation; the model check Hearth sends when you add a model | Any model. A cloud model only if you picked that model for the feature, or allowed the cloud for it |
| **D1** | Household planning data, no student work | The schedule, course and textbook structure, book titles, day rhythms, a compliance pack's text; a sentence the guardian wrote for an assignment, sent with a word-help lookup | A model on this computer, or a cloud model only if you allowed "Cloud, planning data only" (or higher) for that feature |
| **D2** | Student work and performance | Typed work, answers, grades, reading logs, progress numbers and flags, photos of worksheets, helper conversations | A model on this computer, or a cloud model only if you allowed "Cloud, student work too" for that one feature. **Never to a cloud model on a hosted Hearth** |
| **D3** | Sensitive notes | Learning differences, health or behavior notes, IEP-style plans; words dictated into a note | **Never to a cloud model.** `policy::save_setting` refuses a D3 allowance, and a stored "D3" reads as "no cloud" |

No feature is registered at D3 (a test checks this). A call can be raised to D3, for example voice typing into a note. Then only something on this machine may answer it.

### Local or cloud: how Hearth decides

Hearth decides from the provider's address, never from what someone typed about it (`ai/providers.rs`):

- `localhost`, loopback, private network addresses (including `100.64.0.0/10`, used by VPNs such as Tailscale), link-local and unique-local addresses are **Local**. A `.local` or `.localhost` name is Local only if every address it resolves to is.
- Everything else is **Cloud** and must use `https`.
- On a hosted Hearth every provider is Cloud, and an address on the server's own network is refused. The check runs again each time a provider is opened. After that, every connection looks the provider's name up again and uses only public addresses, so a name that later points inward (DNS rebinding) still cannot reach the server's network, and a literal private address is never requested (`egress.rs`, ADR-160).

Note for the reviewer: "Local" includes another computer on the home network or on a VPN. Data sent to such a model leaves this computer but stays on networks the family controls.

---

## 2. How every AI request is checked

Hearth talks to models only through the model gateway (`ai/gateway.rs`). A request can reach a provider only as a `Cleared` value, which only the gateway can make. In order:

1. **Who may ask** (`policy::decide`). Students reach only student helpers, only when turned on for them, and only about their own work. Guardian-only features need a guardian. A plugin runs only on its own switch. This is checked first, so a student cannot learn whether a feature is on.
2. **The feature is on.** Every feature is off until a guardian turns it on (no setting row means off).
3. **Where the data may go.** D3 never to a cloud model. D1 and D2 go to a cloud model only when that feature's cloud allowance covers the class. D0 also goes to a cloud model the guardian picked for that feature. On a hosted Hearth, no D2 goes to a cloud model.
4. **The model can do it.** A model that has not been checked, or lacks what the feature needs (images, tools), is not used.
5. **Names are replaced** (`ai/pseudo.rs`), for every provider, local ones too:

   | Found in the request | Sent as |
   |---|---|
   | A student's name or first name | `Student A` (restored in the answer) |
   | A guardian's or co-teacher's name | `Parent A`, `Teacher A` (restored) |
   | A login | That person's label (restored) |
   | Surnames, nicknames, words two people share | `[name]` |
   | The household's name | `Household H` (restored) |
   | An email address | `[email]` |
   | A word from "Words never to send" (Settings → AI → Providers) | `[private]` |
   | A student's date of birth | `[date of birth]`; a birth-date field becomes an age |

   Letters stay the same for each person over time (`ai:aliases:<household>`).
6. **Leak scan.** The masked request is scanned again, separately, for every name, login, email and private word, including names written with no spaces ("elicarter2016"). Any hit blocks the request. The AI log shows "Refused: private words" (`blocked_pii`).
7. **Budget.** A monthly budget, per feature or per cloud provider, stops cloud requests once it is used up (logged `denied_budget`).
8. **The call is logged** before the provider is reached (see section 5).
9. **After the answer.** A real name in the answer is a warning. Names are put back only where this request used a label.

Limits of step 5, for the reviewer:

- **Photos are sent as taken.** A name written on a worksheet or a page is not hidden. The Features tab says so: "Photos are sent as they are: a name written on the page is not hidden."
- **Masking works on text Hearth knows about.** It cannot know a name that is in no Hearth record and not in "Words never to send".

Other rules that apply to every feature:

- **Minimal context.** Each feature has its own input schema (`packs/ai/prompts/schemas/*.input.json`). Its context builder picks only those fields. Numbers (grades, pacing, flags) are computed in code first. The model only explains them.
- **Guardian approval.** AI output for adults lands in the drafts inbox (Settings → AI → Drafts inbox) and changes nothing until a guardian accepts it. Views such as translation change no record.
- **Cache.** Answers for D0 and D1 adult features may be kept in this household's `ai_cache` (masked). D2 answers, student helpers and voice logging are never cached.
- **API keys** are kept in the system keychain on the desktop, or in an encrypted file on a server (`ai/secrets.rs`). They are never in the database, logs, exports or backups.

---

## 3. What each AI feature sends

Feature names are as the AI log shows them (the key with spaces). "Adults" means guardians and co-teachers. Every feature is **off by default**. Names in what is sent are always replaced (section 2).

How the cloud column reads:

- **D0:** a cloud model only if you pick a cloud model for it ("Model for …"), or choose a cloud option for it.
- **D1:** a cloud model only with "Cloud, planning data only" in "Cloud use for …" (Settings → AI → Features).
- **D2:** a cloud model only with "Cloud, student work too" for that feature. Never on a hosted Hearth.
- **No:** Hearth's own speech engine on this Hearth answers it. There is no cloud speech adapter. The Features tab shows "Recordings and text stay on this Hearth."

The Features tab offers cloud options only up to the feature's own class. If a call carries more sensitive data than the feature's class, it needs the higher allowance, so it stays local.

### Planning

| Feature | Class | Who | What is sent | Cloud |
|---|---|---|---|---|
| Syllabus (`syllabus`) | D1 | Adults | Course and book title, chapters with titles and page counts, the term's weeks and breaks, and the pace code worked out | D1 |
| Week plan (`week_plan`) | D1 | Adults | The week, school-day window, students (label, grade, age), planned blocks, rhythms, carry-overs, due work titles, categories | D1 |
| Catch up plan (`catch_up_plan`) | D2 | Adults | One student's grade, the book's pacing numbers (done, planned, behind by), section labels, and the catch-up options code computed | D2 |
| Project plan (`project_plan`) | D1 | Adults | Your idea, the learners, the day window, category and subject names | D1 |
| Unit study (`unit_study`) | D1 | Adults | Topic, weeks, students (label, grade, age), course titles and units | D1 |
| Outing plan (`outing_plan`) | D1 | Adults | Place, when, students (label, grade, age), book titles and authors, subjects | D1 |
| Rhythm helper (`rhythm_helper`) | D1 | Adults | The day and its times, quiet time, students (label, grade, age), fixed blocks, categories, your constraints | D1 |

### Creating materials

| Feature | Class | Who | What is sent | Cloud |
|---|---|---|---|---|
| Practice set (`practice_set`) | D1 | Adults | Book, chapter and section labels, level, difficulty, count, your note | D1 |
| Spaced review (`spaced_review`) | D1 | Adults | Book, the section labels code picked, level | D1 |
| Comprehension questions (`comprehension_questions`) | D1 | Adults | Book, chapter number and title, level | D1 |
| Narration prompts (`narration_prompts`) | D0 | Adults | Book, chapter number and title, level | D0 |
| Rubric (`rubric`) | D1 | Adults | Assignment title, answer mode, category, steps and items; course; level and focus | D1 |
| Leveled text (`leveled_text`) | D0 | Adults | The passage you paste and the level. The passage is never stored | D0 |
| Decodable text (`decodable_text`) | D1 | Adults | Phonics patterns, sight words, length, level | D1 |
| Vocabulary (`vocabulary`) | D0 | Adults | Source, level, count | D0 |
| Word problems (`word_problems`) | D1 | Adults | Skill, level, a name, the student's interests (Settings → AI → Students, "Interests for …"), count | D1 |
| Worksheet (`worksheet`) | D1 | Adults | Title, course, level, the items' text | D1 |

### Grading and feedback

| Feature | Class | Who | What is sent | Cloud |
|---|---|---|---|---|
| Writing feedback (`writing_feedback`) | D2 | Adults | Grade, the assignment, the saved rubric, the student's writing | D2 |
| Photo answers (`photo_answers`) | D2 | Adults | Problem numbers and the photos already on the student's turned-in work, as taken. The AI request makes no extra copy of them | D2 |
| Handwriting (`handwriting`) | D2 | Adults | Course and one photo already on the student's turned-in work, as taken | D2 |
| Misconceptions (`misconceptions`) | D2 | Adults | Grade, section and course titles, how many were right, and the wrong answers by problem number. No answer key, no right answers, no problem text (ADR-136) | D2 |
| Narration transcription (`narration_transcription`) | D2 | Adults | Nothing to a model. whisper.cpp turns the recording into text on this Hearth. The program does not come with Hearth yet; without it this is refused (section 3.2) | No |

### Progress (guardians only)

| Feature | Class | Who | What is sent | Cloud |
|---|---|---|---|---|
| Weekly digest (`weekly_digest`) | D2 | Guardians | Per student: flags, textbook pacing, reading, grades and habits, all computed in code. It can run overnight once turned on | D2 |
| Flag explainer (`flag_explainer`) | D2 | Guardians | One student's grade, the flag's facts, thresholds and dates, other flags | D2 |
| Struggle playbook (`struggle_playbook`) | D2 | Guardians | The flag's facts, a fixed list of strategies, section labels with first-try percentages | D2 |
| Mastery review (`mastery_review`) | D2 | Guardians | Book, section labels with first-try numbers and missed counts | D2 |
| Placement explainer (`placement_explainer`) | D2 | Guardians | The placement check and recorded test scores code computed | D2 |

### Communication and documents

| Feature | Class | Who | What is sent | Cloud |
|---|---|---|---|---|
| Message draft (`message_draft`) | D2 | Guardians | Who it is to, what it is about, the student, progress facts | D2 |
| Report comments (`report_comments`) | D2 | Guardians | Student (label, grade, age), term, courses with averages, work samples (including their text), attendance. It also runs overnight once turned on, the Saturday before each term's last week | D2 |
| Portfolio narrative (`portfolio_narrative`) | D2 | Guardians | The same kinds of facts as report comments, plus books read | D2 |
| Course descriptions (`course_descriptions`) | D1 | Guardians | Student (label, grade, age), school year, course titles, credits, outlines | D1 |
| Compliance letter (`compliance_letter`) | D1 | Guardians | The verified pack's letter template, the requirement, the state, the tone | D1 |
| Coop agenda (`coop_agenda`) | D1 | Adults | Topic, minutes, ages, session | D1 |

### Admin, research and library

| Feature | Class | Who | What is sent | Cloud |
|---|---|---|---|---|
| Ask hearth (`ask_hearth`) | D2 | Guardians | Today, the term, students (label, grade, age, courses, textbooks), your question, and the answers of Hearth's read tools the model asks for, with record ids replaced by short refs. Each tool turn is its own logged call | D2 |
| Compliance qa (`compliance_qa`) | D1 | Guardians | The state, the verified pack's requirements, program windows as the signed feed states them, your question | D1 |
| Research explainer (`research_explainer`) | D0 | Adults | One study's citation and summary | D0 |
| Resource finder (`resource_finder`) | D0 | Adults | Topic, grade, budget, and library items code already found | D0 |
| Voice logging (`voice_logging`) | D1 | Adults | The date, students, planned blocks, categories, and what you said as text. The recording is turned into text on this Hearth first and never sent. Never cached | D1 |
| Toc to structure (`toc_to_structure`) | D1 | Adults | Book title and publisher, and the photo of the contents page. The photo is never stored | D1 |

### Student helpers (Settings → AI → Students)

| Feature | Class | Who | What is sent | Cloud |
|---|---|---|---|---|
| Hint tutor (`hint_tutor`) | D2 | The student, own work | See section 3.1 | See 3.1 |
| Writing coach (`writing_coach`) | D2 | The student, own work | Grade label, assignment title, the student's last saved draft as plain text, this session's last turns, the new message. **Never an answer key** | See 3.1 |
| Word help (`word_help`, "Read-aloud" in the Students tab) | D0; D1 when a sentence is sent | The student | The word, a reading level, and a sentence only when Hearth finds it in what the guardian wrote for that assignment (title, steps, course, book part). The student's own writing is never sent | See 3.1 |
| Dictation (`dictation`) | D2 | The student | Nothing to a model. whisper.cpp on this Hearth, once it is installed (section 3.2) | No |
| Practice quiz (`practice_quiz`) | D1 | The student | Level, count, book, chapter, part | See 3.1 |

Every helper reply a student sees is checked in code before it is shown. Word help, quiz and coach text is also screened against the student's open answer keys in code (`tutor::keys::reveals_any`). Those keys never go into those prompts.

### Accessibility

| Feature | Class | Who | What is sent | Cloud |
|---|---|---|---|---|
| Read aloud (`read_aloud`) | D2 | Adults | Nothing to a model. Kokoro on this Hearth once it is installed (it does not come with Hearth yet, section 3.2), else the browser's on-device voices. Network voices are never used (ADR-147, ADR-155) | No |
| Translate (`translate`) | D2 | Adults, guardian pages only | The page's visible text in segments (at most 60 segments, 3,000 characters a call). Student work, helper conversations, sensitive notes and the community are never collected. A segment that matches a household note or student text stays in English and is not sent. Never stored or cached | D2 |
| Voice typing (`voice_typing`) | D2 (D3 into a note) | Adults | Nothing to a model. whisper.cpp on this Hearth, once it is installed (section 3.2) | No |

### Plugins and the model check

| Feature | Class | Who | What is sent | Cloud |
|---|---|---|---|---|
| A plugin's AI request (`plugin:<id>`) | D2. Every plugin request is treated as student work, whatever the plugin reads or declares; the AI log shows D2 | Adults, through an installed plugin with `ai:complete` | What the plugin puts in its prompt, masked like any request. A plugin asking to send D3 is refused and logged "Refused: a plugin asked to send sensitive notes" | D2: stays local unless a guardian picks "Cloud, student work too" for that plugin's row in Settings → AI → Features. Never to a cloud model on a hosted Hearth |
| Probe (`probe`) | D0 | Adults, when a model is checked or first used; never students | Fixed test requests with no household data | Yes, to the model being checked |

### 3.1 The hint tutor and answer keys

The guardian's answer key is private. A student can never read it. It is not part of any structure pack, plugin permission or MCP tool. Only one prompt receives a key: the hint tutor's.

**What the hint tutor sends** (`tutor/context.rs`, `packs/ai/prompts/hint_tutor.md`): the student's grade label, the problem's number, the section and course titles, **the guardian's answer for that one problem**, the student's saved answer for it, this session's last turns about it, the new message, and "hint n of cap". The prompt tells the model the answer is private and must never be written. Never sent: the book's text, notes, comments or birthdates. A key longer than 200 characters counts as no key. Code checks every reply and shows Hearth's own safe hint instead of one that gives the answer away, judges a guess, works the problem, runs long, cannot be read or names someone.

**Where that prompt can go:**

- Turning a helper on in the Students tab creates the household's row **on and local only** (no cloud allowance). No screen offers a cloud choice for any student helper (ADR-149).
- A guardian could still allow the cloud through the `ai.feature.set` command. On a desktop or self-hosted Hearth with "Cloud, student work too" (D2) set this way, the hint prompt, **including that problem's answer key**, can go to a cloud model, with names replaced. It does when the guardian also picked that cloud model for the hint tutor, or when no local model is set up or answering. Otherwise Hearth tries local models first. The key itself is not masked.
- On a hosted Hearth this cannot happen. The hint tutor is D2, every hosted provider is Cloud, and D2 never goes to a cloud model there.
- Students never start a model check (`allow_probe: false`), so a helper uses only models a guardian already checked.

The writing coach, word help and the practice quiz never put a key in a prompt. The same "no screen offers the cloud" rule applies to them. Word help without a sentence is D0, so through `ai.feature.set` a guardian could send it to a cloud model picked for the feature. A lookup that carries a guardian-written sentence is D1 and goes to a cloud model only with "Cloud, planning data only" (or higher) for word help; otherwise it is refused.

### 3.2 Speech

- Speech-to-text is whisper.cpp; text-to-speech is Kokoro through sherpa-onnx. Both run as programs on the computer that runs Hearth. There is no cloud speech adapter.
- **The whisper.cpp and Kokoro programs do not come with Hearth yet** (DEFERRED). Until a maintainer bundles them, or someone points Hearth at a copy (`[speech] whisper_bin`, or a Kokoro folder imported by path), speech features are refused (`denied_no_speech`) and read-aloud uses the device's own voices. Either way nothing goes to a cloud service.
- The browser turns a recording into 16 kHz audio and sends it to Hearth (on a desktop, the same computer; with the household server, over the home network; on a hosted Hearth, to the operator's server). Recordings are not kept by the speech path. Leftover temp files are swept at start-up.
- The AI log records how long a recording was (`audio_ms`), never the audio or the words.
- Adults' speech features need the household switch, and voice typing also the person's own preference. Dictation needs the student's switch.

---

## 4. Everything else that can leave the machine

| What | What leaves, and to where | Default | Who turns it on |
|---|---|---|---|
| Program feed | Hearth asks `<feeds.url>/<state>.json` and its `.sig` file. The request shows the state's code and the computer's address. No household data. The feed is checked against the signing key before use, and the last good copy is kept on failure. It is checked at start and every `feeds.poll_hours` (24 by default) | **Off.** `[feeds] url` is empty, so Hearth shows that program feed sync is off. Feed hosting is not available yet (DEFERRED) | Whoever runs the install, in the config file or `HEARTH_FEEDS_URL`. No screen |
| Calendar sync (Google, Microsoft) | That calendar's events are read into Hearth as read-only events. Only if the guardian ticks "Also send Hearth's blocks to this calendar" when syncing it are the titles, start and end, repeat rule and time zone of the Hearth blocks in that calendar's lane sent too | **Not available yet.** This build has no app registration, so Settings → Calendars shows "Not configured" and nothing is sent or attempted (DEFERRED) | — |
| Calendar sync (CalDAV) | Hearth signs in to the CalDAV server at the address the guardian gives, sending the user name and app password over HTTPS. Hearth reads that calendar's events. Hearth's blocks (title, start and end, repeat rule, time zone) are sent only if the guardian ticks "Also send Hearth's blocks to this calendar" when syncing it; otherwise the link is read-only ("events come into Hearth") | **Off** until a guardian connects one in Settings → Calendars. Sending blocks starts unticked | A guardian ("Connect", then "Sync a calendar", with the box ticked to send blocks; syncs on "Sync now"). On a hosted Hearth the address must be https on the public internet (ADR-177) |
| Calendar feeds (ICS) | Hearth serves a read-only calendar at a secret link. Anyone with the link can read it. A student's feed has her own lane and the together lane | Links exist, but can only be reached where the Hearth server can be reached | A guardian copies a link; "Rotate link" makes the old one stop working |
| Household server | Hearth's pages and data go to tablets and computers on the home network, over plain `http` | **Off.** "Off: only this computer can open Hearth." | A guardian, Settings → Household server → "Turn on". Nothing is opened to the internet, but it listens on every network this computer is on, not just the home network. On public or shared Wi-Fi, other people on that network can reach Hearth's sign-in pages over plain `http`. Turn it off when away from home |
| Community (Matrix) | Sign-in name and password to the homeserver at sign-in. Then messages, shared events (title, start, end, location), shared lessons (title, objectives, minutes) and shared data-only packs. **Rooms are not end-to-end encrypted** (ADR-037): the homeserver's operator can read them. The sign-in is kept on this computer and never exported | **Off.** `[community] homeserver` is empty, so the community is hidden. No homeserver is hosted yet (DEFERRED) | The install's operator sets the homeserver; then a guardian signs in and must tick "I agree to the community code of conduct". Students and co-teachers never reach it |
| Parent search (discovery service) | — | **Not available in the app.** The `hearth-discovery` service exists and the config has `[community] discovery_url`, but no Hearth screen or command uses it yet | — |
| Plugin network access | A code plugin with `net:<host>` can send HTTPS requests to that exact host (no redirects, 10 seconds, 5 MB); on a hosted Hearth only to public internet addresses (ADR-160). It can send anything its other permissions let it read, including the events it was granted, some of which a student's actions start (section 5) | **Off.** No plugin is installed by default, and each permission must be ticked at install. Updates that ask for more wait for approval | A guardian (Settings → Plugins). A kill switch turns off all code plugins and each can be paused; on a hosted Hearth the kill switch is the operator's. Every host-function call is in the plugin call log |
| Plugin AI requests | Through the gateway, as in section 3 | **Off** (`plugin:<id>` switch) | A guardian |
| Connected AI apps (MCP) | An app reads what its tools return, **with real names**, and may send it to its own AI service. Tools say what they share (for example "student names, ages, grade levels and courses"; the gradebook shares "grades and scores"). Draft tools return only the draft's id and status | **Off.** No connection exists by default | A guardian, Settings → AI → Connected apps. The dialog warns: "An AI app may send what it reads, including names, grades, reading logs and progress, to its own AI service." Connections expire after 90 days and can be revoked |
| Cloud AI providers | Section 3 | **Off** | A guardian adds a provider (Settings → AI → Providers), turns a feature on and allows the cloud for it |
| Speech model download | An HTTPS download of a whisper.cpp model from a fixed catalog on `huggingface.co`. No household data. Each file comes from one fixed commit of the official repository (`huggingface.co/ggerganov/whisper.cpp`) and must have its exact size, the whisper.cpp model header (ggml) and its known SHA-256 fingerprint, or it is deleted and nothing is installed (ADR-174). Kokoro has no download; a guardian points Hearth at a folder | Allowed on a desktop (`[speech] allow_download`), but nothing downloads until a guardian asks. Always off on a hosted Hearth | A guardian, "Download a speech model" |
| ISBN lookup | The ISBN, to `openlibrary.org`. Only the book's details come back | Only when asked | An adult, in "Add a book · scan ISBN" |
| College search links (Transcript → College targets) | The college name the guardian typed in "Find a college's requirements", as a web search ("<college> homeschool admission requirements" or "<college> common data set"), to the search site in `[college] search_url`. The guardian's own web browser opens the link, so the search site sees that browser's address and the typed name, nothing else. **Hearth itself sends nothing:** typing the name makes no call to Hearth, and the server and desktop app make no request for it; nothing is fetched, scraped or cached (ADR-189). Copy search text only puts the words on the clipboard | The links appear only once a name is typed, and nothing leaves until the guardian clicks one. The build default is `https://duckduckgo.com/?q=` (the release default is the maintainer's choice, DEFERRED); an empty `search_url` hides both links | A guardian, by clicking **Search the web** or **Find its Common Data Set**. The install's operator sets `[college] search_url` (`HEARTH_COLLEGE_SEARCH_URL`) |
| Library link check | A `HEAD` (or `GET`) request to each link the Library shows (enabled packs and active content plugins; a disabled or paused plugin's links are not requested), weekly, so a dead link is never shown as live. Redirects are followed (up to 10), so the site a link redirects to sees the request too; on a hosted Hearth only to public internet addresses (ADR-160). No household data, but each site sees the computer's address. If no site on two or more hosts answers, Hearth takes the computer to be offline, keeps the last results and tries again a day later (after three such days in a row it records the links as unreachable) | **Off.** `[library] link_check = false`; links show "Link not checked yet" and can still be opened, and results stored by an earlier version are ignored | The install's operator (`[library] link_check` in `hearth.toml`, or `HEARTH_LIBRARY_LINK_CHECK`). When on, the first check runs at the next start, then weekly. The Library header says whether it is on |
| Backups | A full copy (database and files) once a day to `<data_dir>/backups` | On, to this computer | A guardian can point it at an external drive or a synced folder (Settings → Backup). A synced folder sends copies to that sync service |
| Update checks | None. The desktop app has no updater | — | — |
| Telemetry | None. Logs go to the console only (`telemetry.rs`) | — | — |
| Fonts and web assets | None downloaded. The fonts ship with Hearth: Inter and Space Grotesk, and Atkinson Hyperlegible for the easier display (an installed copy first, else the file this Hearth serves; ADR-169) | — | — |

---

## 5. What students can and cannot trigger

Students can:

- Use a student helper (hint tutor, writing coach, word help, practice quiz, dictation) **only** when a guardian turned it on for the household and for that student. Younger-student mode allows only word help and dictation.
- Use a helper only on their own work. Content helpers are off on a test and during an assessment. Helpers that work on an assignment stop once it is turned in. None runs where the guardian turned helpers off for the course or assignment. Daily minutes, counts and hints per problem are capped.
- Use "Hear it" read-aloud (Kokoro on this Hearth, or the device's own voices).
- Change their own display and their "Hear it" button.
- Write and change their own goals on **About me** (below).

Students cannot:

- Run any adult or guardian AI feature, choose a model, change any AI or cloud setting, or start a model check.
- Reach the community, connected AI apps (MCP), plugins (there are no student plugin slots), settings, the AI log, export or delete.
- Download speech models or look up an ISBN.
- See an answer key, another student's work, or the originals Hearth withheld from them.

Note on plugins: students cannot open or run plugins. But some of their actions are plugin events: turning in work (`assignment.submitted`), logging reading (`reading.session_logged`) and changing a block's status (`block.status_changed`). A code plugin the guardian granted that event receives it. If that plugin also has network (`net:<host>`) or AI (`ai:complete`) permission, it can send what it was given off this computer.

**A child's goals (About me, R32).** "Colleges I'm hoping for" and "After school, I'd like to…" are written by the child, in the child's own words, and stored exactly as typed (up to 1,000 characters each, table `student_goal`). Only that child writes them, keyed by her own sign-in (`goals.mine`, `goals.setMine`); a sibling never sees them. The guardian can read them, read-only, under Settings → Students (`goals.get`, guardians only); a co-teacher can't. Nothing else in Hearth reads them: not the gap view, not reports or the high-school record export, not any AI feature or model, not a plugin (Plugin API v1 has no way to read them) and not a connected AI app (no MCP tool or resource returns them; `addendum_2_text_never_reaches_an_ai_app`). The audit row for a save names who saved, never the text. They are in the household export ("Download everything") and are removed by "Delete everything". College targets are guardian-only in the same way: no model, plugin or connected AI app reads them, and they leave only in the household export.

Every helper call a student makes, and every refusal after the "own work" check, is written to the AI log with the student as the one who asked. Every helper conversation is kept for the guardian. Co-teachers cannot read them.

---

## 6. Transparency: the AI log, conversations and exports

- **AI log** (Settings → AI → AI log). One row per model call, refusal, cached answer, block, speech engine call and connected-app call. It shows when, who asked (a person, `plugin:<id>` or `app:<id>`), the feature or app, the data class, where it went (Local or Cloud, with the provider's name and model, kept even if the provider is removed later), tokens, cost and the outcome. **It never holds the prompt, the answer, the audio or a key.** Filters by feature, outcome and dates; "Download CSV".
- **What leaves this computer** card at the top of Settings → AI: how many features run locally and how many may use the cloud. "Names are replaced before anything is sent."
- **Helper conversations** (Settings → AI → Students → "Read conversations"): every turn the student saw, and behind a disclosure, any AI reply Hearth withheld and why.
- **Drafts inbox:** every AI draft with its feature, provider, model and time until a guardian accepts, edits or discards it.
- **Plugin call log** (Settings → Plugins): every host-function call by plugin, function, capability, time and size.
- **Settings → Privacy:**
  - "What you agreed to" lists each consent record with its date and version (section 7).
  - "Download everything" gives `hearth-export-<date>.zip`: `export.json` (every table of the household, open JSON) and every file. It includes the AI log, consents, helper conversations and the audit log. Sign-in sessions, calendar and community sign-ins, and AI keys are never exported. Connected apps are included as records (name, access level, dates; never the token itself, only its hash). An imported copy has every connection revoked.
  - "Delete everything" (typing the household's name) removes every row and file for the household, its AI keys first. On a desktop, files no longer used are removed. On a hosted Hearth the household's file folder is removed. **Backups Hearth already made are not deleted**: the copies in the backup folder (`<data_dir>/backups`, or the external drive or synced folder you chose) still hold the database and files. Delete them yourself.
- Settings → Export / Import also offers a CSV export (one file per table).

---

## 7. Hosted mode and its consent flows

A hosted Hearth (`[server] hosted = true`, `HEARTH_SERVER_HOSTED`) is one server for many households. Families' data is then on the operator's server, not on their own computer. Hosted mode is built and tested but not ready to open to the public: it still needs the PostgreSQL layer, per-household backups, an OAuth server for connected apps, a key management service for AI keys, the separate parental consent for AI, and this legal review (DEFERRED).

What is different on a hosted Hearth:

- Guardians sign up at `/signup` ("Create your household"). Students never sign up. A guardian creates each student.
- Each household is isolated. A test suite runs every command as a second household's guardian and student and fails on any leak (ADR-041). Files are kept per household.
- Backups, imports, the plugin kill switch and speech models are the operator's, because each covers every household on the server. A household that tries one is refused and told why.
- Content packs go into the household's own catalog: other households never see or change its templates, resources, studies, categories or dates, and it sees the built-in catalog plus its own (ADR-177). A household can't install a code plugin or a compliance pack there.
- Calendar accounts are the household's own. The CalDAV app password and calendar tokens are kept in the server's encrypted secrets file under the household, never in the database, an export or a backup, and are deleted with the household. CalDAV must be an https address on the public internet. The server gives each CalDAV request 30 seconds, reads at most 5 MB of each answer and fetches at most 2,000 events in one sync, so one household's calendar server can't tie up the server for the others. Google and Microsoft calendars can't be connected on a hosted Hearth yet (DEFERRED).
- AI providers must be public services, so every provider is Cloud.
- What the server requests for a household (AI providers, plugin network access, also while a plugin starts, and the library link check, whose links can come from a household's content plugin) reaches public internet addresses only. Each connection looks the name up again and drops private, loopback, link-local and other non-public answers; a literal non-public address is refused before any request; the link check refuses a redirect to one (ADR-160). Operators should still block outbound traffic to private ranges at the network level. If the server sends through an outbound proxy, the proxy looks up the names, so it must refuse private ranges itself, and a proxy on a private network should be named by its IP address (the server logs a warning at start when a proxy variable is set).
- **No student work (D2) goes to a cloud model.** It is refused either way. With no cloud allowance for that feature (the default; turning a student helper on in the Students tab sets none), the refusal is "not allowed" (logged `denied_cloud_not_allowed`), and the person is told to use a local model or allow it in Settings → AI. If a guardian has allowed "Cloud, student work too" for the feature, it is still refused, logged `denied_hosted_consent`, and the person sees: "On a hosted Hearth, student work can't go to a cloud model yet; that needs a separate parental consent." Because every hosted provider is Cloud, D2 features that need a chat model (the hint tutor and writing coach among them) cannot answer on a hosted Hearth. The speech engines still run on the operator's server.
- **Connected AI apps** sign in through the operator's OAuth authorization server (ADR-110). Hearth issues no tokens there. Only a guardian's login is accepted. Access is capped at Draft. Read tools and resources that share student work (D2) are refused with the parental-consent message above.

### What Hearth asks and records

Consent records are kept in the `consent` table, append-only, and listed in Settings → Privacy → "What you agreed to" (`privacy.consents`). Each row has its kind, a version, the student it is about (if any), who gave it and when.

| Kind (label in "What you agreed to") | When it is recorded | What the person is shown or asked | Version recorded |
|---|---|---|---|
| `account`: "Created the household account (privacy notice)" | When the guardian creates the household: hosted sign-up (`auth.signup`) or desktop first-run setup | **No privacy notice is shown and no box is ticked.** The form asks for name, login, password, household name, state and time zone. The record is written as the household is created | `2026-11` (a placeholder, `privacy::PRIVACY_VERSION`) |
| `student_account`: "Created a student account for your child" | When a guardian adds a student | Nothing extra is shown or asked | `2026-11` (placeholder) |
| `community_conduct`: "Joined the community (code of conduct)" | When a guardian signs in to the community | Sign-in is refused unless "I agree to the community code of conduct" is ticked. Also in the audit log | `2026-11` (`CONDUCT_VERSION`) |
| `plugin_capabilities`: "Gave a code plugin permissions" | **Not recorded in `consent` at this time.** The label exists, but no code writes this kind | The install dialog lists every permission ("It asks to", "It wants to know when"), each one ticked; unticked ones are never granted | — The grants are kept on the install record and in the audit log (`plugin.install`, `plugin.update`) |

Other approvals that are not `consent` rows:

- **Connected AI apps:** creating a connection; choosing Admin access needs the box "I understand what admin access allows", and Hearth records when it was ticked. On a hosted Hearth, the app signs in instead through the OAuth sign-in at the operator's server. Hearth keeps a connection row (audited) and logs every call.
- **AI features and student helpers:** each switch and cloud allowance is audited (`ai.feature.set`). The per-student switch is the guardian's approval for a helper.
- **Separate parental consent for sending student work to a cloud AI service on a hosted Hearth:** **not built.** Until it exists, the rule above refuses it.

Note for the reviewer: the `account` and `student_account` records say a privacy notice was accepted, but no notice text is shown at that step, and the version is a placeholder. Deciding what the notice says, and whether a guardian must see and accept it first, is part of the DEFERRED review.

---

## 8. What Hearth never stores

- **A textbook's text or problems.** Hearth stores a book's **structure** (chapters, sections, page ranges, problem numbers) and the guardian's private **answer key**, typed from the guardian's own solutions manual (`books/structure.rs`, `answers/keys.rs`). The hint tutor tells the model it cannot see the book.
- Text and photos used only for one AI request: a pasted passage for leveled text, and the photo of a contents page. They are sent with that request and not kept. Only a photo's hash is used (for the cache key, the leak scan and the cost estimate).
- Photo answers and handwriting read photos that are already saved on a student's turned-in work. Hearth keeps those photos as the student's work. The AI request makes no extra copy.
- Recordings: turned into text and not kept by the speech path.
- Translations: shown in place and never stored or cached.
- Prompt and answer text in the AI log.
- AI keys in the database, exports or backups. Only a hash of each connected-app token is kept.

---

## 9. Open points for the reviewer

These are facts of the code today, listed so the review can decide whether they are acceptable:

1. The `account` and `student_account` consents are recorded without showing a notice, with a placeholder version (section 7).
2. Plugin permission grants are not written to the `consent` table, though Settings → Privacy has a label for them and the S229 entry in `docs/DEFERRED.md` lists them as recorded. They are in the audit log.
3. A guardian can allow the cloud for a student helper only through the `ai.feature.set` command. If they do, on a desktop or self-hosted Hearth, the hint tutor's prompt, including one problem's answer key, can go to a cloud model: when that cloud model is picked for the hint tutor, or when no local model is set up or answering (section 3.1).
4. Connected AI apps receive real names. Pseudonymization applies only to Hearth's own model requests.
5. Community rooms are not end-to-end encrypted.
6. The household server serves over plain `http`, and it listens on every network the computer is on, so on public or shared Wi-Fi others on that network can reach its sign-in pages.
7. The weekly library link check is off by default and has no switch in Settings: only `[library] link_check` in `hearth.toml` turns it on. When on, it follows redirects. It sends no household data.
8. Photos sent to a vision model are not masked.
9. Encryption at rest is not available yet (DEFERRED). Data relies on the operating system account and full-disk encryption.
10. "Delete everything" does not delete backups Hearth already made (in `<data_dir>/backups` or the folder the guardian chose). They still hold full copies of the database and files (section 6).
11. Some student actions (turning in work, logging reading, changing a block's status) are plugin events. A code plugin granted such an event, with network or AI permission, can send what it received off the computer (section 5).
