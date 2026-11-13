# IDEA ADDENDUM 1 — plugins, AI, progress charts

**Owner:** Nicholas Foley
**Captured:** November 12, 2026
**Applies:** after the original build plan (S001–S232) is complete and v0.5.0 is tagged.

This file extends `docs/IDEA.md`; it does not replace it. Everything in IDEA.md still holds. Where this file adds a rule, the rule applies from step S233 on. If anything in the addendum documents conflicts with IDEA.md or this file, these two files win.

## 1. His words

These are his messages, unedited. Spelling is his.

On plugins, after asking whether the plug-in API was documented:

> Yes, but it will be given to the agent after it finishes its current tasks. Meaning it'll finish everything in the original MD before it even starts this new API stuff

On AI:

> I would also like to set up an MCP server as well, so we can have ai up in here if we want to, like if someone wants to use local AI or cloud Ai both should be supported.
>
> I want you to research how we could do this efficiently, and what exactly it would be used for.  Ideas: Grading, Syllabus, Emails/document drafts, assignment creation, project planning and creation, tracking student progress, ideas if students are struggling, etc etc.  I want more things than what I listed, which is why you're going to research this for me.

On progress charts:

> I think for traking student progress, Graphs and figures could be important for the parents (maybe the student too idk), this way trends are seen early, stuff like how long X book takes to read, how long it takes a kid to get through a section of a textbook, grades fluctuating on assignments/projects/tests.

## 2. New requirements

| # | Requirement | Spec |
|---|---|---|
| R22 | The plug-in API is fully documented and the build conforms to it. Work on it starts only after the original plan is finished. | `PLUGIN_API.md` |
| R23 | Hearth runs an MCP server so AI tools can work with Hearth's data. | `AI_INTEGRATION.md` §3 |
| R24 | Both local AI and cloud AI are supported, chosen by the household. | `AI_INTEGRATION.md` §4 |
| R25 | AI helps with grading, syllabi, emails and document drafts, assignment creation, project planning and creation, tracking progress, ideas when a student is struggling, and the further uses found by research. | `AI_INTEGRATION.md` §5 |
| R26 | Graphs and figures show progress trends early: how long each book takes, how long each textbook section takes, how grades move across assignments, projects and tests. | `PROGRESS_ANALYTICS.md` |
| R27 | A gentler progress view for the student, controlled by the parent. | `PROGRESS_ANALYTICS.md` §6 |

## 3. New non-negotiables

11. **AI is optional.** Every AI feature is off until a guardian turns it on. Hearth works fully without any AI.
12. **The parent decides.** AI drafts; the guardian approves. AI never finalizes a grade, sends a message, changes the schedule or edits a child's work on its own.
13. **Local first for AI too.** A local model is the default when one is configured. Student work goes to a cloud model only for features where the guardian has explicitly allowed it.
14. **Children use AI only with guardrails.** Student-facing AI is off per student by default, gives hints rather than answers, and keeps transcripts the guardian can read. Students never get MCP access.
15. **Numbers come from code, not from a model.** Every chart, trend and flag is computed deterministically from Hearth's data. AI may explain a number; it never produces one.

## 4. Drift checklist additions (questions 11–15)

Answer these together with IDEA.md questions 1–10 at every phase gate from S233 on. Every answer must be yes.

11. Does every feature still work with all AI turned off?
12. Does every AI output go through a guardian approval step before it changes anything?
13. Is student data sent to a cloud model only where the guardian enabled cloud for that feature, and is that visible in the AI log?
14. Is every chart, trend and flag computed in code, reproducible from the stored data, and shown with its evidence?
15. Do plug-ins reach Hearth only through the documented API and the capabilities the guardian approved?
