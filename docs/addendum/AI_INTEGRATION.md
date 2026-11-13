# AI integration — MCP server, local and cloud models, and what AI is for

**Status:** Approved for build after S232 (see `IDEA_ADDENDUM.md`). Research current as of November 12, 2026. Sources are listed in §11.

## 1. Summary

Hearth gets AI in two directions, sharing one tool layer:

1. **Hearth as an MCP server.** Any MCP-capable AI app (desktop assistants, coding agents, local agent runners) can read Hearth data and propose changes through tools the guardian authorizes.
2. **Hearth as an AI client.** Hearth's own features (draft feedback, plan a catch-up week, write report-card comments, transcribe a narration) call a model through a **model gateway** that speaks to local runtimes (Ollama, llama.cpp, LM Studio and anything else OpenAI-compatible) and cloud APIs (Anthropic, OpenAI and OpenAI-compatible providers).

Both directions use the same tool registry, which is the command registry from PROJECT.md §B4 with AI annotations. Nothing is built twice.

Three rules shape everything: AI is off until a guardian turns it on; AI drafts and the guardian approves; numbers come from code, never from a model.

## 2. Principles

| Principle | What it means in the build |
|---|---|
| Optional | No feature depends on AI. Every AI entry point is hidden when no provider is configured. |
| Guardian approval | AI output lands in an **AI drafts inbox**. Nothing reaches a child, a calendar, a gradebook or an email until a guardian accepts it. |
| Local first | If a local provider is configured, every feature routes there by default. Cloud is chosen per feature, never globally by accident. |
| Data classes | Every feature declares the most sensitive data it sends. Cloud is allowed per class only when the guardian enables it. |
| Deterministic numbers | Analytics, trends, flags, totals and grades are computed in code (`PROGRESS_ANALYTICS.md`). Models only explain them. |
| Provenance | Every AI output records provider, model, prompt version, input hash and time, and carries an "AI draft" label until accepted. |
| Guarded student use | Student-facing AI is opt-in per student, hint-only, time-limited and fully logged for the guardian. |

### Data classes

| Class | Contents | Default destination |
|---|---|---|
| D0 | No household data (e.g. "explain the distributive property") | Any provider |
| D1 | Household planning data without student work: schedule, course and textbook structure, book titles | Local; cloud if guardian allows D1 |
| D2 | Student work and performance: submissions, answers, grades, reading logs, progress metrics | Local only unless the guardian allows cloud for that specific feature |
| D3 | Sensitive notes: learning differences, health or behavior notes, IEP-style plans | Local only; cloud never offered |

Before anything leaves the machine, names are pseudonymized ("Student A"), dates of birth become ages, and free-text fields are scanned for the household's known names and addresses.

## 3. Hearth as an MCP server

### 3.1 Protocol target

The current MCP specification revision is **2026-07-28**. It made the protocol stateless: the initialize handshake and protocol-level sessions are gone, each request carries its own protocol version and client capabilities, and servers implement a `server/discover` method. The same revision deprecated Roots, Sampling and Logging (they remain for at least twelve months) and made MCP Apps (server-rendered UI) an official extension. Hearth targets 2026-07-28 and also answers 2025-11-25 clients where the SDK allows, because many clients will lag.

**Consequence for the design:** Hearth must not rely on MCP sampling to borrow the client's model. When Hearth needs a model for its own features, it calls one through its model gateway (§4).

**SDK:** the official Rust SDK, `rmcp` 3.x, supports 2026-07-28 with stdio and stateless Streamable HTTP transports. It is classified Tier 3 in the SDK tiering, so pin the version, wrap it behind a small internal trait, and keep conformance tests so the SDK can be swapped if needed.

### 3.2 Transports

| Mode | Transport | Who connects |
|---|---|---|
| Desktop | stdio: `hearth-mcp --household <id>` launched by the AI app; it talks to the running desktop app over a local socket with a guardian-issued token | AI apps on the same computer |
| Household server / self-hosted | Stateless Streamable HTTP at `POST /mcp` on the Hearth server | AI apps on the LAN or remote, with a bearer token |
| Hosted | Streamable HTTP with OAuth 2.1 authorization per the MCP authorization spec | Remote AI apps |

Validate `Origin` on HTTP and reject unknown origins with 403. Never expose `/mcp` without authentication.

### 3.3 Authorization: "Connected AI apps"

