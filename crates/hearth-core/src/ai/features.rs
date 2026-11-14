//! Every AI feature Hearth has (AI_INTEGRATION §5): the most sensitive data class it sends, the
//! model tier it wants, the capabilities it needs and who may use it. A feature with a class range
//! ("D1–D2") is registered at the top of the range; a call may only raise it.
//!
//! Registering a feature here does not build it: the features arrive in Phases 24–25. Every one is
//! off until a guardian turns it on (`ai_feature_setting`), and student features also need turning on
//! per student.

use super::prompts::PromptLibrary;
use super::{Cap, DataClass, Tier};

/// Who may run a feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Audience {
    /// Guardians only (progress, compliance, messages to others).
    Guardian,
    /// Guardians and co-teachers.
    Adult,
    /// A student, about their own work, once the guardian turns it on for them.
    Student,
    /// A plugin with `ai:complete`, run by an adult.
    Plugin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeatureSpec {
    pub key: &'static str,
    pub class: DataClass,
    pub tier: Tier,
    pub needs: &'static [Cap],
    pub audience: Audience,
    /// Repeat requests may be answered from the household's cache.
    pub cacheable: bool,
    /// The answer may be shown as it arrives (prose features for adults).
    pub stream: bool,
    /// The build phase that implements it.
    pub phase: u8,
}

const fn f(key: &'static str, class: DataClass, tier: Tier, audience: Audience, phase: u8) -> FeatureSpec {
    // Student features never stream and are never cached: every hint is checked fresh (§5.7).
    let student = matches!(audience, Audience::Student);
    FeatureSpec {
        key,
        class,
        tier,
        needs: &[],
        audience,
        cacheable: !student && !matches!(class, DataClass::D2 | DataClass::D3),
        stream: !student,
        phase,
    }
}

const fn needs(mut s: FeatureSpec, caps: &'static [Cap]) -> FeatureSpec {
    s.needs = caps;
    s
}

/// Never answered from the cache: an answer that depends on the clock, or that would keep a model
/// answer derived from the guardian's own words (voice logging, S348).
const fn uncached(mut s: FeatureSpec) -> FeatureSpec {
    s.cacheable = false;
    s
}

use Audience::{Adult, Guardian, Plugin, Student};
use DataClass::{D0, D1, D2};
use Tier::{Long, Small, Vision};

/// The probe's constant requests (no household data).
pub const PROBE: FeatureSpec = FeatureSpec {
    key: "probe",
    class: D0,
    tier: Small,
    needs: &[],
    audience: Guardian,
    cacheable: false,
    stream: false,
    phase: 22,
};

/// `hearth_ai_complete` from a plugin; each plugin has its own setting row, `plugin:<id>`.
pub const PLUGIN: FeatureSpec = FeatureSpec {
    key: "plugin",
    class: D2,
    tier: Small,
    needs: &[],
    audience: Plugin,
    cacheable: false,
    stream: false,
    phase: 22,
};

