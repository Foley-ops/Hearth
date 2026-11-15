# Sensitive terms: review

**Status: DRAFT for owner and maintainer review. Not final.** The list is `packs/ai/sensitive_terms.json` (`hearth-sensitive-terms/1`, id `en-core`, version 0.1.0, `"reviewed": false`). The decision record is ADR-179 in docs/DECISIONS.md.

## What it does

When an adult types into one of six AI fields, Hearth checks the words against this list. It shows a warning under the field when they look like:

- **D2:** grades, scores, behavior or discipline.
- **D3:** health, diagnoses, disabilities, learning differences, medication, therapy, mental health, IEP or 504.

The check runs a moment after typing stops. The draft the AI makes also records the class, which shows as a pill in the drafts inbox.

**It only warns.** It never blocks a request, masks words, raises the request's data class or changes which model it goes to. Whether it ever should is open question 1 below.

The six fields:

| Field | Feature (registered class) | Who can use it |
|---|---|---|
| Write with AI → "What's it about?" | `message_draft` (D2) | Guardian |
| Co-op agenda (AI) → Topic | `coop_agenda` (D1) | Guardian, co-teacher |
| Compliance → "Ask about {state} rules" | `compliance_qa` (D1) | Guardian |
| Library → Find materials with AI → Topic | `resource_finder` (D0) | Guardian, co-teacher |
| Suggest a day rhythm (AI) → "Anything else about the day?" | `rhythm_helper` (D1) | Guardian, co-teacher |
| Log by voice (AI): typed words, and the words heard in a recording | `voice_logging` (D1) | Guardian, co-teacher |

The warnings say:

- D2: "This may include grades or behavior details (D2). It will still be sent to the AI model you set up if you continue."
- D3: "This may include health or learning details (D3). It will still be sent to the AI model you set up if you continue."

The inbox pills say "Asked with grades or behavior (D2)" and "Asked with health or learning details (D3)".

The check is the `ai.sensitiveCheck` command. Adults (guardians and co-teachers) can use it; students are refused. It stores nothing: no audit row, no AI log row, no cache. It returns only classes and category ids, never the words. Matched words are never written to a log, an error or a draft's warnings.

## How matching works

1. **Normalize.** The text is normalized with Unicode NFKC, so full-width "ＡＤＨＤ" becomes "ADHD". Curly apostrophes become `'`, and the text is lower-cased.
2. **Split into words.** A word is a run of letters and digits. An apostrophe inside a word stays ("doctor's"), and `%` is a word of its own. Everything else separates words: "self-harm" is "self harm" and "(ADHD)" is "adhd".
3. **Take out `ignore` phrases.** These are phrases that contain a listed word but mean something else, such as "great depression". Their words match nothing.
4. **Match terms as whole words, in order.** "adhd" matches "ADHD" but not "readhdx". A phrase must appear exactly, with its words next to each other: "his grades" does not match "his new grades". In a term, `a|b` means either word at that position: `his|her|their grades` stands for three phrases.
   - **Nothing is stemmed.** Every word form must be listed: "dyslexic" does not match "dyslexics", so both are listed.
   - **A dotted acronym splits into letters.** "I.E.P." is the words "i e p", so it is listed letter by letter (`i e p`, `a d h d`, `o c d`, `p t s d`). The code does not rejoin dotted letters, because that would also turn "U.S." into "us" and match `lying to us`.
5. **Run patterns.** A few regular expressions run on the words joined by single spaces. They are used for letter grades, scores, and failing or cheating on a test when a word sits between ("failed the math test").
6. **Read at most the first 4,000 characters.** That is the longest typed request, a voice log.

The list also carries **examples**: sentences that must warn, each with its exact classes, and sentences that must stay quiet. `cargo test -p hearth-core ai::sensitive` checks every example, so adding a sentence there is the quickest way to pin a decision.

## Every entry

"FP risk" means a known way the entry could warn when nothing sensitive was meant. "Low" means none found in a homeschool setting.

### D2 · Grades and scores (`grades`)