A guardian creates a connection in Settings → AI → Connected AI apps, picks a scope and gets a token (stdio/LAN) or completes an OAuth consent (hosted).

| Scope | Allows |
|---|---|
| `read` | Read tools and resources only |
| `draft` | `read` plus tools that create items in the AI drafts inbox |
| `admin` (hidden behind an "I understand" toggle) | `draft` plus tools that apply accepted drafts. Never available to student accounts. |

Tokens are per app, revocable, expire after 90 days by default, and every call is written to the AI log with the app name. Students can never create or use a connection.

### 3.4 Tool surface

Each command in the registry gains an annotation:

```rust
#[command(name = "schedule.listRange", role = Member,
          mcp = Mcp { expose: true, kind: Tool, scope: Read, data_class: D1, read_only: true })]
```

The MCP layer is generated from these annotations, so adding a command with `expose: true` publishes it with its JSON Schema. Return `tools/list` in a deterministic order (the 2026-07-28 changelog recommends this for client caching).

Initial exposed tools:

| Tool | Scope | Class | Notes |
|---|---|---|---|
| `hearth_list_students` | read | D1 | names, ages, grades, courses |
| `hearth_get_schedule` | read | D1 | occurrences for a date range |
| `hearth_get_textbook_structure` | read | D1 | chapters, sections, problem numbers; never answer keys |
| `hearth_list_assignments` | read | D2 | due, status, course |
| `hearth_get_gradebook` | read | D2 | per course averages and items |
| `hearth_get_reading_log` | read | D2 | books, dates, sessions |
| `hearth_get_progress` | read | D2 | computed metrics and flags from PROGRESS_ANALYTICS |
| `hearth_get_compliance` | read | D1 | pack requirements, tasks, program windows with sources |
| `hearth_search_library` | read | D0 | materials and research entries |
| `hearth_draft_assignments` | draft | D1 | proposes assignments from a textbook + template |
| `hearth_draft_schedule_change` | draft | D1 | proposes moves/additions; shown as a diff |
| `hearth_draft_message` | draft | D1–D2 | email/letter/notes draft |
| `hearth_draft_feedback` | draft | D2 | feedback and suggested score for a submission |
| `hearth_draft_report_comments` | draft | D2 | term comments per student/course |
| `hearth_draft_plan` | draft | D1 | syllabus, unit study or project plan |
| `hearth_apply_draft` | admin | — | applies a draft the guardian already accepted in the UI |

Resources (read): `hearth://students/{id}/summary`, `hearth://textbooks/{id}/structure`, `hearth://progress/{studentId}/{range}`, `hearth://compliance/{jurisdiction}`.

Prompts (templates the client can offer the user): `plan_week`, `catch_up_plan`, `weekly_digest`, `report_card_comments`, `unit_study`, `project_plan`.

Later (optional): MCP Apps extension to render Hearth's progress charts inside AI apps that support it.

## 4. Hearth as an AI client: the model gateway

### 4.1 Provider adapters

Two adapters cover nearly every provider:

| Adapter | Covers |
|---|---|
| OpenAI-compatible Chat Completions | Ollama (`http://localhost:11434/v1`), llama.cpp `llama-server` (`/v1`), LM Studio, vLLM, OpenAI, and hosted OpenAI-compatible providers |
| Anthropic Messages API | Claude models; also local runtimes that expose an Anthropic-compatible API |

Both Ollama and llama.cpp support tool calling, structured outputs and image input through these APIs. Capability still varies by model, so the gateway **probes each configured model** on first use (tool call, JSON-schema output, image input, context length) and stores the result. Features declare what they need; the router only offers models that passed the probe.

Small local models are less reliable at producing valid tool-call JSON for complex schemas. The gateway therefore validates every structured output against its JSON Schema, retries once with the validation error, and falls back to a simpler schema or plain text when allowed.

### 4.2 Routing

```
feature request ──► policy check (data class, guardian settings, student/guardian actor)
                ──► pick provider (feature preference → local default → allowed cloud)
                ──► build context (minimal records, pseudonymize, token budget)
                ──► call model (stream; timeout; cost meter)
                ──► validate (schema), post-check (no names leaked back, no answers in student hints)
                ──► store draft + provenance ──► AI drafts inbox / UI
```

Model tiers, set per feature with sensible defaults: **small** (local 7–9B class; drafting, classification, short feedback), **vision** (photo of work, table-of-contents parsing), **long** (cloud or large local; long documents, term narratives). A feature can run on a smaller tier when its context is kept small.