pub static FEATURES: &[FeatureSpec] = &[
    // §5.1 Planning
    f("syllabus", D1, Small, Adult, 24),
    f("week_plan", D1, Small, Adult, 24),
    f("catch_up_plan", D2, Small, Adult, 24),
    f("project_plan", D1, Small, Adult, 24),
    f("unit_study", D1, Long, Adult, 24),
    f("outing_plan", D1, Small, Adult, 24),
    f("rhythm_helper", D1, Small, Adult, 24),
    // §5.2 Creating materials
    f("practice_set", D1, Small, Adult, 24),
    f("spaced_review", D1, Small, Adult, 24),
    f("comprehension_questions", D1, Small, Adult, 24),
    f("narration_prompts", D0, Small, Adult, 24),
    f("rubric", D1, Small, Adult, 24),
    f("leveled_text", D0, Small, Adult, 24),
    f("decodable_text", D1, Small, Adult, 24),
    f("vocabulary", D0, Small, Adult, 24),
    f("word_problems", D1, Small, Adult, 24),
    f("worksheet", D1, Small, Adult, 24),
    // §5.3 Grading and feedback
    f("writing_feedback", D2, Long, Adult, 24),
    needs(f("photo_answers", D2, Vision, Adult, 24), &[Cap::Images]),
    needs(f("handwriting", D2, Vision, Adult, 24), &[Cap::Images]),
    f("misconceptions", D2, Small, Adult, 24),
    // "V" in §5.3 and §5.6 means a speech model; tier orders only chat models (S348).
    f("narration_transcription", D2, Small, Adult, 24),
    // §5.4 Progress (guardian-only, like the Progress page)
    f("weekly_digest", D2, Small, Guardian, 24),
    f("flag_explainer", D2, Small, Guardian, 24),
    f("struggle_playbook", D2, Small, Guardian, 24),
    f("mastery_review", D2, Small, Guardian, 24),
    f("placement_explainer", D2, Small, Guardian, 24),
    // §5.5 Communication and documents
    f("message_draft", D2, Small, Guardian, 24),
    f("report_comments", D2, Small, Guardian, 24),
    f("portfolio_narrative", D2, Small, Guardian, 24),
    f("course_descriptions", D1, Small, Guardian, 24),
    f("compliance_letter", D1, Small, Guardian, 24),
    f("coop_agenda", D1, Small, Adult, 24),
    // §5.6 Admin, research and library
    needs(f("ask_hearth", D2, Small, Guardian, 24), &[Cap::Tools]),
    f("compliance_qa", D1, Small, Guardian, 24),
    f("research_explainer", D0, Small, Adult, 24),
    f("resource_finder", D0, Small, Adult, 24),
    uncached(f("voice_logging", D1, Small, Adult, 24)),
    needs(f("toc_to_structure", D1, Vision, Adult, 24), &[Cap::Images]),
    // §5.7 Student-facing (opt-in per student, guarded), in the Students tab's order (the
    // mockup's, the quiz last). "V" in §5.7 means a speech model; tier orders only chat models, so
    // word help (a short text answer) and dictation (the speech engine alone) are Small (S352).
    f("hint_tutor", D2, Small, Student, 25),
    f("writing_coach", D2, Small, Student, 25),
    f("word_help", D0, Small, Student, 25),
    f("dictation", D2, Small, Student, 25),
    f("practice_quiz", D1, Small, Student, 25),
    // §5.8 Accessibility: read-aloud for adults with Kokoro on this machine (S347). A page read
    // aloud may hold student work, so D2; it never leaves the machine anyway. Students use
    // `word_help` (§5.7 "Read-aloud and word help").
    f("read_aloud", D2, Small, Adult, 25),
    // S355: translation of guardian pages (D2: they show grades; a view, never stored) and voice
    // typing for adults (whisper.cpp on this machine; a note dictated into raises the call to D3).
    f("translate", D2, Small, Adult, 25),
    f("voice_typing", D2, Small, Adult, 25),
];

/// Features that turn a recording into text on this machine (speech-to-text, S346, ADR-146).
pub const LISTENS: &[&str] = &["narration_transcription", "voice_logging", "dictation", "voice_typing"];
/// Features that read text aloud on this machine (text-to-speech, S347).
pub const SPEAKS: &[&str] = &["read_aloud", "word_help"];
/// Shipped features whose answer is the speech engine's alone: no chat model and no prompt
/// template. Each step adds its key when it ships it (S347 read_aloud, S348
/// narration_transcription, S352 dictation, S355 voice_typing).
pub const ENGINE_ONLY: &[&str] = &["read_aloud", "narration_transcription", "dictation", "voice_typing"];
/// Adult features that change no record and never produce drafts: what they answer is a view for
/// the person asking, shown in place and gone when they look away (S355, ADR-155). They have their
/// own commands (`a11y.translate`), not `ai.run`, so they have no `AiFeature`.
pub const VIEW_FEATURES: &[&str] = &["translate"];
/// Adult features served by their own command rather than `ai.run` (no `AiFeature`): the view
/// features and voice typing (`a11y.voiceType`, S355).
pub const OWN_COMMAND: &[&str] = &["translate", "voice_typing"];

/// Every student helper (§5.7), in the order Settings → AI lists them (the mockup's, the quiz last).
pub const STUDENT_HELPERS: &[&str] = &["hint_tutor", "writing_coach", "word_help", "dictation", "practice_quiz"];
/// The only helpers a student in younger-student mode may have: voice and read-aloud (the mockup's
/// "voice and read-aloud only"). An allow-list, so a helper added later is refused by default.
pub const YOUNG_HELPERS: &[&str] = &["word_help", "dictation"];

