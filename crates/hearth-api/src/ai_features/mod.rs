//! Hearth's guardian AI features (AI_INTEGRATION §5, Phase 24): one framework, one file per
//! feature. A feature says what it may send (its `FeatureSpec`), reads the few records its prompt
//! needs ([`AiFeature::context`]), and turns the model's checked answer into drafts
//! ([`AiFeature::drafts`]). Nothing here writes a record: every answer waits in the guardian's
//! drafts inbox until a guardian accepts it through the normal command (ADR-114).
//!
//! The one way to run a feature is `ai.run {feature, input}` (`run::start`); `ai.features` tells the
//! UI which ones this person may run right now. Scheduled features (the weekly digest) run from the
//! hourly background loop (`overnight::tick`).
//!
//! **Rules for a context builder** (checked by `context_builders_never_read_forbidden_sources`):
//! 1. Read only through hearth-core functions scoped to the actor or its household; no SQL and no
//!    registry round trip.
//! 2. Pick fields from an allow-list: a first name (the gateway masks it), grade label, age,
//!    titles and structure. Never a birthdate, never an id (use [`Refs`]).
//! 3. Never read sensitive notes, comments, the guardian's answer key, or any book text.
//! 4. Numbers that count (metrics, flags, minutes, grades) come from code and go in as evidence, in
//!    the form prose will cite them (a percent as `33`, not `0.333`).
//! 5. Student work goes into the template only through `{{field|data}}`.
//! 6. Raise `class` when the content needs it; it never goes below the feature's.
//! 7. Read as `ctx.actor()`: a co-teacher gets the core's own refusals. Only `overnight::tick`
//!    acts as a (system) guardian.
//!
//! **Ref letters** (one per record kind, used everywhere; feature-local kinds use two letters):
//!
//! | Letter | Record | Letter | Record |
//! |---|---|---|---|
//! | `s` | student | `g` | block category |
//! | `c` | course | `p` | portfolio item |
//! | `u` | unit | `e` | transcript entry |
//! | `n` | structure node | `q` | compliance requirement |
//! | `a` | assignment | `j` | jurisdiction pack |
//! | `b` | schedule block | `m` | library resource |
//! | `f` | flag | `y` | research study |
//! | `t` | term | `o` | schedule occurrence |
//! | `l` | lesson | `d` | school day |
//! | `x` | textbook | `w` | week |
//! | `k` | book | | |
//! | `r` | reading entry | | |

use std::collections::BTreeMap;

use async_trait::async_trait;
use hearth_core::ai::features::{Audience, FeatureSpec};
use hearth_core::ai::speech::{Heard, Pcm16k, SttOptions};
use hearth_core::ai::types::Part;
use hearth_core::ai::{Cap, DataClass, Tier};
use hearth_core::auth::Actor;
use hearth_core::{CoreError, CoreResult};
use serde_json::Value;

use crate::Ctx;
use crate::commands::proposals::Proposal;

pub mod ask_hearth;
pub mod audio;
pub mod catch_up_plan;
pub mod chapter_prompts;
pub mod common;
pub mod compliance_guard;
pub mod compliance_letter;
pub mod compliance_qa;
pub mod coop_agenda;
pub mod course_descriptions;
pub mod evals;
pub mod evidence;
pub mod flag_explainer;
pub mod handwriting;
pub mod images;
pub mod mastery_review;
pub mod materials;
pub mod message_draft;
pub mod misconceptions;
pub mod narration_transcription;
pub mod outing_plan;
pub mod overnight;
pub mod photo_answers;
pub mod placement_explainer;
pub mod plan;
pub mod portfolio_narrative;
pub mod practice_set;
pub mod project_plan;
pub mod records;
pub mod report_comments;
pub mod research_explainer;
pub mod resource_finder;
pub mod rhythm_helper;
pub mod rubric;
pub mod run;
pub mod spaced_review;
pub mod spacing;
pub mod spoken;
pub mod struggle_playbook;
pub mod syllabus;
pub mod text_transform;
pub mod toc_to_structure;
pub mod tools;
pub mod unit_study;
pub mod vocabulary;
pub mod voice_logging;
pub mod week_plan;
pub mod weekly_digest;
pub mod word_problems;
pub mod worksheet;
pub mod writing_feedback;