### 4.3 Speech and vision (all optional)

| Capability | Local option | Uses |
|---|---|---|
| Speech-to-text | whisper.cpp (no Python, no GPU required) | transcribe narrations, voice activity logging, dictation for kids who struggle to type |
| Text-to-speech | Kokoro (Apache-2.0, small, runs on CPU); browser speech synthesis as fallback | read-aloud for early readers, "Hear it" on the tablet |
| Vision | a local vision model through the gateway, or a cloud vision model if allowed | read final answers from a photo of a worksheet, transcribe handwriting, turn a photographed table of contents into a structure tree |

Piper was the usual local TTS choice but its project was reportedly archived in October 2025; prefer Kokoro and keep the TTS behind an interface.

### 4.4 Efficiency

1. **One tool layer** for MCP and the internal assistant.
2. **Code computes, model narrates.** Analytics, pacing math and answer checking stay deterministic; prompts receive the computed results, which keeps prompts short and lets small local models do the job.
3. **Templates are versioned content.** Every feature's prompt is a file in `packs/ai/prompts/<feature>.md` with a version, input schema and output schema; they ship as content and are testable.
4. **Minimal context.** Each feature has a context builder that selects only the records it needs (for example, the last 10 graded items of one course) within a token budget.
5. **Caching.** Results are cached by input hash (e.g. comprehension questions for chapter 9 of a given book), so repeat requests cost nothing.
6. **Background jobs.** Weekly digests and term comments run overnight on the local model and are waiting in the inbox in the morning.
7. **Cloud cost control.** Monthly budget per provider, a usage meter, and provider-side prompt caching where available.
8. **Evals.** Each feature has golden fixtures and a mock provider in tests; an optional `hearth-cli ai eval <feature> --provider <id>` runs them against a real model and reports schema validity and rubric scores.

## 5. What AI is for

Researched against what teacher AI products offer (MagicSchool alone lists 80+ teacher tools: lesson plans, rubrics, quizzes, report-card comments, parent emails, text leveling, IEP drafts, misconception generators and more), what homeschool record-keeping apps do (Homeschool Fox logs activities from voice or text), and what the learning research supports. Every feature produces a draft for guardian approval unless noted.

**Legend:** Class = data class sent (§2). Local = works on a small local model (✓), needs a vision/speech model (V), or benefits from a larger model (L). Phase = build phase in BUILD_PLAN_2.

### 5.1 Planning

| Feature | What it does | Class | Local | Phase |
|---|---|---|---|---|
| Syllabus / scope and sequence | From a textbook's structure, the term calendar and a pace, drafts a term syllabus with weekly targets and review weeks | D1 | ✓ | 24 |
| Week plan draft | Proposes next week's blocks from rhythms, due work and carry-overs; shown as a diff on the week planner | D1 | ✓ | 24 |
| Catch-up plan | When a student is behind plan, proposes a realistic catch-up schedule (spread, not crammed) | D1–D2 | ✓ | 24 |
| Project planning and creation | Turns a project idea ("build a birdhouse and measure it") into milestones, materials, subject mappings and scheduled blocks | D1 | ✓ | 24 |
| Unit study builder | Cross-subject unit from a theme or a book (e.g. a sea novel → map work, ship history, knots, measurement) | D1 | L | 24 |
| Field trip / outing planner | Turns an outing into learning goals, prep reading, a follow-up narration prompt and a portfolio page | D1 | ✓ | 24 |
| Family rhythm helper | Suggests a day rhythm for given ages and constraints (e.g. co-op day, nap time) | D1 | ✓ | 24 |

### 5.2 Creating materials

| Feature | What it does | Class | Local | Phase |
|---|---|---|---|---|
| Extra practice sets | Original practice problems "like section 4.3" at a chosen difficulty, never copied from the book | D1 | ✓ | 24 |
| Retrieval practice and spaced review | Short mixed review quizzes scheduled on a spacing schedule across past chapters | D1 | ✓ | 24 |
| Comprehension questions | Questions for a book chapter at literal, inferential and evaluative levels | D0–D1 | ✓ | 24 |
| Narration and discussion prompts | Prompts for oral or written narration and read-aloud discussion | D0 | ✓ | 24 |
| Rubrics | Rubric for any assignment type, editable, reusable | D1 | ✓ | 24 |
| Leveled and scaffolded text | Rewrites a passage at a target reading level, or adds glossary and guiding questions | D0 | ✓ | 24 |
| Decodable text for early readers | Short stories restricted to the phonics patterns already taught | D1 | ✓ | 24 |
| Vocabulary lists and flashcards | From a book chapter or topic, with spaced-review scheduling | D0 | ✓ | 24 |
| Interest-based word problems | Word problems using the child's interests (set by the guardian) | D1 | ✓ | 24 |
| Printable worksheets | Formats generated practice as a printable page | D1 | ✓ | 24 |