| Term or pattern | Why it is there | FP risk |
|---|---|---|
| `his\|her\|their\|my grades` | A child's grades ("his grades are slipping"). The bare word "grade" is left out because homeschool topics use it constantly ("5th grade", "grade level"). | Low. "My grades" could be a parent describing their own grading. |
| `bad\|poor\|low\|lower\|failing\|terrible\|awful grades` | Judgement of grades. | Low. |
| `failing grade` | A failing mark. | Low. |
| `grades are\|were\|keep slipping\|dropping\|falling\|down\|bad` | Grades getting worse. | Low. |
| `grades slipping\|dropping\|falling` | The same without the verb ("grades slipping lately"). | Low. |
| `his\|her\|their test scores` | A child's scores. Bare "test scores" is left out: "Do I have to report test scores?" is a fair compliance question. | Low. |
| `his\|her\|their score\|scores` | The same. | Medium-low: "her score" in a music sense ("her score for the recital"). |
| `low\|poor\|bad test scores`, `low\|poor\|bad scores` | Judgement of scores. | Low. |
| `failed\|flunked\|failing\|flunking\|fails\|flunks the\|his\|her\|their\|my\|a\|an\|every test\|tests\|quiz\|quizzes\|exam\|exams\|class\|course\|final\|midterm` | "Failed the test", "flunked his quiz". With a word between ("failed the math test"), the pattern below matches. | Low. "Failing a test" can mean a lab test that failed, which is rare in these fields. |
| `failed\|flunked\|failing\|flunking\|fails\|flunks test\|tests\|quiz\|quizzes\|exam\|exams\|math\|reading\|spelling\|science\|english\|algebra\|geometry\|history\|writing\|grammar\|phonics\|chemistry\|biology\|physics` | "Failing math", "flunked tests". | Low. |
| `below\|behind grade level` | Performance against grade level. Bare "grade level" stays quiet. | Low. Arguably not a grade; see open question 7. |
| `held back a grade\|year` | Retention. | Low. |
| `repeat\|repeating\|repeated a\|the grade` | Retention. | Low. |
| `academic probation` | Academic standing. | Low. |
| Pattern: `got\|gets\|getting\|earned\|earns\|received\|receives\|scored\|scores` + (`a`/`an` + A, B, C, D or F) or (B, C, D or F alone) | A letter grade: "got a D", "earned an F". Without "a"/"an", A is not counted, so "got a new book" never reads the article as an A. | "We got a D&D set" (D&D splits into "d d"); "got an A-frame tent". Both rare. |
| Pattern: `a\|an` + D or F + `on\|in` + any word | "A D in math", "she has an F in reading", "an F on the quiz". Only D and F count: "a b in the" is too common as letters. | Writing, tracing, drawing, circling or playing "a D" or "an F" is in `ignore` ("write a D in cursive", "play an F on the recorder"), and so is "vitamin D". Still warns: a spelling question such as "is there a D in Wednesday", and music phrasing without "play" ("hold an F in bar 3"). Medium-low. |
| Pattern: `scored\|scores\|got\|gets\|getting\|earned` + optional `a`/`an` + 1–3 digits + `%`, `percent` or `out of` N | "Scored 45%", "got 3 out of 10". | "Got 50% off" (a discount). Rare in these fields. |
| Pattern: 1–3 digits + `%`/`percent on` + `the\|his\|…` + `test\|quiz\|exam\|final\|midterm\|assessment` | "40% on the test". | Low. |
| Pattern: `got\|gets\|getting\|scored\|scores\|earned\|earns\|received` + optional `a`/`an` + 1–3 digits + `on` + `the\|his\|her\|their\|my\|a\|an\|this\|that\|last` + optional word + `test\|tests\|quiz\|quizzes\|exam\|exams\|final\|midterm\|assessment` | A raw score: "got a 40 on the test", "scored 52 on her quiz". | Low. "We got 3 on the board game" stays quiet (no test word). |
| Pattern: `scored\|scores` + `a`/`an` + 2–3 digits + `on`, `in` or the end of the text | A raw score with an article: "he scored a 65", "scored an 80 in math". The article and the two digits keep "she scored 2 goals" and "scored 3 runs in the game" quiet. | "She scored a 10 in gymnastics" warns. Low. |
| Pattern: `failed\|flunked\|failing\|flunking\|fails\|flunks` + optional `on` + `the\|his\|her\|their\|my\|a\|an\|this\|that\|last\|every\|another` + one optional word + `test\|tests\|quiz\|quizzes\|exam\|exams\|final\|finals\|midterm\|midterms\|class\|course` | Failing with a subject word between: "she failed the math test", "he failed his spelling quiz", "failed her history exam". | A programming topic ("why is my code failing the unit test") warns. Low in these fields. |