#[cfg(test)]
mod dummy;
#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;

/// One guardian AI feature (AI_INTEGRATION §5): what it may send, how it reads the household's
/// records, and how its checked answer becomes drafts. Nothing here writes a record: the drafts
/// wait in the inbox until a guardian accepts them (`draft.accept`, through the normal command).
#[async_trait]
pub trait AiFeature: Send + Sync + 'static {
    /// Its row in `hearth_core::ai::features::FEATURES` (the one source of key, class, tier,
    /// needs, audience, cacheable).
    fn spec(&self) -> &'static FeatureSpec;

    fn key(&self) -> &'static str {
        self.spec().key
    }
    fn class(&self) -> DataClass {
        self.spec().class
    }
    fn tier(&self) -> Tier {
        self.spec().tier
    }
    fn caps(&self) -> &'static [Cap] {
        self.spec().needs
    }
    /// Its prompt template, `packs/ai/prompts/<template>.md`: the feature's key.
    fn template(&self) -> &'static str {
        self.spec().key
    }

    /// The minimal records the prompt needs, read as `ctx.actor()` (a guardian, or a co-teacher
    /// for adult features; the framework has already checked the audience). `input` is the UI's
    /// request (ids and options), parsed by the feature into its own
    /// `#[serde(rename_all = "camelCase", deny_unknown_fields)]` request type.
    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context>;

    /// The model's checked answer (names restored) → one or more drafts. Every id comes from
    /// `context.refs`; numbers and dates that matter come from `context.keep` or code, never the
    /// answer.
    async fn drafts(&self, ctx: &Ctx, context: &Context, output: &Value) -> CoreResult<Vec<Proposal>>;

    /// A `fallback: text` feature's plain answer, checked before it becomes the one plain document
    /// (it never reaches [`AiFeature::drafts`]). An `Invalid` refuses it as a mapper's refusal
    /// would: nothing is stored and the cached answer is forgotten. S331 uses it so a plain answer
    /// can't keep a pasted passage word for word.
    fn check_plain_text(&self, _context: &Context, _text: &str) -> CoreResult<()> {
        Ok(())
    }

    /// Numbers in this feature's prose must come from what it was given (progress features,
    /// report comments). When true, a number in the answer that isn't in the prompt (or in
    /// `keep.evidence`) adds the warning `number_not_in_evidence` to the drafts (shown in the
    /// inbox; it never blocks). A draft whose mapper replaced the model's words with code's text
    /// sets `meta.answerDropped = true` and gets neither this warning nor `placeholder_name`.
    fn numbers_from_evidence(&self) -> bool {
        false
    }

    /// The prompt keys that hold the asker's own words (a typed topic, question or note, or the
    /// words heard in a recording, put there by [`AiFeature::heard`]). Each is checked against the
    /// sensitive-terms list (ADR-179) once the answer is in: a match adds `sensitive_d2` /
    /// `sensitive_d3` to the drafts' `meta.warnings`. Warn-only: the request was sent unchanged.
    fn typed_fields(&self) -> &'static [&'static str] {
        &[]
    }

    /// The read tools the model may call before it answers (Ask Hearth, S340): names from
    /// `tools::specs`. Each call runs in-process as `ctx.actor()`, with refs in and refs out
    /// (`tools::run`), and each turn is its own logged gateway call. Empty for every other feature.
    fn tools(&self) -> &'static [&'static str] {
        &[]
    }

    /// Speech features (S348, ADR-148): the request may carry a recording (16 kHz WAV, checked by
    /// [`audio::from_base64`]), which the gateway's speech-to-text turns into text on this machine,
    /// inside the run, before any model is asked. `context()` puts it in [`Context::audio`]. Every
    /// feature that listens is in `features::LISTENS`.
    fn listens(&self) -> bool {
        false
    }

    /// The words heard → the prompt (a feature that asks a model) or `keep` (one that doesn't).
    /// An `Err` ends the run with that error; nothing is stored.
    fn heard(&self, _c: &mut Context, _h: &Heard) -> CoreResult<()> {
        Ok(())
    }

    /// False when the answer is the speech engine's alone (narration transcription,
    /// `features::ENGINE_ONLY`): no template ships, no chat model is called, and `drafts()` gets
    /// `{"text": <the words heard>}`.
    fn asks_model(&self) -> bool {
        true
    }

    /// Runs on its own (the S317 digest, the term comments), and the requests for one run. `due`
    /// is the household-local date the run is due (and, for a term schedule, the term), so a run
    /// never depends on the wall clock.
    fn schedule(&self) -> Option<Schedule> {
        None
    }
    async fn scheduled_inputs(&self, _ctx: &Ctx, _due: &Due) -> CoreResult<Vec<Value>> {
        Ok(vec![])
    }
}