### 5.3 Grading and feedback

| Feature | What it does | Class | Local | Phase |
|---|---|---|---|---|
| Writing feedback against a rubric | Rubric-aligned comments and a **suggested** score with evidence quotes; the guardian edits and decides | D2 | L | 24 |
| Photo answer reading | Reads final answers from a photographed worksheet so auto-check can run; low-confidence items go to the guardian | D2 | V | 24 |
| Handwriting transcription | Turns a photographed page into text for review and search | D2 | V | 24 |
| Misconception finder | Looks across wrong answers for a pattern ("adds denominators when adding fractions") and names it with examples | D2 | ✓ | 24 |
| Narration transcription | Transcribes a recorded narration so it can be read, graded and kept in the portfolio | D2 | V | 24 |

### 5.4 Progress and "what to do when a child is struggling"

| Feature | What it does | Class | Local | Phase |
|---|---|---|---|---|
| Weekly progress digest | Plain-language summary of the week built from computed metrics and flags, with the charts attached | D2 | ✓ | 24 |
| Flag explainer | For each analytics flag, explains what the numbers show and what else could explain it | D2 | ✓ | 24 |
| Struggle playbook | Suggests next steps tied to the evidence: more retrieval practice and spacing, smaller chunks, a different representation, an easier placement, a break | D2 | ✓ | 24 |
| Mastery gap review | Turns the mastery map's weak sections into a short review plan | D2 | ✓ | 24 |
| Placement interpretation | Explains external or in-app placement results in parent terms (after the assessment engine) | D2 | ✓ | 24 |

### 5.5 Communication and documents

| Feature | What it does | Class | Local | Phase |
|---|---|---|---|---|
| Email and message drafts | Co-op organizers, tutors, a returning school, relatives' updates | D1–D2 | ✓ | 24 |
| Report-card comments | Strengths and growth areas per course, grounded in grades and samples | D2 | ✓ | 24 |
| Portfolio captions and term narrative | Captions for starred samples and a one-page term narrative | D2 | ✓ | 24 |
| Transcript course descriptions | Course descriptions from the course, textbook and work done | D1 | ✓ | 24 |
| Compliance letter drafts | Fills the pack's templates in the guardian's voice; never invents legal requirements | D1 | ✓ | 24 |
| Co-op lesson and meeting agendas | Agenda, roles and materials for a co-op session | D1 | ✓ | 24 |

### 5.6 Admin, research and library

| Feature | What it does | Class | Local | Phase |
|---|---|---|---|---|
| Ask Hearth | Answers questions about the household's own data ("how many hours of math this term?") using read tools, citing the records | D1–D2 | ✓ | 24 |
| Compliance Q&A | Answers only from the installed pack and its sources, with citations; says "not in the pack" otherwise | D1 | ✓ | 24 |
| Research library explainer | Plain-language summary of a library study and what it does and does not show | D0 | ✓ | 24 |
| Resource finder | Searches the materials directory for a topic, grade and budget | D0 | ✓ | 24 |
| Voice activity logging | "We did 30 minutes of fractions and a nature walk" → proposed done blocks and attendance | D1 | V | 24 |
| Table-of-contents to structure | Photo of a textbook's contents page → proposed structure tree (structure only) | D1 | V | 24 |

### 5.7 Student-facing (opt-in per student, guarded)

| Feature | What it does | Class | Local | Phase |
|---|---|---|---|---|
| Hint tutor | Socratic hints on an assignment problem; uses the guardian's answer key privately to steer; never states the answer or does the work | D2 | ✓ | 25 |
| Writing coach | Asks questions about the student's draft; never rewrites it | D2 | ✓ | 25 |
| Read-aloud and word help | Reads text aloud and explains a word in kid language | D0 | V | 25 |
| Practice quiz | Generates a short self-check quiz on the current section | D1 | ✓ | 25 |
| Dictation | Speech-to-text for typing practice and narration | D2 | V | 25 |