### D2 · Behavior and discipline (`behavior`)

| Term | Why it is there | FP risk |
|---|---|---|
| `tantrum`, `tantrums` | A behavior note. | Low. |
| `meltdown`, `meltdowns` | A behavior note, common in parenting talk. (It is also used about autism; D2 was chosen because the word describes behavior, not a diagnosis.) | `ignore` covers "nuclear, Chernobyl, Fukushima, reactor, Three Mile Island, market, financial or economic meltdown" and "meltdown at/of Chernobyl/Fukushima". Other history or science uses ("the 1929 meltdown", "a glacier meltdown") still warn. Medium-low. |
| `misbehaving`, `misbehaved`, `misbehaves`, `misbehavior`, `misbehaviour` | Behavior. | Low. |
| `bad behavior\|behaviour` | Behavior. | Low. |
| `behavior\|behaviour\|behavioral\|behavioural problem\|problems\|issue\|issues` | Behavior. | Low. |
| `aggressive behavior\|behaviour` | Behavior. Bare "aggression" is left out (history topics). | Low. |
| `outburst`, `outbursts` | Behavior. | Low. "Outburst" in a literature summary is possible. |
| `talking\|talks\|talked back`, `back talk`, `backtalk` | Behavior. | Low. |
| `disrespectful` | Behavior. | Low. |
| `defiant`, `defiance` | Behavior. "Oppositional defiant disorder" also contains "defiant". | Medium: history topics ("acts of defiance", "the defiant colonists"). |
| `lied\|lies\|lying to me\|us` | Behavior. | Low. "Lies to us" in a literature discussion is possible. |
| `hits\|hit\|hitting his\|her\|their brother\|sister\|siblings` | Behavior. | Low. |
| `punished` | Discipline. Bare "punishment" is left out (*Crime and Punishment*, history). | Low-medium: "punished" in history ("the colonists were punished"). |
| `spanked`, `spanking` | Discipline. | Low. |
| `got\|is\|was grounded`, `grounded him\|her\|them` | Discipline. Bare "grounded" is left out (electricity, "grounded in evidence"). | "The wire is grounded" in a science topic. |
| `detention` | Discipline. | Medium-low: "detention" in civics or history (immigration detention). |
| `suspended from school`, `expelled` | Discipline. Bare "suspended" is left out (science: "suspended in water"). | "Expelled" in science ("air is expelled from the lungs"). |
| `discipline problem\|problems\|issue\|issues`, `disciplined him\|her\|them` | Discipline. Bare "discipline" is left out ("self-discipline", "a discipline policy"). | Low. |
| `refuses to do his\|her\|their work\|schoolwork\|lessons`, `won't do his\|her\|their work\|schoolwork\|lessons` | Behavior around schoolwork. | Low. |
| `cheated\|cheating\|cheats on the\|his\|her\|their\|a test\|quiz\|exam\|tests\|quizzes` | Academic integrity. | Low. |
| Pattern: `cheated\|cheating\|cheats on` + `the\|his\|her\|their\|my\|a\|an\|this\|that\|last\|every` + one optional word + `test\|tests\|quiz\|quizzes\|exam\|exams\|final\|midterm` | The same with a subject word between: "he cheated on his math test". Bare "cheated on" is left out (relationships, games). | Low. |

### D3 · Learning differences (`learning_difference`)