/// A feature is shipped when its template ships or it needs no chat model. The one "shipped" rule:
/// Settings → AI offers a feature, and lets it be turned on, only then.
pub fn shipped(lib: &PromptLibrary, key: &str) -> bool {
    lib.get(key).is_some() || ENGINE_ONLY.contains(&key)
}

/// Test-only features for the gateway's own tests.
#[cfg(test)]
pub static TEST_FEATURES: &[FeatureSpec] = &[
    f("test_echo", D1, Small, Adult, 22),
    f("test_d0", D0, Small, Adult, 22),
    f("test_d3", DataClass::D3, Small, Adult, 22),
    needs(f("test_json", D1, Small, Adult, 22), &[Cap::JsonSchema]),
    f("test_student", D2, Small, Student, 22),
    f("test_guardian", D2, Small, Guardian, 22),
    needs(f("test_vision", D1, Vision, Adult, 22), &[Cap::Images]),
];

pub fn lookup(key: &str) -> Option<&'static FeatureSpec> {
    #[cfg(test)]
    if let Some(s) = TEST_FEATURES.iter().find(|s| s.key == key) {
        return Some(s);
    }
    match key {
        "probe" => Some(&PROBE),
        "plugin" => Some(&PLUGIN),
        _ => FEATURES.iter().find(|s| s.key == key),
    }
}

/// A feature as the gateway is asked for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeatureRef {
    Spec(&'static FeatureSpec),
    /// A plugin's `hearth_ai_complete`.
    Plugin {
        plugin_id: String,
    },
}

impl FeatureRef {
    /// The `ai_feature_setting.feature_key` this feature is switched by.
    pub fn setting_key(&self) -> String {
        match self {
            FeatureRef::Spec(s) => s.key.to_string(),
            FeatureRef::Plugin { plugin_id } => format!("plugin:{plugin_id}"),
        }
    }