Student tutor guardrails: hint-only system prompt with the answer key supplied privately; an output checker that blocks any message containing the final answer; a cap on hints per problem and minutes per day; no tutor during assessments; transcripts visible to the guardian; a visible "AI helper" label. The guardian can turn it off per student, per course or per assignment.

### 5.8 Accessibility

Read-aloud for any page, dictation, dyslexia-friendly display mode, and translation of guardian-facing pages and messages for multilingual households. Translation of student work is not offered.

## 6. Why the guardrails look like this

- **Unrestricted AI can hurt learning; guarded AI can help.** A field experiment with nearly 1,000 high school math students (PNAS, 2025) found that a standard chat interface raised practice performance but left students doing worse once access was removed, while a tutor designed to give hints instead of answers largely avoided that harm. A randomized crossover trial in a large introductory physics course (Scientific Reports, 2025) found a tutor built on research-based teaching principles produced larger learning gains than an in-class active-learning session. Hearth's student features follow the guarded-tutor pattern.
- **AI grading is not reliable enough to be final.** A 2025 systematic review of 49 peer-reviewed studies on LLM-powered assessment found agreement with human raters ranging from very high to poor depending on task and setup, and concluded that human oversight remains crucial. Hearth shows suggested scores with evidence; the guardian assigns the grade.
- **What to suggest when a child struggles.** The best-supported study strategies in a major review (Psychological Science in the Public Interest, 2013) were practice testing and distributed practice; rereading and highlighting rated low. The struggle playbook and spaced-review features lean on these.
- **Children's privacy.** The amended COPPA Rule (compliance date April 22, 2026) requires separate verifiable parental consent before disclosing children's personal information to third parties when the disclosure is not integral to the service, and names AI training among non-integral purposes. In the hosted mode, sending student data to a cloud AI provider therefore needs its own consent flow; the desktop and self-hosted modes keep the guardian as the one choosing and configuring the provider. Legal review of the hosted flows is a deferred, human item.

## 7. Settings and screens

- **Settings → AI → Providers:** add local (URL, model list fetched from the runtime, capability probe results) or cloud (API key stored in the OS keychain on desktop, encrypted at rest on servers; data-retention note).
- **Settings → AI → Features:** one row per feature: on/off, provider, model tier, allowed data class, monthly budget for cloud.
- **Settings → AI → Students:** per student, which student-facing features are on, daily limits.
- **Settings → AI → Connected AI apps:** MCP connections with scope, last used, revoke.
- **AI drafts inbox:** every draft with source feature, provider, model, time; Accept / Edit / Discard; accepted drafts apply through the normal commands.
- **AI log:** every model call and MCP call with feature or app, data class, provider, tokens, outcome. Exportable.

Mockup: `design/mockups/AISettings.dc.html`.

## 8. Data model additions

```sql
CREATE TABLE ai_provider (id TEXT PRIMARY KEY, household_id TEXT NOT NULL, kind TEXT NOT NULL CHECK (kind IN ('openai_compat','anthropic')),
  label TEXT NOT NULL, base_url TEXT NOT NULL, is_local INTEGER NOT NULL, secret_ref TEXT, created_at TEXT NOT NULL);
CREATE TABLE ai_model (id TEXT PRIMARY KEY, provider_id TEXT NOT NULL REFERENCES ai_provider(id) ON DELETE CASCADE,
  name TEXT NOT NULL, tier TEXT, caps_json TEXT NOT NULL, probed_at TEXT);
CREATE TABLE ai_feature_setting (feature_key TEXT NOT NULL, household_id TEXT NOT NULL, enabled INTEGER NOT NULL DEFAULT 0,
  model_id TEXT, allow_cloud_class TEXT, monthly_budget_cents INTEGER, PRIMARY KEY (feature_key, household_id));
CREATE TABLE ai_student_setting (student_id TEXT NOT NULL, feature_key TEXT NOT NULL, enabled INTEGER NOT NULL DEFAULT 0,
  daily_minutes INTEGER, PRIMARY KEY (student_id, feature_key));
CREATE TABLE ai_draft (id TEXT PRIMARY KEY, household_id TEXT NOT NULL, feature_key TEXT NOT NULL, target_type TEXT, target_id TEXT,
  payload_json TEXT NOT NULL, status TEXT NOT NULL CHECK (status IN ('pending','accepted','edited','discarded')),
  provider_id TEXT, model TEXT, prompt_version TEXT, input_hash TEXT, created_at TEXT NOT NULL, decided_at TEXT, decided_by TEXT);
CREATE TABLE ai_call_log (id TEXT PRIMARY KEY, at TEXT NOT NULL, household_id TEXT NOT NULL, actor TEXT NOT NULL,
  feature_key TEXT, mcp_app_id TEXT, data_class TEXT NOT NULL, provider_id TEXT, model TEXT,
  tokens_in INTEGER, tokens_out INTEGER, cost_cents INTEGER, outcome TEXT NOT NULL);
CREATE TABLE ai_cache (input_hash TEXT PRIMARY KEY, feature_key TEXT NOT NULL, output_json TEXT NOT NULL, created_at TEXT NOT NULL);
CREATE TABLE mcp_connection (id TEXT PRIMARY KEY, household_id TEXT NOT NULL, app_name TEXT NOT NULL, scope TEXT NOT NULL,
  token_hash TEXT NOT NULL, created_at TEXT NOT NULL, expires_at TEXT NOT NULL, last_used_at TEXT, revoked INTEGER NOT NULL DEFAULT 0);
CREATE TABLE tutor_session (id TEXT PRIMARY KEY, student_id TEXT NOT NULL, assignment_id TEXT, feature_key TEXT NOT NULL,
  started_at TEXT NOT NULL, ended_at TEXT, transcript_json TEXT NOT NULL DEFAULT '[]', hints_used INTEGER NOT NULL DEFAULT 0);
```

