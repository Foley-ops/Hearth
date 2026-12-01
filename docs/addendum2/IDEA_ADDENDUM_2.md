# IDEA ADDENDUM 2 — subject balance, the high-school record, college targets

**Owner:** Nicholas Foley
**Captured:** December 1, 2026
**Applies:** after Addendum 1 (S233–S362) is complete and v0.8.0 is tagged. Steps start at S363.

This file extends `docs/IDEA.md` and `docs/addendum/IDEA_ADDENDUM.md`; it does not replace them. Everything in them still holds. Where this file adds a rule, the rule applies from step S363 on. If anything in the Addendum 2 documents conflicts with IDEA.md, IDEA_ADDENDUM.md or this file, these three files win.

## 1. His words

These are his messages, unedited. Spelling is his.

Relaying a homeschooled friend who had looked only at screenshots:

> I spoke with a fellow grad student today, I asked him about hearth.  He was homeschooled so I asked him to take a look at hearth, so he could tell me where things should be changed/added etc.  He has not taken a deep dive into the project yet to be clear, only looked at screenshots.
>
> He told me there are a few things to consider when homeschooling
> - course requirements for college, he told me a story of how his parents focused mostly on citizenship, social studies, stuff like this, and that caused him to struggle with math when he got to college.
>
> - he noted that many universities put out homeschool requirements, eg "you need to be at x level" or "you need to have taken x courses" to get your application in for colleges, and they vary.  This may be a good feature to add.

The plan put to him, in short: (1) **subject balance**, a card per child showing coursework by area across the school year, facts only, no nagging; (2) a **high-school record**, with credits by area, course level, where each course was taken, a course description and a GPA the family types in; (3) **college targets**, where the family enters a target school's published requirements and sees what is met and what is short. Hearth ships no college's requirements of its own, and NCAA athletic eligibility is left out.

His answer:

> For your plan, go for it and build it.  Good ideas, NO DRIFTING!
>
> Also, for the historicals (the course credits and what not for past done classes) we should make sure you can add in the syllabus, and whatnot.
>
> I think its a great idea to basically help the users find the college requirements themselves, this way they can find it, and add it into their program.  Maybe you can add a special tag so its easier to discern college required classes.
>
> Also, for the profiles for the kids, could be fun to allow them to put what xollege they want to goto in themselves, or what they wanna do after school (pre college school).  Idk, just spit balling

## 2. New requirements

| # | Requirement | Spec |
|---|---|---|
| R28 | **Subject balance.** For each child and school year, the guardian sees how coursework splits across subject areas (English, math, science, social studies, world language, arts, and the rest), so a thin core subject such as math shows early. | `COLLEGE_PREP.md` §2 |
| R29 | **The high-school record.** Courses carry credits by area, a course level and where they were taken. Past courses, entered after the fact, are first-class: each course can hold its syllabus, a course description, the materials used and attached files. | `COLLEGE_PREP.md` §3 |
| R30 | **College targets the family finds.** Hearth helps the guardian find a college's published requirements (where to look and what to copy) and enter them with their source and the date checked. Hearth then shows, per child, what the record meets and what is still short. | `COLLEGE_PREP.md` §4 |
| R31 | **A college-prep tag.** A course can be tagged as college prep, and as counting toward a target's requirement, so those classes are easy to tell apart wherever courses are listed. | `COLLEGE_PREP.md` §4 |
| R32 | **A child's own goals.** In their own profile a student can write which college they hope to attend or what they want to do after school. The guardian can read it. | `COLLEGE_PREP.md` §5 |
| R33 | **Application documents.** The transcript shows areas, levels and credits, and the course descriptions and syllabi export with it, in open formats. | `COLLEGE_PREP.md` §3 |

## 3. New non-negotiables

16. **Hearth publishes no college's requirements.** Every requirement a household sees was entered by that household and carries its source and the date it was checked. Hearth's help is about where to look, never about what a college requires.
17. **Inform, don't prescribe.** Subject balance states facts. No default targets, no alarms without a target the guardian set, no comparison with siblings or norms. College is one path among others; a trade, the military, work or anything else is an equally valid answer to "after school".
18. **Credits and grades are the guardian's.** Hearth totals what the guardian entered. It never awards credits, converts hours into credits, or decides a course's level or GPA.

## 4. Drift checklist additions (questions 16–18)

Answer these together with IDEA.md questions 1–10 and IDEA_ADDENDUM.md questions 11–15 at every phase gate from S363 on. Every answer must be yes.

16. Is every college requirement shown one the household entered, with its source and date, and does Hearth ship none of its own?
17. Does subject balance inform without prescribing: no default targets, no sibling or norm comparison, and no assumption that every child goes to college?
18. Are credits, levels and GPA only ever the guardian's entries, with Hearth totalling and never awarding?