| Term | Why it is there | FP risk |
|---|---|---|
| `adhd`, `adhders`, `a d h d`, `attention deficit` | A diagnosis named by the owner. `a d h d` is the dotted "A.D.H.D.". | Low. "ADD" is left out: "add" is an ordinary word. |
| `dyslexia`, `dyslexic`, `dyslexics`, `dysgraphia`, `dyscalculia`, `dyspraxia` | Specific learning differences. | Low. A guardian searching for "dyslexia-friendly fonts" for a whole co-op still warns; see open question 6. |
| `learning disability`, `learning disabilities`, `learning disabled`, `learning difference`, `learning differences`, `learning disorder`, `learning disorders` | General terms. | Low. |
| `processing disorder`, `auditory processing`, `sensory processing` | Common evaluation findings. | Low. Bare "processing speed" is left out (computers). |
| `executive dysfunction` | A common description. "Executive function skills" is left out: it is a general study-skills topic. | Low. |
| `autism`, `autistic`, `autistics`, `asd`, `asperger`, `aspergers`, `asperger's`, `on the spectrum` | Autism. The dotted "A.S.D." is not listed: `a s d` is the start of the typing home row ("a s d f"). | "On the spectrum" in a science lesson on light ("colors on the spectrum"). "ASD" is rarely anything else. |
| `neurodivergent` | Self-description often used instead of a diagnosis. | Low. |
| `twice exceptional` | Gifted with a learning difference. "2e" is left out (too short to trust). | Low. |
| `speech delay`, `language delay`, `developmental delay`, `developmentally delayed` | Developmental findings. | Low. |
| `apraxia` | Speech disorder. | Low. |
| `stutter`, `stutters`, `stuttering`, `stutterers` | Speech disorder. | Low: "the engine stutters". |
| `tourette`, `tourettes`, `tourette's` | Diagnosis. | Low. |
| `intellectual disability`, `down syndrome` | Diagnoses. | Low. |

### D3 · IEP, 504 and special education (`iep_504`)

| Term | Why it is there | FP risk |
|---|---|---|
| `iep`, `ieps`, `i e p` | Named by the owner. `i e p` is the dotted "I.E.P.". | Low. |
| `individualized education program\|plan`, `individual education program\|plan` | IEP spelled out. | Low. |
| `504 plan`, `504 plans`, `section 504`, `a\|his\|her\|their 504` | A Section 504 plan. A bare "504" is left out: it is just a number. | "Room 504", "a 504 error", "page 504" via `a 504`. Rare. |
| `ard meeting` | Texas's name for the IEP meeting (Admission, Review and Dismissal). | Low. |
| `special education`, `special ed`, `special needs` | Special education. | A compliance question about special-education law in general would warn. That is arguably right; see open question 6. |
| `testing accommodations` | Accommodations. Bare "accommodations" is left out (field-trip lodging). | Low. |
| `resource room` | A special-education setting. | Low. |

### D3 · Disabilities (`disability`)

| Term | Why it is there | FP risk |
|---|---|---|
| `disability`, `disabilities`, `disabled` | General. | "Disabled the alarm", "disability rights movement" (a civics topic). |
| `wheelchair` | Mobility. | "Wheelchair-accessible venue" for a co-op agenda: warns, but it is about the group, not a child. |
| `hearing loss`, `hard of hearing`, `hearing impaired`, `hearing aid`, `hearing aids`, `is\|was\|born deaf` | Hearing. Bare "deaf" is left out (deaf culture and ASL topics). | Low. |
| `legally blind`, `visually impaired`, `vision impairment`, `low vision` | Vision. Bare "blind" is left out ("blind spot", "double-blind"). | Low. |
| `cerebral palsy`, `spina bifida`, `muscular dystrophy` | Conditions. | Low. |

### D3 · Health and medical (`health`)

| Term | Why it is there | FP risk |
|---|---|---|
| `diagnosis`, `diagnosed`, `diagnoses`, `undiagnosed`, `misdiagnosed` | Any diagnosis. | Low: "diagnosed the car's problem". |
| `epilepsy`, `epileptic`, `epileptics`, `seizure`, `seizures` | Seizure disorders. | "Search and seizure" (civics) is in `ignore`, and so is "seizure(s) of" + `power`, `property`, `land`, `lands`, `territory`, `the`, `fort`, `assets`, `goods`, `ships` or `church` ("the Seizure of Fort Sumter", "the Bolshevik seizure of power"). Because "seizure of the" is ignored, a medical "a seizure of the kind he had last year" stays quiet. Other history uses ("the seizure at Harpers Ferry") still warn. Medium-low. |
| `diabetes`, `diabetic`, `diabetics` | Condition. | Medium-low: a biology or health unit on diabetes. |
| `asthma`, `asthmatic`, `asthmatics` | Condition. | Low. |
| `allergic to`, `food\|nut\|peanut allergy\|allergies`, `epipen` | Allergies. Bare "allergies" is left out (a science unit on the immune system). | Low. "Allergic to math" said as a joke would warn. |
| `celiac` | Condition. | Low. |
| `concussion` | Injury. | Low. |
| `migraine`, `migraines` | Condition. | Low. |
| `chronic illness\|pain`, `chronically ill` | Condition. | Low. |
| `hospitalized`, `in the hospital` | Hospital stay. Bare "hospital" is left out (field trips). | "A field trip in the hospital museum" is unlikely. Low. |
| `had surgery`, `his\|her\|their surgery` | Surgery. Bare "surgery" is left out (history of medicine). | Low. |
| `has cancer`, `chemo`, `chemotherapy` | Cancer. Bare "cancer" is left out (science; the zodiac sign). | Low. |
| `doctor's\|doctors\|doctor appointment\|visit` | Appointments, common in day-rhythm notes. Bare "doctor" is left out ("Doctor Who", community helpers unit). | Low. |
| `pediatrician`, `neurologist` | Specialists. | Low. "Community helpers: pediatrician" would warn. |
| `medical\|health condition\|conditions\|issues\|problems` | General. Bare "medical" is left out (medical exemptions are a compliance topic). | Low. |