/// What a context builder hands the framework. Build it with [`Context::new`].
#[derive(Debug, Clone)]
pub struct Context {
    /// The template's input (the gateway checks it against the input schema before rendering).
    pub prompt: Value,
    /// The class of what `prompt` carries. The gateway raises it to the feature's class and never
    /// lowers it. Never D3: the framework refuses it.
    pub class: DataClass,
    /// The students whose data is in `prompt`: for policy (a student's own work); not stored.
    pub subjects: Vec<String>,
    /// Short references the model sees ("s1", "u2") → the real ids.
    pub refs: Refs,
    /// Code-computed values a mapper copies into drafts (dates, metrics, flag ids). Never sent.
    /// `keep.evidence` (an array) adds numbers the answer may cite; `keep.documentExtra` (an
    /// object) adds fields to the plain-text fallback document.
    pub keep: Value,
    /// Photos sent with the prompt, before its text (`Part::Image`, checked by [`images`]); only
    /// for features that need `Cap::Images`. Sent once: the context kept for `drafts()` drops them.
    pub images: Vec<Part>,
    /// A recording to transcribe first, on this machine (speech features, S348). Taken out like
    /// `images`: the context kept for `drafts()` never holds it, and it is never stored.
    pub audio: Option<SpeechAudio>,
}

/// A checked recording and how to hear it (the vocabulary stays on this machine).
#[derive(Debug, Clone)]
pub struct SpeechAudio {
    pub pcm: Pcm16k,
    pub options: SttOptions,
}

impl Context {
    pub fn new(prompt: Value, class: DataClass, subjects: Vec<String>, refs: Refs) -> Context {
        Context { prompt, class, subjects, refs, keep: Value::Null, images: vec![], audio: None }
    }

    pub fn with_images(mut self, images: Vec<Part>) -> Context {
        self.images = images;
        self
    }

    pub fn with_keep(mut self, keep: Value) -> Context {
        self.keep = keep;
        self
    }

    pub fn with_audio(mut self, audio: SpeechAudio) -> Context {
        self.audio = Some(audio);
        self
    }
}

/// When a feature runs on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Schedule {
    /// Once a week, at the first hourly tick at or after `weekday` `from_hour`:00, household time.
    Weekly { weekday: chrono::Weekday, from_hour: u32 },
    /// Once per term (the household's own term dates), at the first hourly tick at or after
    /// `from_hour`:00 household time on the last `weekday` before the term's last week (the
    /// Monday-to-Sunday week holding its last school day), catching up at any tick until that last
    /// week ends. It waits, without a log row, while no model may take the feature's data
    /// (ADR-173). A term with no school day, or wholly inside its last week, has no run
    /// (`overnight::term_window`).
    BeforeTermsLastWeek { weekday: chrono::Weekday, from_hour: u32 },
}