    pub fn spec(&self) -> &'static FeatureSpec {
        match self {
            FeatureRef::Spec(s) => s,
            FeatureRef::Plugin { .. } => &PLUGIN,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_keys_unique() {
        let mut keys: Vec<&str> = FEATURES.iter().map(|s| s.key).chain(["probe", "plugin"]).collect();
        let n = keys.len();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), n);
    }

    /// Every feature AI_INTEGRATION §5 lists is registered, at the top of its class range.
    #[test]
    fn every_section5_feature_registered() {
        let expected: &[(&str, DataClass)] = &[
            ("syllabus", D1),
            ("week_plan", D1),
            ("catch_up_plan", D2),
            ("project_plan", D1),
            ("unit_study", D1),
            ("outing_plan", D1),
            ("rhythm_helper", D1),
            ("practice_set", D1),
            ("spaced_review", D1),
            ("comprehension_questions", D1),
            ("narration_prompts", D0),
            ("rubric", D1),
            ("leveled_text", D0),
            ("decodable_text", D1),
            ("vocabulary", D0),
            ("word_problems", D1),
            ("worksheet", D1),
            ("writing_feedback", D2),
            ("photo_answers", D2),
            ("handwriting", D2),
            ("misconceptions", D2),
            ("narration_transcription", D2),
            ("weekly_digest", D2),
            ("flag_explainer", D2),
            ("struggle_playbook", D2),
            ("mastery_review", D2),
            ("placement_explainer", D2),
            ("message_draft", D2),
            ("report_comments", D2),
            ("portfolio_narrative", D2),
            ("course_descriptions", D1),
            ("compliance_letter", D1),
            ("coop_agenda", D1),
            ("ask_hearth", D2),
            ("compliance_qa", D1),
            ("research_explainer", D0),
            ("resource_finder", D0),
            ("voice_logging", D1),
            ("toc_to_structure", D1),
            ("hint_tutor", D2),
            ("writing_coach", D2),
            ("word_help", D0),
            ("dictation", D2),
            ("practice_quiz", D1),
            // §5.8 Accessibility
            ("read_aloud", D2),
            ("translate", D2),
            ("voice_typing", D2),
        ];
        assert_eq!(FEATURES.len(), expected.len());
        for (k, c) in expected {
            assert_eq!(lookup(k).map(|s| s.class), Some(*c), "{k}");
        }
        assert!(FEATURES.iter().all(|s| s.class != DataClass::D3), "no feature sends sensitive notes");
    }

    #[test]
    fn student_features_never_stream_or_cache() {
        for s in FEATURES.iter().filter(|s| s.audience == Audience::Student) {
            assert!(!s.stream && !s.cacheable && s.phase == 25, "{}", s.key);
        }
        assert!(FEATURES.iter().filter(|s| s.class == D2).all(|s| !s.cacheable));
    }

    /// The speech lists name registered features, and an engine-only feature ships without a template.
    #[test]
    fn speech_lists_name_registered_features() {
        for k in LISTENS.iter().chain(SPEAKS).chain(ENGINE_ONLY) {
            assert!(FEATURES.iter().any(|f| f.key == *k), "{k}");
        }
        let lib = PromptLibrary::builtin().unwrap();
        assert!(lib.get("dictation").is_none() && shipped(&lib, "dictation"), "whisper.cpp alone answers it");
        assert!(shipped(&lib, "weekly_digest"), "a template ships it");
        assert!(lib.get("read_aloud").is_none() && shipped(&lib, "read_aloud"), "Kokoro alone answers it");
        let r = lookup("read_aloud").unwrap();
        assert_eq!((r.class, r.audience, r.phase), (D2, Audience::Adult, 25));
        assert!(lib.get("narration_transcription").is_none() && shipped(&lib, "narration_transcription"));
        assert!(lib.get("voice_typing").is_none() && shipped(&lib, "voice_typing"), "whisper.cpp alone answers it");
    }

    /// S355: translation and voice typing are adult features of phase 25 at tier Small; neither
    /// is registered at D3 (a call may raise it); translation is a view with a template.
    #[test]
    fn accessibility_features() {
        let lib = PromptLibrary::builtin().unwrap();
        for k in ["translate", "voice_typing"] {
            let s = lookup(k).unwrap();
            assert_eq!(
                (s.class, s.tier, s.audience, s.phase, s.cacheable),
                (D2, Small, Audience::Adult, 25, false),
                "{k}"
            );
            assert!(OWN_COMMAND.contains(&k));
        }
        assert!(lib.get("translate").is_some() && !ENGINE_ONLY.contains(&"translate"));
        assert!(VIEW_FEATURES.iter().all(|k| OWN_COMMAND.contains(k)));
        assert!(LISTENS.contains(&"voice_typing") && ENGINE_ONLY.contains(&"voice_typing"));
        assert_eq!(lookup("word_help").unwrap().tier, Small);
    }

    /// S348: the speech features order chat models like any small feature; voice logging is never
    /// cached (its start times follow the clock, and the cache would keep an answer made from the
    /// guardian's words).
    #[test]
    fn speech_feature_tiers_and_cache() {
        let n = lookup("narration_transcription").unwrap();
        assert_eq!((n.class, n.tier, n.cacheable), (D2, Small, false));
        let v = lookup("voice_logging").unwrap();
        assert_eq!((v.class, v.tier, v.cacheable, v.audience), (D1, Small, false, Audience::Adult));
        // S352: word help is a short text answer and dictation the speech engine alone.
        let w = lookup("word_help").unwrap();
        assert_eq!((w.class, w.tier, w.audience), (D0, Small, Audience::Student));
        let d = lookup("dictation").unwrap();
        assert_eq!((d.class, d.tier, d.audience), (D2, Small, Audience::Student));
    }

    /// S349: the student helper lists name exactly the student features, and younger-student mode
    /// allows only voice and read-aloud.
    #[test]
    fn student_helper_lists() {
        let student: Vec<&str> = FEATURES.iter().filter(|s| s.audience == Audience::Student).map(|s| s.key).collect();
        assert_eq!(student, STUDENT_HELPERS, "the registry's order is the Students tab's");
        assert!(YOUNG_HELPERS.iter().all(|k| STUDENT_HELPERS.contains(k)));
        assert!(!YOUNG_HELPERS.contains(&"hint_tutor") && !YOUNG_HELPERS.contains(&"practice_quiz"));
    }

    #[test]
    fn plugin_features_have_their_own_setting() {
        let r = FeatureRef::Plugin { plugin_id: "org.example.x".into() };
        assert_eq!((r.setting_key().as_str(), r.spec().key), ("plugin:org.example.x", "plugin"));
        assert_eq!(FeatureRef::Spec(lookup("rubric").unwrap()).setting_key(), "rubric");
        assert!(lookup("nope").is_none());
    }
}