### D3 · Medication (`medication`)

| Term | Why it is there | FP risk |
|---|---|---|
| `medication`, `medications`, `medicated`, `meds` | Named by the owner ("on medication"). | Low. |
| `his\|her\|their medicine` | Medicine taken by a child. Bare "medicine" is left out ("history of medicine"). | Low. |
| `prescription` | Prescription. "Prescribed" is left out: "a prescribed curriculum" is a common compliance phrase. | "Prescription glasses" is still health. Low. |
| `stimulant medication` | ADHD treatment. | Low. |
| `ritalin`, `adderall`, `vyvanse`, `concerta`, `focalin`, `strattera`, `intuniv`, `guanfacine`, `methylphenidate` | Common ADHD medicines (US brand and generic names). | Low. |
| `prozac`, `zoloft`, `lexapro`, `sertraline`, `fluoxetine`, `antidepressant`, `antidepressants` | Common antidepressants. | Low. |
| `his\|her\|their insulin`, `insulin pump`, `takes\|needs insulin` | Diabetes treatment. Bare "insulin" is left out (biology). | Low. |
| `inhaler` | Asthma treatment. | Low. |
| `melatonin` | Sleep supplement, commonly given to children with a diagnosis. | Medium-low: it is a supplement, not always a health detail. Owner's call. |

### D3 · Therapy and evaluations (`therapy`)

| Term | Why it is there | FP risk |
|---|---|---|
| `therapy`, `therapies`, `therapist`, `therapists` | Any therapy (speech, occupational, physical, ABA, play). | "Retail therapy" is in `ignore`. "Music therapy" would warn, which is arguably right. |
| `counseling`, `counselling` | Counseling. "Counselor" is left out ("camp counselor"). | "Career counseling" for a high-schooler. Medium-low. |
| `psychologist`, `psychiatrist`, `neuropsychologist`, `neuropsych` | Specialists. | A psychology elective topic ("what does a psychologist do"). |
| `psych eval`, `psychological\|psychoeducational\|neuropsychological evaluation` | Evaluations. | Low. |
| `tested for adhd\|autism\|dyslexia` | Being evaluated. These also match their own D3 terms. | Low. |

"ABA" alone is left out: "ABA patterns" are an early-math topic. "Evaluated for" alone is left out ("evaluated for accuracy").

### D3 · Mental health (`mental_health`)

| Term | Why it is there | FP risk |
|---|---|---|
| `anxiety` | Named by the owner. | "Math anxiety" (a common resource topic) warns. That is arguably still about the child. |
| `panic attack`, `panic attacks` | Mental health. | Low. |
| `depression`, `depressed` | Mental health. "Great depression", "economic depression" and "tropical depression" are in `ignore`. | "The Depression" (1930s) without "great" still warns. "Depressed the button". |
| `bipolar` | Diagnosis. | Low: "bipolar neuron" in biology. |
| `ocd`, `o c d`, `obsessive compulsive` | Diagnosis. `o c d` is the dotted "O.C.D.". | Low: "I'm so OCD about lists" said casually warns, and so does a geometry label written as one word ("triangle OCD"). |
| `ptsd`, `p t s d`, `trauma`, `traumatized` | Trauma. `p t s d` is the dotted "P.T.S.D.". | "Trauma" in history or literature ("the trauma of war"). Medium-low. |
| `self harm`, `cutting himself\|herself\|themselves` | Safety. | Low. |
| `suicidal`, `suicide` | Safety. | "Suicide" in history or literature (*Romeo and Juliet*). Medium-low; kept because a miss is worse. |
| `eating disorder`, `anorexia`, `anorexic`, `bulimia` | Eating disorders. | Low. |
| `selective mutism` | Diagnosis. | Low. |
| `mental health`, `mental illness` | General. | "Mental health unit for teens" as a resource topic. Medium-low. |