/// One scheduled run: the household-local date it is due, and for a term schedule the term.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Due {
    pub date: chrono::NaiveDate,
    pub term_id: Option<String>,
}

/// The model never sees or produces ids: each record it is given gets a short ref ("u1"), and a
/// ref it writes back is turned into an id only if Hearth gave it, for that kind of record.
#[derive(Debug, Default, Clone)]
pub struct Refs {
    by_ref: BTreeMap<String, (&'static str, String)>,
    by_id: BTreeMap<(&'static str, String), String>,
    next: BTreeMap<&'static str, usize>,
    /// Display titles kept with refs, to show a citation (never sent).
    titles: BTreeMap<String, String>,
}

impl Refs {
    /// `kind` is a ref letter from the table in this module's docs. The same id always gets the
    /// same ref; each kind counts from 1.
    pub fn add(&mut self, kind: &'static str, id: &str) -> String {
        if let Some(r) = self.by_id.get(&(kind, id.to_string())) {
            return r.clone();
        }
        let n = self.next.entry(kind).or_insert(0);
        *n += 1;
        let r = format!("{kind}{n}");
        self.by_ref.insert(r.clone(), (kind, id.to_string()));
        self.by_id.insert((kind, id.to_string()), r.clone());
        r
    }

    /// The id behind a ref the model wrote, if it is one of this kind that Hearth gave it.
    pub fn id(&self, kind: &'static str, r: &str, field: &str) -> CoreResult<&str> {
        match self.by_ref.get(r.trim()) {
            Some((k, id)) if *k == kind => Ok(id),
            _ => Err(CoreError::invalid(field, "That isn't one of the records Hearth gave the AI")),
        }
    }

    /// The kind and id behind any ref Hearth handed out (a citation may name a ref of any kind).
    pub fn get(&self, r: &str) -> Option<(&'static str, &str)> {
        self.by_ref.get(r.trim()).map(|(k, id)| (*k, id.as_str()))
    }

    /// The ref already handed out for this id, whatever its kind.
    pub fn ref_of(&self, id: &str) -> Option<&str> {
        self.by_id.iter().find(|((_, i), _)| i == id).map(|(_, r)| r.as_str())
    }

    /// Keep a display title with a ref (never sent; shown with a citation).
    pub fn set_title(&mut self, r: &str, title: &str) {
        let t = title.trim();
        if self.by_ref.contains_key(r) && !t.is_empty() {
            self.titles.insert(r.to_string(), t.to_string());
        }
    }

    pub fn title(&self, r: &str) -> Option<&str> {
        self.titles.get(r.trim()).map(String::as_str)
    }
}

/// A ref letter's record name ("a" → "assignment"), from [`REF_KINDS`].
pub fn kind_name(kind: &str) -> &'static str {
    REF_KINDS.iter().find(|(l, _)| *l == kind).map(|(_, n)| *n).unwrap_or("record")
}

/// The record ref letters (the table above), for `ref_kinds_are_distinct` and S340's id masking.
pub const REF_KINDS: &[(&str, &str)] = &[
    ("s", "student"),
    ("c", "course"),
    ("u", "unit"),
    ("n", "structure node"),
    ("a", "assignment"),
    ("b", "schedule block"),
    ("f", "flag"),
    ("t", "term"),
    ("l", "lesson"),
    ("x", "textbook"),
    ("k", "book"),
    ("r", "reading entry"),
    ("g", "block category"),
    ("p", "portfolio item"),
    ("e", "transcript entry"),
    ("q", "compliance requirement"),
    ("j", "jurisdiction pack"),
    ("m", "library resource"),
    ("y", "research study"),
    ("o", "schedule occurrence"),
    ("d", "school day"),
    ("w", "week"),
];

/// The only features whose template may fall back to plain text (`fallback: text`): they write
/// only documents or messages, so a plain answer is still a usable draft. Adding one needs an ADR.
pub const TEXT_FALLBACK: &[&str] = &["weekly_digest", "flag_explainer", "leveled_text", "handwriting", "message_draft"];

/// Every feature Hearth ships, one line per Phase 24 step.
pub static CATALOG: &[&'static dyn AiFeature] = &[
    &weekly_digest::WeeklyDigest,                     // S317
    &flag_explainer::FlagExplainer,                   // S318
    &struggle_playbook::StrugglePlaybook,             // S319
    &mastery_review::MasteryReview,                   // S320
    &placement_explainer::PlacementExplainer,         // S345 (drift: AI_INTEGRATION §5.4)
    &syllabus::Syllabus,                              // S321
    &week_plan::WeekPlan,                             // S322
    &catch_up_plan::CatchUpPlan,                      // S323
    &project_plan::ProjectPlan,                       // S324
    &unit_study::UnitStudy,                           // S325
    &outing_plan::OutingPlan,                         // S326
    &rhythm_helper::RhythmHelper,                     // S345 (drift: AI_INTEGRATION §5.1)
    &practice_set::PracticeSet,                       // S327
    &spaced_review::SpacedReview,                     // S328
    &chapter_prompts::ComprehensionQuestions,         // S329
    &chapter_prompts::NarrationPrompts,               // S329
    &rubric::Rubric,                                  // S330
    &text_transform::LeveledText,                     // S331
    &text_transform::DecodableText,                   // S331
    &vocabulary::Vocabulary,                          // S332
    &word_problems::WordProblems,                     // S333
    &worksheet::Worksheet,                            // S333
    &writing_feedback::WritingFeedback,               // S334
    &photo_answers::PhotoAnswers,                     // S335
    &handwriting::Handwriting,                        // S336
    &misconceptions::Misconceptions,                  // S337
    &message_draft::MessageDraft,                     // S338
    &compliance_letter::ComplianceLetter,             // S338
    &coop_agenda::CoopAgenda,                         // S338
    &report_comments::ReportComments,                 // S339
    &portfolio_narrative::PortfolioNarrative,         // S339
    &course_descriptions::CourseDescriptions,         // S339
    &ask_hearth::AskHearth,                           // S340
    &compliance_qa::ComplianceQa,                     // S341
    &research_explainer::ResearchExplainer,           // S341
    &resource_finder::ResourceFinder,                 // S342
    &toc_to_structure::TocToStructure,                // S343
    &narration_transcription::NarrationTranscription, // S348
    &voice_logging::VoiceLogging,                     // S348
];

#[cfg(test)]
pub(crate) static TEST_CATALOG: &[&'static dyn AiFeature] =
    &[&dummy::ADULT, &dummy::GUARDIAN, &dummy::SCHEDULED, &dummy::EVIDENCE, &dummy::VISION];

/// Every feature (and, in this crate's tests, the test features).
pub fn all() -> Vec<&'static dyn AiFeature> {
    #[allow(unused_mut)]
    let mut v: Vec<&'static dyn AiFeature> = CATALOG.to_vec();
    #[cfg(test)]
    v.extend(TEST_CATALOG.iter().copied());
    v
}

pub fn lookup(key: &str) -> Option<&'static dyn AiFeature> {
    all().into_iter().find(|f| f.key() == key)
}

/// Whether `actor` may run a feature for this audience. Checked before anything is read.
pub fn audience_allows(actor: &Actor, spec: &FeatureSpec) -> CoreResult<()> {
    match spec.audience {
        Audience::Guardian => actor.require_guardian(),
        Audience::Adult => actor.require_adult(),
        // Student helpers (Phase 25) and plugins have their own guarded paths.
        Audience::Student | Audience::Plugin => Err(CoreError::forbidden("This AI feature isn't run from here")),
    }
}