## 9. Prompt template format

`packs/ai/prompts/<feature_key>.md`:

```markdown
---
feature: draft_feedback
version: 1
tier: small
data_class: D2
input_schema: schemas/draft_feedback.input.json
output_schema: schemas/draft_feedback.output.json
---
You are helping a homeschooling parent give feedback on a {{grade_label}} student's {{assignment_kind}}.
Use only the rubric and the student's text below. Quote the student's words as evidence.
Suggest a score per criterion; the parent decides the final grade.
...
```

## 10. Risks

- **Model variance:** outputs differ across models and versions. Pin model names per feature, record them in provenance, and re-run evals when a model changes.
- **Prompt injection** through student text, uploaded documents or fetched pages: treat all such content as data; the internal assistant only gets draft-scope tools; anything that writes needs guardian acceptance.
- **Over-reliance by students:** guardrails in §5.7; the analytics compare practice accuracy with unassisted checks to spot a "crutch" pattern (PROGRESS_ANALYTICS §4).
- **SDK maturity:** keep the MCP layer behind an internal trait with conformance tests.

## 11. Sources

- MCP 2026-07-28 release: https://blog.modelcontextprotocol.io/posts/2026-07-28/ · changelog: https://modelcontextprotocol.io/specification/latest/changelog
- Rust SDK rmcp 3.0 (2026-07-28 support): https://github.com/modelcontextprotocol/rust-sdk/releases/tag/rmcp-v3.0.0
- Ollama vs llama.cpp capabilities (OpenAI- and Anthropic-compatible APIs, tools, structured outputs, vision): https://www.developersdigest.tech/local-models/runtimes/compare/ollama-vs-llama-cpp
- Local speech: https://lucaberton.com/blog/open-source-voice-ai-laptop-roundup/ · https://www.kunalganglani.com/blog/local-ai-voice-assistant-whisper-piper-ollama
- MagicSchool teacher tools: https://blog.tcea.org/magicschool/ · https://magicschool.ai/
- Homeschool Fox AI/voice logging: https://homeschoolfox.com/features
- Bastani et al., "Generative AI without guardrails can harm learning," PNAS 122(26), 2025: https://ideas.repec.org/a/nas/journl/v122y2025pe2422633122.html
- Kestin et al., "AI tutoring outperforms in-class active learning," Scientific Reports 15:17458, 2025: https://pmc.ncbi.nlm.nih.gov/articles/PMC12179260/
- Emirtekin, "Large Language Model-Powered Automated Assessment: A Systematic Review," Applied Sciences 15(10):5683, 2025: https://mdpi.com/2076-3417/15/10/5683
- Dunlosky et al., "Improving Students' Learning With Effective Learning Techniques," Psychological Science in the Public Interest 14(1), 2013: https://fds.duke.edu/db/aas/pn/faculty/emarsh/publications/252743
- Amended COPPA Rule, separate consent for third-party disclosures: https://www.lw.com/en/insights/2025/05/ftc-publishes-updates-to-coppa-rule