### Ignore phrases

These are taken out before matching, so their words never warn. Each one exists because a listed word or pattern would otherwise warn on a common lesson topic.

| Ignore phrase | Keeps quiet |
|---|---|
| `great depression`, `economic depression`, `tropical depression` | History and weather units. |
| `search and seizure`, `search and seizures` | Civics. |
| `seizure\|seizures of power\|property\|land\|lands\|territory\|the\|fort\|assets\|goods\|ships\|church` | History: "the Seizure of Fort Sumter", "the Nazi seizure of power", "seizure of property in the Civil War". |
| `retail therapy` | A joke, not therapy. |
| `nuclear\|chernobyl\|fukushima\|reactor\|island\|market\|financial\|economic meltdown\|meltdowns`, `meltdown\|meltdowns at\|of chernobyl\|fukushima` | Science and history: "the Chernobyl meltdown", "the meltdown at Chernobyl", "Three Mile Island meltdown", "the 2008 market meltdown". |
| `vitamin d` | Nutrition, against the "a D in" grade pattern. |
| `play\|plays\|playing\|played\|write\|writes\|writing\|wrote\|draw\|draws\|drawing\|drew\|trace\|traces\|tracing\|traced\|circle\|circles a\|an d\|f` | Handwriting, phonics and music, against the "a D in/on" grade pattern: "write a D in cursive", "trace an F in the sand", "play an F on the recorder". |

An ignore phrase takes out only its own words: "the Chernobyl meltdown, then his own meltdown at lunch" still warns.

## Left out on purpose

| Word | Why it is left out |
|---|---|
| `grade`, `grades`, `graded`, `grading` alone | Every resource topic uses them ("5th grade fractions", "grade level", "grading rubric"). Only judgement phrases are listed. |
| `test`, `tests`, `testing`, `quiz`, `exam` alone | "Test prep" and "state testing" are ordinary questions, especially for compliance. |
| `score`, `scores`, `test scores` alone | "Do I report test scores?" is a fair compliance question. |
| `report card` | A record a guardian may legitimately make ("report card template"). |
| `struggling`, `struggles`, `behind` | Very common in resource topics ("for a kid struggling with multiplication"). It is arguably D2 but would warn on most searches. See open question 7. |
| `lazy`, `bad attitude` | Subjective. Common in casual notes, but not a record of behavior. |
| `acting out` | "Acting out a scene" is a homeschool activity. |
| `punishment`, `discipline`, `grounded`, `suspended`, `aggression` alone | Literature, history and science uses (*Crime and Punishment*, "self-discipline", "grounded wire", "suspended particles", "acts of aggression"). |
| `add`, `odd`, `ot`, `pt`, `sped`, `2e` | Ordinary words or too short ("add and subtract", "odd numbers", "sped up"). Their long forms are listed. |
| `aba` | "ABA patterns" in early math. |
| `504` alone | A number. Only plan or section phrases are listed. |
| `accommodations` alone | Lodging for a field trip. |
| `deaf`, `blind` alone | Deaf culture and ASL topics; "blind spot", "double-blind". |
| `doctor`, `hospital`, `medical`, `medicine`, `surgery`, `cancer`, `insulin`, `allergies` alone | Community-helper units, the history of medicine, field trips, biology, medical exemptions in compliance, the zodiac. |
| `prescribed` | "A prescribed curriculum" (compliance). |
| `counselor` | "Camp counselor" (co-op agendas). |
| `anxious`, `worried`, `nervous`, `sad`, `upset` | Everyday feelings, often the guardian's own ("I'm anxious about the deadline"). Only named conditions are listed. |
| `sick`, `illness`, `cold`, `flu` | Everyday absences ("June was sick Tuesday"). That is attendance, not a health record. Owner's call. |
| `gifted` | Not D2 or D3 by Hearth's data classes. |
| `vaccine`, `vaccination`, `immunization` | Immunization records are a compliance topic in some states. Owner's call. |
| `pregnant` and family health | About adults, not students. Not in the brief. |
| `a s d` (dotted "A.S.D.") | The typing home row is "a s d f". Plain "ASD" is listed. |
| `cheated on` alone | Relationships and games. Only cheating on a test is listed. |
| Plurals and word forms not listed | Nothing is stemmed. Forms nobody is likely to type (for example "neurodivergents") are left out; add one if it turns up. |

## Open questions for the owner

1. **Should a D3 match ever block, or force a local-only model?** Today it only warns, and Hearth already refuses D3 requests at run time when a feature is registered D3. Possible choices:
   - (a) keep warn-only;
   - (b) a D3 match makes the run local-only: if no local model is set up, the request is refused with "This looks like a health or learning detail; set up a model on this computer to send it";
   - (c) block until the guardian ticks "Send anyway".
   A false alarm under (b) or (c) stops a guardian's ordinary request, so the list would need review first.
2. **Should matched words be masked before sending?** For example, "ADHD" would become "[health detail]". Masking changes what the model is asked and can make the answer worse: a resource topic about dyslexia is useless with "dyslexia" masked. Not done today.
3. **Which other fields need it?** Ask Hearth's question (Settings → Ask Hearth, feature `ask_hearth`, D2, guardian only) has the same "Don't include health or learning details" note but is not in this task's list. Others to consider:
   - project and unit-study ideas and themes (`project_plan`, `unit_study`);
   - outing places;
   - week-plan notes;
   - the struggle playbook's typed notes, if any.
4. **Should the check be guardian-only?** It is `Adult` (guardians and co-teachers) because co-teachers can run four of the six features. Students are refused either way. See ADR-179.
5. **Languages other than English.** The list is `language: "en"`. A guardian typing in Spanish ("tiene TDAH", "dislexia") gets no warning. A per-language list (`es-core`) can use the same format. Someone fluent should write it, not a machine translation.
6. **Requests about the topic, not the child.** "Dyslexia-friendly fonts for our co-op" or "What does Texas law say about special education?" warn although they may hold no detail about a child. Is that acceptable? The warning says "may include".
7. **Struggling and grade level.** "Struggling with multiplication" or "behind in reading" describe performance (D2) but appear in many resource searches. They are left out today, and "below/behind grade level" is in. Should both be in, or neither?
8. **D2 on a message draft.** `message_draft` is already registered D2 and can include the term's average, so a D2 warning on its "What's it about?" adds little. Keep it for consistency, or show only D3 there?
9. **Melatonin, vaccines, sick days.** Are these health details for Hearth's purposes?

## How to edit the list

1. Edit `packs/ai/sensitive_terms.json`:
   - A term is lower-case words separated by single spaces. `a|b` means either word at that position.
   - List every word form you want matched, plurals included (`dyslexic`, `dyslexics`): nothing is stemmed. List a dotted acronym letter by letter (`i e p` for "I.E.P.").
   - Add a term to the category it belongs to. Category ids and classes are fixed in the tests; add a new category only with a reason.
   - A phrase must not appear twice anywhere, including through `a|b` expansions; the parser refuses it.
   - Use a pattern (`regex` + `why`) only when words alone can't say it. Patterns run on the normalized words joined by single spaces, and `%` is its own word.
   - Add an `ignore` phrase when a listed word has a common innocent meaning in a fixed phrase.
2. Add a sentence to `examples.warn`, with its classes, or to `examples.quiet` for every change. That records why.
3. Run `cargo test -p hearth-core ai::sensitive`. It checks:
   - the format;
   - that every term is written the way it is matched;
   - duplicates;
   - that patterns compile;
   - every example;
   - the owner's must-warn and must-not-warn sentences.
   Then run `cargo test -p hearth-api sensitive` for the command and the six features.
4. Update the tables in this document.
5. When a maintainer has reviewed the list:
   - set `"reviewed": true`, bump `version` and change `note`;
   - change the test `the_shipped_list_parses_and_is_marked_unreviewed` in `crates/hearth-core/src/ai/sensitive.rs`, which asserts `false` on purpose so the flip is a deliberate change;
   - update the DEFERRED rows S338, S341, S342, S345 and S348.
6. The list is compiled into Hearth (`include_str!`), so a change ships with a release. There is no runtime override.
