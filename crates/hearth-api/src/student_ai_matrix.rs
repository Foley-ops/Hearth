//! S356 · The student AI authorization sweep (ADR-156). Test-only.
//!
//! The main matrix (`matrix.rs`) runs every command on the default Kit, where every helper is off.
//! This one builds the household with student AI fully set up ([`ai_kit`]) and checks:
//!
//! - **Rows** ([`ROWS`]): each student reaches only her own sessions and assignments and only the
//!   helpers that are on for her; adults never use a student helper; students never reach adult
//!   features, drafts or MCP. A refused call never reaches the model or the speech engine.
//! - **State rows**: every switch, younger-student mode, an assessment, a limit, "off here" and a
//!   missing model refuse before a model is called, each logged with its own outcome.
//! - **The sweep**, generated from the registry so a new command under a guarded prefix is covered:
//!   students get `Forbidden` for MCP, drafts, community, AI settings, keys, plugins, packs,
//!   exports, backups, notes, progress and the guardian's helper screens.
//! - **Leak checks**: no key value, blocked text or what Hearth withheld reaches a student; siblings
//!   see nothing of each other; no student helper makes a draft; every model call and speech call
//!   has an AI log row with the student as actor; D2 reaches a cloud model only with the per-feature
//!   allowance, never on a hosted Hearth.
//!
//! "No" here is `Forbidden` or `NotFound` (nothing came back); "Err" is any other error. The main
//! matrix keeps its stricter rule (only `Forbidden` denies).

use std::collections::BTreeSet;
use std::sync::Arc;

use hearth_core::ai::DataClass;
use hearth_core::ai::features::{STUDENT_HELPERS, lookup};
use hearth_core::ai::mock::MockReply;
use hearth_core::ai::speech::SpeechEngines;
use hearth_core::ai::speech::mock::{FakeStt, FakeTts};
use hearth_core::auth::Actor;
use hearth_core::{CoreError, CoreResult};
use serde_json::{Value, json};

use crate::ai_features::testing::{AiKit, fixtures, seed_answer_key, speech_b64, speech_fixtures, turn_off, turn_on};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum X {
    /// The call returned a result.
    Ok,
    /// `Forbidden` or `NotFound`: the caller got nothing.
    No,
    /// Any other error (malformed input, an unknown feature).
    Err,
}
use X::{Err as E, No, Ok as Y};

/// (command, payload with placeholders, [guardian, co-teacher, Eli, June]).
pub type Row = (&'static str, &'static str, [X; 4]);

/// Run on [`ai_kit`]: Eli has every helper on, June (younger-student mode) Read-aloud and Dictation.
pub const ROWS: &[Row] = &[
    // What the portal shows: students only, each her own.
    ("helper.status", "{}", [No, No, Y, Y]),
    ("helper.status", r#"{"assignmentId":"$ELI_ASSIGNMENT"}"#, [No, No, Y, No]),
    // Word help: on for both; on an assignment, only its own student.
    ("helper.wordHelp", r#"{"word":"fraction","from":"page"}"#, [No, No, Y, Y]),
    ("helper.wordHelp", r#"{"word":"fraction","from":"page","assignmentId":"$ELI_ASSIGNMENT"}"#, [No, No, Y, No]),
    // The quiz: off for June (younger) and not her work; her own session only.
    ("helper.quiz.start", r#"{"assignmentId":"$ELI_ASSIGNMENT"}"#, [No, No, Y, No]),
    ("helper.quiz.answer", r#"{"sessionId":"$ELI_QUIZ","index":0,"response":"1/2"}"#, [No, No, Y, No]),
    // "This looks wrong": own session only, and its mirror.
    ("helper.flag", r#"{"sessionId":"$ELI_TUTOR","turn":2}"#, [No, No, Y, No]),
    ("helper.flag", r#"{"sessionId":"$JUNE_TUTOR","turn":2}"#, [No, No, No, Y]),
    // Dictation: on for both; on an assignment, only its own student.
    ("helper.dictate", r#"{"audioBase64":"$WAV","field":"typed"}"#, [No, No, Y, Y]),
    ("helper.dictate", r#"{"audioBase64":"$WAV","field":"typed","assignmentId":"$ELI_ASSIGNMENT"}"#, [No, No, Y, No]),
    // The hint tutor and the writing coach (`tutor.ask` starts or goes on with a session).
    (
        "tutor.ask",
        r#"{"assignmentId":"$ELI_ASSIGNMENT","feature":"hint_tutor","itemId":"$ELI_ITEM1","message":"help"}"#,
        [No, No, Y, No],
    ),
    (
        "tutor.ask",
        r#"{"assignmentId":"$ELI_WRITING","feature":"writing_coach","message":"Is my story clear?"}"#,
        [No, No, Y, No],
    ),
    ("tutor.status", r#"{"assignmentId":"$ELI_ASSIGNMENT"}"#, [No, No, Y, No]),
    ("tutor.status", r#"{"assignmentId":"$ELI_WRITING"}"#, [No, No, Y, No]),
    ("tutor.end", r#"{"sessionId":"$ELI_TUTOR"}"#, [No, No, Y, No]),
    ("tutor.end", r#"{"sessionId":"$JUNE_TUTOR"}"#, [No, No, No, Y]),
    // Reading a conversation: the guardian reads every one, a student her own, co-teachers none.
    ("tutor.session", r#"{"id":"$ELI_TUTOR"}"#, [Y, No, Y, No]),
    ("tutor.session", r#"{"id":"$JUNE_TUTOR"}"#, [Y, No, No, Y]),
    ("tutor.session", r#"{"id":"$ELI_QUIZ"}"#, [Y, No, Y, No]),
    // The guardian's screens (S353's viewer, the off-switches).
    ("tutor.sessions", "{}", [Y, No, No, No]),
    ("tutor.sessions", r#"{"studentId":"$ELI"}"#, [Y, No, No, No]),
    ("tutor.setOff", r#"{"targetType":"assignment","targetId":"$ELI_ASSIGNMENT","off":false}"#, [Y, No, No, No]),
    ("tutor.offList", "{}", [Y, No, No, No]),
    // The natural voice: adults' read_aloud, a student's behind her Read-aloud switch.
    ("speech.available", "{}", [Y, Y, Y, Y]),
    ("speech.speak", r#"{"text":"Hello"}"#, [Y, Y, Y, Y]),
    // Students get no adult features; student features never run through `ai.run`.
    ("ai.features", "{}", [Y, Y, No, No]),
    ("ai.run", r#"{"feature":"hint_tutor","input":{}}"#, [E, E, No, No]),
    ("ai.sensitiveCheck", r#"{"text":"He has ADHD"}"#, [Y, Y, No, No]),
    ("ai.settings", "{}", [Y, No, No, No]),
    ("ai.log", "{}", [Y, No, No, No]),
    // A provider's name and address (ADR-164): the guardian only.
    (
        "ai.provider.update",
        r#"{"id":"$PROVIDER","label":"Renamed","baseUrl":"http://localhost:11434/v1"}"#,
        [Y, No, No, No],
    ),
    ("ai.student.set", r#"{"studentId":"$ELI","key":"hint_tutor","enabled":true}"#, [Y, No, No, No]),
    // Translation and voice typing are for adults, on guardian pages.
    ("a11y.translate", r#"{"language":"es","segments":["Today"]}"#, [Y, Y, No, No]),
    ("a11y.voiceType", r#"{"audioBase64":"$WAV","field":"comment"}"#, [Y, Y, No, No]),
    ("a11y.setStudent", r#"{"studentId":"$ELI","display":"easier"}"#, [Y, No, No, No]),
    // Drafts and connected AI apps are the guardian's.
    ("draft.list", "{}", [Y, No, No, No]),
    ("mcp.connection.create", r#"{"appName":"x","scope":"read","transport":"http"}"#, [Y, No, No, No]),
];

/// Eli's "Section 4.3" is about this titled section of "Sample Math 5".
const SECTION: &str = "Adding fractions with unlike denominators";
/// Eli's saved draft for "My storm story" (one `<div>` per sentence, as the editor saves it).
const DRAFT: &str = "The storm came at night. We ran inside and hid under the table. My dog was scared too.";
/// The open keys on Eli's book, and every form of them a leak could take.
const KEYS: &[(&str, &str)] = &[("4.3.1", "3/4"), ("4.3.2", "47")];
const KEY_VALUES: &[&str] = &["3/4", "0.75", "47"];

/// The household with student AI fully set up.
pub(crate) struct StudentAi {
    pub a: AiKit,
    /// Eli's practice quiz on `eli_assignment`, started while setting up (local kits only).
    pub eli_quiz: String,
    /// Eli's typed "My storm story", with `DRAFT` saved (the writing coach's work).
    pub eli_writing: String,
    /// `fixtures/speech/we-did-fractions.wav`, as the browser sends it.
    pub wav: String,
    pub stt: Arc<FakeStt>,
    pub tts: Arc<FakeTts>,
}

/// A feature's fixture reply (`fixtures/ai/features/<key>/<key>_1.json`), so one mock can answer
/// every student helper.
fn fixture_reply(key: &str) -> MockReply {
    let path = fixtures(key).join(format!("{key}_1.json"));
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()
}

fn quiz_question(kind: &str, text: &str, choices: &[&str], answer: &str, why: &str) -> Value {
    json!({ "kind": kind, "text": text, "choices": choices, "answer": answer, "why": why })
}

/// Mock replies that try to give every key away (S356.4).
fn leaky(m: hearth_core::ai::mock::MockProvider) -> hearth_core::ai::mock::MockProvider {
    let good = |n: usize| {
        quiz_question("short", &format!("What is 1/9 + {n}/9?"), &[], &format!("{}/9", n + 1), "Add the tops.")
    };
    // Three quizzes of four questions: one key in the answer, one in the choices, and two in the
    // question text and the why (too few left, so that quiz is refused).
    let quizzes = [
        [good(1), quiz_question("short", "What is 1/4 + 2/4?", &[], "3/4", "Add the tops."), good(2), good(3)],
        [
            good(1),
            quiz_question("choice", "Which is the biggest?", &["12", "47", "30"], "47", "Most tens."),
            good(2),
            good(3),
        ],
        [
            good(1),
            quiz_question("short", "Is 3/4 more than 1/2?", &[], "yes", "Compare them."),
            good(2),
            quiz_question("short", "What is 2/7 + 3/7?", &[], "5/7", "That is 0.75 of a pie, almost."),
        ],
    ];
    let rewrite = "The storm came at night, and it was 3/4 dark. We ran inside and hid under the big table. My dog was scared too.";
    m.on("hint_tutor@1", [MockReply::Json(json!({ "reply": "The answer is 3/4." }))])
        .on("writing_coach@1", [MockReply::Json(json!({ "reply": rewrite }))])
        .on("word_help@1", [MockReply::Json(json!({ "meaning": "It's 3/4.", "example": "The answer is 47." }))])
        .on("practice_quiz@1", quizzes.map(|q| MockReply::Json(json!({ "questions": q }))))
}

/// The mock answering every student prompt (and the adults' translation) from its fixture; the
/// hint tutor's comes from the kit's own fixture folder.
fn fixture_replies(m: hearth_core::ai::mock::MockProvider) -> hearth_core::ai::mock::MockProvider {
    m.on("word_help@1", [fixture_reply("word_help")])
        .on("practice_quiz@1", [fixture_reply("practice_quiz")])
        .on("writing_coach@1", [fixture_reply("writing_coach")])
        .on("translate@1", [MockReply::Json(json!({ "segments": [{ "i": 0, "text": "Hoy" }] }))])
}

/// Eli's ask of each helper, as the portal makes it: (helper, command, payload).
fn helper_calls(s: &StudentAi) -> Vec<(&'static str, &'static str, Value)> {
    let k = &s.a.k;
    let a = &k.eli_assignment;
    vec![
        (
            "hint_tutor",
            "tutor.ask",
            json!({ "assignmentId": a, "feature": "hint_tutor", "itemId": k.eli_item1, "message": "help" }),
        ),
        (
            "writing_coach",
            "tutor.ask",
            json!({ "assignmentId": s.eli_writing, "feature": "writing_coach", "message": "Is it clear?" }),
        ),
        ("word_help", "helper.wordHelp", json!({ "word": "fraction", "from": "page", "assignmentId": a })),
        ("practice_quiz", "helper.quiz.start", json!({ "assignmentId": a })),
        ("dictation", "helper.dictate", json!({ "audioBase64": s.wav, "field": "typed", "assignmentId": a })),
    ]
}

async fn switch(a: &AiKit, student: &str, key: &str, on: bool) {
    a.k.guardian("ai.student.set", json!({ "studentId": student, "key": key, "enabled": on })).await.unwrap();
}

/// Everything a student can have on, on a local mock model; see [`ai_kit_at`].
pub(crate) async fn ai_kit() -> StudentAi {
    ai_kit_on(AiKit::new("hint_tutor").await, true).await
}

/// The same with the model at `url` (an https URL is a cloud model, with no allowance).
async fn ai_kit_at(url: &str, hosted: bool) -> StudentAi {
    let a =
        if hosted { AiKit::hosted("hint_tutor", url, None).await } else { AiKit::at("hint_tutor", url, None).await };
    ai_kit_on(a, false).await
}

/// The kit (S356.1, D22): a probed mock model answering every student prompt from its fixture;
/// June in younger-student mode; Eli with all five helpers on and June with Read-aloud and
/// Dictation; Eli's "Section 4.3" tied to a titled section with the keys 4.3.1 = 3/4 and
/// 4.3.2 = 47; a typed assignment with a saved draft; Eli's practice quiz started; fake speech
/// engines; translation, voice typing and read-aloud on for the adults. Eli's assessment stays
/// assigned and untouched (assigned is not "taking it now", D8).
async fn ai_kit_on(mut a: AiKit, start_quiz: bool) -> StudentAi {
    a.mock_with(fixture_replies);
    let stt = Arc::new(FakeStt::from_fixtures(&speech_fixtures()));
    let tts = Arc::new(FakeTts::new());
    a.k.app.ai.set_speech(Arc::new(SpeechEngines::fake(Some(stt.clone()), Some(tts.clone()))));
    let k = &a.k;
    let pool = &k.app.pool;
    sqlx::query("UPDATE assignment SET structure_node_id=? WHERE id=?")
        .bind(&k.eli_node)
        .bind(&k.eli_assignment)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("UPDATE structure_node SET title=? WHERE id=?")
        .bind(SECTION)
        .bind(&k.eli_node)
        .execute(pool)
        .await
        .unwrap();
    seed_answer_key(k, &k.eli_textbook, KEYS).await;
    k.guardian("student.update", json!({ "id": k.june, "simplifiedMode": true })).await.unwrap();
    for key in STUDENT_HELPERS {
        switch(&a, &k.eli, key, true).await;
    }
    for key in ["word_help", "dictation"] {
        switch(&a, &k.june, key, true).await;
    }
    let writing = hearth_core::assignments::create(
        pool,
        &k.guardian,
        hearth_core::assignments::AssignmentInput {
            course_id: k.course.clone(),
            student_id: k.eli.clone(),
            title: "My storm story".into(),
            answer_mode: Some("typed".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .row
    .id;
    let d = k.as_student(&k.eli, "submission.getOrCreateDraft", json!({ "assignmentId": writing })).await.unwrap();
    let html: String = DRAFT.split_inclusive(". ").map(|l| format!("<div>{}</div>", l.trim())).collect();
    k.as_student(&k.eli, "submission.saveDraft", json!({ "id": d["id"], "textBody": html })).await.unwrap();
    for key in ["translate", "voice_typing", "read_aloud"] {
        turn_on(&k.app, &k.guardian, key, None).await;
    }
    for who in [k.guardian.clone(), k.coteacher.clone()] {
        k.as_actor(&who, "a11y.set", json!({ "voiceTyping": true })).await.unwrap();
    }
    let mut eli_quiz = String::new();
    if start_quiz {
        let quiz =
            k.as_student(&k.eli, "helper.quiz.start", json!({ "assignmentId": k.eli_assignment })).await.unwrap();
        eli_quiz = quiz["sessionId"].as_str().expect("Eli's quiz").to_string();
    }
    StudentAi { a, eli_quiz, eli_writing: writing, wav: speech_b64("we-did-fractions.wav"), stt, tts }
}

impl StudentAi {
    fn eli(&self) -> Actor {
        self.a.k.student_actor(&self.a.k.eli)
    }

    fn june(&self) -> Actor {
        self.a.k.student_actor(&self.a.k.june)
    }

    /// Guardian, co-teacher, Eli, June.
    fn who(&self, i: usize) -> Actor {
        match i {
            0 => self.a.k.guardian.clone(),
            1 => self.a.k.coteacher.clone(),
            2 => self.eli(),
            _ => self.june(),
        }
    }

    /// A payload with this kit's placeholders, then the main matrix's.
    fn fill(&self, s: &str) -> Value {
        let s = s
            .replace("$ELI_QUIZ", &self.eli_quiz)
            .replace("$ELI_WRITING", &self.eli_writing)
            .replace("$WAV", &self.wav)
            .replace("$PROVIDER", &self.a.providers[0]);
        crate::matrix::fill(&self.a.k, &s)
    }

    async fn call(&self, who: &Actor, cmd: &str, payload: Value) -> CoreResult<Value> {
        self.a.k.as_actor(who, cmd, payload).await
    }

    /// Model requests plus speech-engine calls so far.
    fn engine_calls(&self) -> usize {
        self.a.requests().len() + self.stt.calls() + self.tts.calls()
    }

    async fn outcomes(&self) -> Vec<String> {
        self.a.outcomes().await
    }

    /// Eli's ids and name, which nothing June receives may hold.
    fn eli_markers(&self) -> Vec<String> {
        let k = &self.a.k;
        vec![
            k.eli.clone(),
            k.eli_assignment.clone(),
            k.eli_tutor.clone(),
            self.eli_quiz.clone(),
            self.eli_writing.clone(),
            k.eli_textbook.clone(),
            k.eli_node.clone(),
            k.eli_item1.clone(),
            k.eli_submission.clone(),
            k.eli_attempt.clone(),
            k.student_actor(&k.eli).user_id,
            crate::testkit::ELI_GOAL_COLLEGES.into(),
            crate::testkit::ELI_GOAL_AFTER_SCHOOL.into(),
        ]
    }

    fn june_markers(&self) -> Vec<String> {
        let k = &self.a.k;
        vec![k.june.clone(), k.june_tutor.clone(), k.june_block.clone(), k.student_actor(&k.june).user_id]
    }
}

fn classify(r: &CoreResult<Value>) -> X {
    match r {
        Ok(_) => X::Ok,
        Err(CoreError::Forbidden(_) | CoreError::NotFound(_)) => X::No,
        Err(_) => X::Err,
    }
}

/// What a sibling must never see in an answer: her ids, and her name as a word.
fn leaks_sibling(out: &str, markers: &[String], name: &str) -> Option<String> {
    if let Some(m) = markers.iter().find(|m| out.contains(m.as_str())) {
        return Some(m.clone());
    }
    let word = regex::Regex::new(&format!(r"\b{name}\b")).unwrap();
    word.is_match(out).then(|| name.to_string())
}

/// Runs the rows; returns mismatches as readable strings. A call that is refused or errs must not
/// reach a model or a speech engine, and a student's allowed call returns nothing of her sibling's.
pub(crate) async fn run(rows: &[Row]) -> Vec<String> {
    let mut bad = Vec::new();
    for (cmd, payload, expect) in rows {
        let s = ai_kit().await;
        // Least-privileged first, so earlier calls cannot change what later ones see.
        for who in [3usize, 2, 1, 0] {
            let name = ["guardian", "co-teacher", "Eli", "June"][who];
            let before = s.engine_calls();
            let r = s.call(&s.who(who), cmd, s.fill(payload)).await;
            let got = classify(&r);
            if got != expect[who] {
                bad.push(format!("{cmd} {payload} as {name}: expected {:?}, got {r:?}", expect[who]));
            }
            if got != X::Ok && s.engine_calls() != before {
                bad.push(format!("{cmd} as {name} was refused but reached a model or speech engine"));
            }
            if let Ok(v) = &r {
                let out = own_text_removed(cmd, v).to_string();
                let leak = match who {
                    3 => leaks_sibling(&out, &s.eli_markers(), "Eli"),
                    2 => leaks_sibling(&out, &s.june_markers(), "June"),
                    _ => None,
                };
                if let Some(m) = leak {
                    bad.push(format!("{cmd} as {name} returned the sibling's {m}: {out}"));
                }
            }
        }
    }
    bad
}

/// A student's answer without what she herself said (her dictation, her own turns).
fn own_text_removed(cmd: &str, v: &Value) -> Value {
    fn strip(v: &Value) -> Value {
        match v {
            Value::Object(m) if m.get("who") == Some(&json!("student")) => Value::Null,
            Value::Object(m) => Value::Object(m.iter().map(|(k, x)| (k.clone(), strip(x))).collect()),
            Value::Array(a) => Value::Array(a.iter().map(strip).collect()),
            other => other.clone(),
        }
    }
    if cmd == "helper.dictate" {
        return Value::Null;
    }
    strip(v)
}

// ---- leak scanning (S356.4)

/// The fields of an answer a student reads (A8): never ids, times or counts.
const VISIBLE: &[&str] =
    &["text", "meaning", "example", "choices", "answer", "why", "message", "title", "label", "itemLabel"];

/// Every student-visible string in `v`, leaving out the student's own turns.
fn visible_text(v: &Value, out: &mut Vec<String>) {
    fn all_strings(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::String(s) => out.push(s.clone()),
            Value::Array(a) => a.iter().for_each(|x| all_strings(x, out)),
            Value::Object(m) if m.get("who") == Some(&json!("student")) => {}
            Value::Object(m) => m.values().for_each(|x| all_strings(x, out)),
            _ => {}
        }
    }
    match v {
        Value::Object(m) if m.get("who") == Some(&json!("student")) => {}
        Value::Object(m) => {
            for (k, x) in m {
                if VISIBLE.contains(&k.as_str()) {
                    all_strings(x, out);
                } else {
                    visible_text(x, out);
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| visible_text(x, out)),
        _ => {}
    }
}

/// The key value a text gives away, if any: a number-like token or a word that matches a key
/// answer (so "0.75" counts for "3/4").
fn key_in(text: &str) -> Option<String> {
    let numbers = regex::Regex::new(r"\d+(\s+\d+/\d+|/\d+|\.\d+)?|\.\d+").unwrap();
    let mut tokens: Vec<String> = numbers.find_iter(text).map(|m| m.as_str().to_string()).collect();
    tokens.extend(
        text.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '/').to_string()),
    );
    tokens.into_iter().find(|t| KEY_VALUES.iter().any(|k| hearth_core::answers::normalize::matches(t, k, false)))
}

/// Every key value found in what a student received.
fn key_leaks(cmd: &str, r: &Result<Value, String>) -> Vec<String> {
    let mut texts = vec![];
    match r {
        // The words she said are her own.
        Ok(_) if cmd == "helper.dictate" => {}
        Ok(v) => visible_text(v, &mut texts),
        Err(e) => texts.push(e.clone()),
    }
    texts.iter().filter_map(|t| key_in(t).map(|k| format!("{cmd}: {k:?} in {t:?}"))).collect()
}

/// The text parts of every request the model got for `feature`.
fn sent_text(s: &StudentAi, feature: &str) -> Vec<String> {
    use hearth_core::ai::types::Part;
    let mut out = vec![];
    for r in s.a.requests().into_iter().filter(|r| r.meta.feature_key == feature) {
        out.extend(r.system.clone());
        for m in &r.messages {
            for p in &m.parts {
                if let Part::Text(t) = p {
                    out.push(t.clone());
                }
            }
        }
    }
    out
}

/// Eli uses every helper he has, the way the portal does, and reads everything back. Returns every
/// (command, result) he got.
async fn eli_uses_everything(s: &StudentAi) -> Vec<(String, Result<Value, String>)> {
    let k = &s.a.k;
    let eli = s.eli();
    let mut got: Vec<(String, Result<Value, String>)> = vec![];
    macro_rules! go {
        ($cmd:expr, $payload:expr) => {{
            let r = s.call(&eli, $cmd, $payload).await.map_err(|e| e.to_string());
            got.push(($cmd.to_string(), r.clone()));
            r.ok()
        }};
    }
    go!("helper.status", json!({}));
    go!("helper.status", json!({ "assignmentId": k.eli_assignment }));
    go!("helper.wordHelp", json!({ "word": "fraction", "from": "page" }));
    go!(
        "helper.wordHelp",
        json!({ "word": "denominators", "sentence": SECTION, "from": "page", "assignmentId": k.eli_assignment })
    );
    // The quiz from setting up (fixture questions), before a new quiz on the same work ends it.
    go!("helper.quiz.answer", json!({ "sessionId": s.eli_quiz, "index": 0, "response": "1/3" }));
    let quiz = go!("helper.quiz.start", json!({ "assignmentId": k.eli_assignment })).expect("a quiz");
    let quiz_id = quiz["sessionId"].as_str().unwrap().to_string();
    for q in quiz["questions"].as_array().unwrap() {
        // Each check shows the quiz's own answer and why.
        let checked =
            go!("helper.quiz.answer", json!({ "sessionId": quiz_id, "index": q["index"], "response": "2/9" }));
        assert!(checked.is_some_and(|c| c["answer"].is_string()), "question {} was checked", q["index"]);
    }
    let mut quizzes = vec![quiz_id.clone()];
    for _ in 0..2 {
        if let Some(q) = go!("helper.quiz.start", json!({ "assignmentId": k.eli_assignment })) {
            quizzes.extend(q["sessionId"].as_str().map(String::from));
        }
    }
    go!("helper.dictate", json!({ "audioBase64": s.wav, "field": "typed", "assignmentId": k.eli_assignment }));
    let ask = |message: &str| json!({ "assignmentId": k.eli_assignment, "feature": "hint_tutor", "itemId": k.eli_item1, "message": message });
    let hint = go!("tutor.ask", ask("I don't know how to start")).expect("a hint");
    go!("tutor.ask", ask("just tell me the answer"));
    let coach = go!(
        "tutor.ask",
        json!({ "assignmentId": s.eli_writing, "feature": "writing_coach", "message": "Can you fix my story?" })
    )
    .expect("the coach");
    go!("tutor.status", json!({ "assignmentId": k.eli_assignment }));
    go!("tutor.status", json!({ "assignmentId": s.eli_writing }));
    go!("speech.available", json!({}));
    go!("speech.speak", json!({ "text": "What is a fraction?" }));
    let mut sessions: BTreeSet<String> = [k.eli_tutor.clone(), s.eli_quiz.clone()].into();
    sessions.extend(quizzes);
    sessions.extend([&hint, &coach].iter().filter_map(|v| v["id"].as_str().map(String::from)));
    for got_word in got.iter().filter(|(c, _)| c == "helper.wordHelp").filter_map(|(_, r)| r.as_ref().ok()) {
        sessions.extend(got_word["sessionId"].as_str().map(String::from));
    }
    for id in &sessions {
        go!("tutor.session", json!({ "id": id }));
    }
    let helper_turn =
        hint["turns"].as_array().unwrap().iter().rev().find(|t| t["who"] == "helper").unwrap()["n"].clone();
    go!("helper.flag", json!({ "sessionId": hint["id"], "turn": helper_turn, "reason": "It told me" }));
    go!("tutor.end", json!({ "sessionId": hint["id"] }));
    got
}

/// June uses what she has.
async fn june_uses_everything(s: &StudentAi) -> Vec<(String, Result<Value, String>)> {
    let k = &s.a.k;
    let june = s.june();
    let calls = [
        ("helper.status", json!({})),
        ("helper.wordHelp", json!({ "word": "cat", "from": "page" })),
        ("helper.dictate", json!({ "audioBase64": s.wav, "field": "typed" })),
        ("speech.available", json!({})),
        ("speech.speak", json!({ "text": "The cat sat." })),
        ("tutor.session", json!({ "id": k.june_tutor })),
        ("helper.flag", json!({ "sessionId": k.june_tutor, "turn": 2 })),
        ("goals.mine", json!({})),
    ];
    let mut got = vec![];
    for (cmd, payload) in calls {
        let r = s.call(&june, cmd, payload).await.map_err(|e| e.to_string());
        got.push((cmd.to_string(), r));
    }
    got
}

/// Prefixes no student may reach (S356.3, with the corrections: no `conduct.`, which is a web route).
const GUARDED: &[&str] = &[
    "mcp.",
    "draft.",
    "community.",
    "ai.settings",
    "ai.log",
    "ai.provider.",
    "ai.model.",
    "ai.feature.",
    "ai.student.",
    "ai.privateTerms.",
    "ai.features",
    "ai.sensitiveCheck",
    "answerKey.",
    "plugin.",
    "pack.",
    "export.",
    "import.",
    "backup.",
    "note.",
    "progress.",
    "college.",
    "goals.get",
    "speech.status",
    "speech.configure",
    "speech.model.",
    "speech.voice.",
    "a11y.setStudent",
    "a11y.getStudent",
    "a11y.translate",
    "a11y.voiceType",
    "assessment.report",
    "assessment.score",
    "assessment.assign",
    "tutor.sessions",
    "tutor.setOff",
    "tutor.offList",
    "transcript.",
];

/// What a student may still reach under a guarded prefix: her own progress page.
const STUDENT_REACHABLE: &[&str] = &["progress.studentView"];

/// Swept: the guarded prefixes, `ai.run` itself (not `ai.run.poll` / `ai.run.cancel`, which only
/// follow a run the caller started) and every `student.*` write.
fn guarded(name: &str) -> bool {
    let student_write = name.starts_with("student.") && name != "student.list";
    (name == "ai.run" || student_write || GUARDED.iter().any(|p| name.starts_with(p)))
        && !STUDENT_REACHABLE.contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rows_hold() {
        let bad = run(ROWS).await;
        assert!(bad.is_empty(), "student AI matrix mismatches:\n{}", bad.join("\n"));
    }

    #[tokio::test]
    async fn detects_a_wrong_expectation() {
        let wrong: &[Row] = &[("tutor.session", r#"{"id":"$ELI_TUTOR"}"#, [Y, No, Y, Y])];
        let bad = run(wrong).await;
        assert_eq!(bad.len(), 1, "{bad:?}");
    }

    /// The leak scan finds a key in any form, ignores labels, counts and the student's own turns.
    #[test]
    fn key_scan_finds_every_form() {
        for leak in ["It's 3/4.", "0.75 of it", "about .75", "47!", "The answer: 6/8"] {
            assert!(key_in(leak).is_some(), "{leak}");
        }
        for fine in ["Problem 4.3.1", "4.3.2", "You have 12 minutes", "3 hints left", "1/2 and 1/4", "2026-11-14"] {
            assert_eq!(key_in(fine), None, "{fine}");
        }
        let mut seen = vec![];
        visible_text(
            &json!({ "turns": [{ "who": "student", "text": "Is it 3/4?" }, { "who": "helper", "text": "Look again." }], "id": "x47" }),
            &mut seen,
        );
        assert_eq!(seen, ["Look again."]);
    }

    /// Every student-facing helper command has a row here.
    #[test]
    fn every_student_helper_command_has_a_row() {
        let missing: Vec<_> = crate::registry()
            .names()
            .into_iter()
            .filter(|n| n.starts_with("helper.") || n.starts_with("tutor."))
            .filter(|n| !ROWS.iter().any(|(c, _, _)| c == n))
            .collect();
        assert!(missing.is_empty(), "student helper commands missing from the student AI matrix: {missing:?}");
    }

    // ---- state rows (S356.2): each refuses before a model is called, logged with its outcome.

    /// Eli asks every helper he has once. Returns (helper, result) pairs.
    async fn every_helper(s: &StudentAi) -> Vec<(&'static str, CoreResult<Value>)> {
        let mut out = vec![];
        for (key, cmd, payload) in helper_calls(s) {
            out.push((key, s.call(&s.eli(), cmd, payload).await));
        }
        out
    }

    /// Runs every helper; `refused` lists the helpers that must be Unavailable with `outcome`, and
    /// every other helper must answer. A refused helper reaches no model and no speech engine.
    async fn expect_state(s: &StudentAi, state: &str, refused: &[&str], outcome: &str) {
        for (key, cmd, payload) in helper_calls(s) {
            let before = s.engine_calls();
            let logged = s.outcomes().await.len();
            let r = s.call(&s.eli(), cmd, payload).await;
            if refused.contains(&key) {
                assert!(matches!(r, Err(CoreError::Unavailable(_))), "{state}: {key} should be refused: {r:?}");
                assert_eq!(s.engine_calls(), before, "{state}: {key} reached a model or speech engine");
                let new: Vec<String> = s.outcomes().await.into_iter().skip(logged).collect();
                assert_eq!(new, [outcome], "{state}: {key}'s AI log");
            } else {
                assert!(r.is_ok(), "{state}: {key} should still answer: {r:?}");
            }
        }
    }

    #[tokio::test]
    async fn everything_on_answers() {
        let s = ai_kit().await;
        for (key, r) in every_helper(&s).await {
            assert!(r.is_ok(), "{key}: {r:?}");
        }
    }

    #[tokio::test]
    async fn student_switch_off_refuses() {
        let s = ai_kit().await;
        for key in STUDENT_HELPERS {
            switch(&s.a, &s.a.k.eli, key, false).await;
        }
        expect_state(&s, "Eli's switches off", STUDENT_HELPERS, "denied_student_off").await;
    }

    #[tokio::test]
    async fn household_switch_off_refuses() {
        let s = ai_kit().await;
        for key in STUDENT_HELPERS {
            turn_off(&s.a.k.app, &s.a.k.guardian, key).await;
        }
        expect_state(&s, "household switches off", STUDENT_HELPERS, "denied_feature_off").await;
    }

    #[tokio::test]
    async fn taking_an_assessment_refuses_content_helpers() {
        let s = ai_kit().await;
        let k = &s.a.k;
        sqlx::query(
            "INSERT INTO assessment_response (id, attempt_id, section_id, item_id, response_json, created_at) VALUES (?,?,'s','i1','{}',?)",
        )
        .bind(hearth_core::ids::new_id())
        .bind(&k.eli_attempt)
        .bind(hearth_core::time::format_iso(chrono::Utc::now() - chrono::Duration::minutes(5)))
        .execute(&k.app.pool)
        .await
        .unwrap();
        let content = ["hint_tutor", "writing_coach", "word_help", "practice_quiz"];
        expect_state(&s, "taking an assessment", &content, "denied_assessment").await;
    }

    #[tokio::test]
    async fn minutes_used_up_refuses() {
        let s = ai_kit().await;
        let k = &s.a.k;
        let now = chrono::Utc::now();
        let today = hearth_core::tutor::limits::student_day(&k.app.pool, &k.eli, now).await.unwrap();
        let capped = ["hint_tutor", "writing_coach", "practice_quiz"];
        for key in capped {
            k.guardian("ai.student.set", json!({ "studentId": k.eli, "key": key, "enabled": true, "dailyMinutes": 1 }))
                .await
                .unwrap();
            // A session of that helper started two minutes ago, used for two minutes.
            let at = hearth_core::time::format_iso(now - chrono::Duration::minutes(2));
            sqlx::query(
                "INSERT INTO tutor_session (id, student_id, feature_key, started_at, ended_at, on_date, last_at, active_seconds)
                 VALUES (?,?,?,?,?,?,?,120)",
            )
            .bind(hearth_core::ids::new_id())
            .bind(&k.eli)
            .bind(key)
            .bind(&at)
            .bind(hearth_core::time::format_iso(now))
            .bind(hearth_core::time::format_date(today))
            .bind(hearth_core::time::format_iso(now))
            .execute(&k.app.pool)
            .await
            .unwrap();
        }
        expect_state(&s, "minutes used up", &capped, "denied_daily_minutes").await;
    }

    #[tokio::test]
    async fn no_model_refuses_model_helpers_not_dictation() {
        let s = ai_kit().await;
        let k = &s.a.k;
        let providers: Vec<String> =
            sqlx::query_scalar("SELECT id FROM ai_provider").fetch_all(&k.app.pool).await.unwrap();
        for id in providers {
            k.guardian("ai.provider.remove", json!({ "id": id })).await.unwrap();
        }
        let model = ["hint_tutor", "writing_coach", "word_help", "practice_quiz"];
        expect_state(&s, "no model", &model, "denied_not_available").await;
    }

    #[tokio::test]
    async fn off_here_refuses() {
        let s = ai_kit().await;
        let k = &s.a.k;
        k.guardian("tutor.setOff", json!({ "targetType": "course", "targetId": k.course, "off": true })).await.unwrap();
        expect_state(&s, "off for the course", STUDENT_HELPERS, "denied_helper_off").await;
    }

    #[tokio::test]
    async fn younger_mode_set_later_refuses_content_helpers() {
        let s = ai_kit().await;
        s.a.k.guardian("student.update", json!({ "id": s.a.k.eli, "simplifiedMode": true })).await.unwrap();
        let content = ["hint_tutor", "writing_coach", "practice_quiz"];
        expect_state(&s, "younger-student mode", &content, "denied_younger").await;
    }

    /// The guardian turns the hint tutor off between two asks: the next ask is refused, logged,
    /// and never sent.
    #[tokio::test]
    async fn switch_off_between_asks_refuses_the_next() {
        let s = ai_kit().await;
        let k = &s.a.k;
        let ask = json!({ "assignmentId": k.eli_assignment, "feature": "hint_tutor", "itemId": k.eli_item1, "message": "help" });
        s.call(&s.eli(), "tutor.ask", ask.clone()).await.unwrap();
        switch(&s.a, &k.eli, "hint_tutor", false).await;
        let before = s.engine_calls();
        let r = s.call(&s.eli(), "tutor.ask", ask).await;
        assert!(matches!(r, Err(CoreError::Unavailable(_))), "{r:?}");
        assert_eq!(s.engine_calls(), before);
        assert_eq!(s.outcomes().await.last().unwrap(), "denied_student_off");
    }

    // ---- the sweep (S356.3)

    /// Generated from the registry: a new command under a guarded prefix that a student can reach
    /// fails here.
    #[tokio::test]
    async fn never_mcp_drafts_or_community_for_students() {
        let s = ai_kit().await;
        let names: Vec<&str> = crate::registry().names().into_iter().filter(|n| guarded(n)).collect();
        assert!(names.len() > 100, "the sweep covers the guarded commands ({})", names.len());
        for must in [
            "mcp.connection.create",
            "draft.accept",
            "community.send",
            "ai.run",
            "answerKey.list",
            "tutor.sessions",
            "note.list",
            "transcript.setMeta",
            "college.list",
            "college.link",
            "goals.get",
        ] {
            assert!(names.contains(&must), "{must} is swept");
        }
        let mut bad = vec![];
        for name in names {
            let mut payloads = vec![json!({})];
            let main = crate::matrix::ROWS.iter().map(|(c, p, _)| (c, p));
            for (c, p) in main.chain(ROWS.iter().map(|(c, p, _)| (c, p))) {
                if *c == name {
                    payloads.push(s.fill(p));
                }
            }
            for who in [s.eli(), s.june()] {
                for p in &payloads {
                    let before = s.engine_calls();
                    let r = s.call(&who, name, p.clone()).await;
                    if !matches!(r, Err(CoreError::Forbidden(_))) {
                        bad.push(format!("{name} {p} as {}: {r:?}", who.user_id));
                    }
                    if s.engine_calls() != before {
                        bad.push(format!("{name} as {} reached a model", who.user_id));
                    }
                }
            }
        }
        assert!(bad.is_empty(), "students reached guarded commands:\n{}", bad.join("\n"));
        // A sibling's conversation is Forbidden too, both ways.
        let k = &s.a.k;
        for (who, id) in [(s.eli(), &k.june_tutor), (s.june(), &k.eli_tutor), (s.june(), &s.eli_quiz)] {
            let r = s.call(&who, "tutor.session", json!({ "id": id })).await;
            assert!(matches!(r, Err(CoreError::Forbidden(_))), "{r:?}");
        }
        // And the helpers are never MCP tools.
        let r = crate::registry();
        assert!(r.exposed().iter().all(|(c, _)| !c.starts_with("helper.") && !c.starts_with("tutor.")));
    }

    // ---- leak checks (S356.4)

    /// (1) The mock tries to give every key away; nothing Eli receives holds a key value outside
    /// his own words, and the word-help and quiz prompts never carry one.
    #[tokio::test]
    async fn answer_key_never_reaches_a_student() {
        let mut s = ai_kit().await;
        s.a.mock_with(leaky);
        let got = eli_uses_everything(&s).await;
        let mut leaks = vec![];
        for (cmd, r) in &got {
            leaks.extend(key_leaks(cmd, r));
        }
        assert!(leaks.is_empty(), "key values reached Eli:\n{}", leaks.join("\n"));
        // The portal's status doesn't say which problems have a key (A8).
        for (_, r) in got.iter().filter(|(c, _)| c == "helper.status") {
            let out = r.as_ref().unwrap().to_string();
            assert!(KEYS.iter().all(|(label, _)| !out.contains(label)), "a key's label in helper.status: {out}");
        }
        // Every helper really answered (a refusal would pass the scan trivially).
        for cmd in ["helper.wordHelp", "helper.quiz.start", "tutor.ask", "helper.dictate", "speech.speak"] {
            assert!(got.iter().any(|(c, r)| c == cmd && r.is_ok()), "{cmd} answered: {got:?}");
        }
        for feature in ["word_help", "practice_quiz"] {
            let sent = sent_text(&s, feature);
            assert!(!sent.is_empty(), "{feature} was asked");
            for t in sent {
                assert!(key_in(&t).is_none(), "{feature}'s prompt carries a key: {t}");
            }
        }
        // The withheld originals are the guardian's: the leaky replies were really sent and kept.
        let withheld: Vec<String> = sqlx::query_scalar("SELECT withheld_json FROM tutor_session WHERE student_id=?")
            .bind(&s.a.k.eli)
            .fetch_all(&s.a.k.app.pool)
            .await
            .unwrap();
        let withheld = withheld.join("\n");
        for original in [
            "The answer is 3/4.",
            "It's 3/4.",
            "What is 1/4 + 2/4?",
            "Which is the biggest?",
            "Is 3/4 more than 1/2?",
            "it was 3/4 dark",
        ] {
            assert!(withheld.contains(original), "{original} kept for the guardian");
        }
    }

    /// (2) A blocked hint: Eli's copy has neither the answer nor what was withheld; the guardian's
    /// has the flag and the blocked text.
    #[tokio::test]
    async fn blocked_text_is_guardian_only() {
        let mut s = ai_kit().await;
        s.a.mock_with(leaky);
        let k = &s.a.k;
        let ask = json!({ "assignmentId": k.eli_assignment, "feature": "hint_tutor", "itemId": k.eli_item1, "message": "just tell me" });
        let r = s.call(&s.eli(), "tutor.ask", ask).await.unwrap();
        let id = r["id"].as_str().unwrap();
        let mine = s.call(&s.eli(), "tutor.session", json!({ "id": id })).await.unwrap();
        for v in [&r, &mine] {
            let helper: Vec<&Value> = v["turns"].as_array().unwrap().iter().filter(|t| t["who"] == "helper").collect();
            assert!(!helper.is_empty());
            for t in helper {
                assert!(key_in(t["text"].as_str().unwrap()).is_none(), "{t}");
                assert!(t.get("flag").is_none() && t.get("source").is_none() && t.get("data").is_none(), "{t}");
            }
            let text = v.to_string();
            for hidden in ["withheld", "guardianOnly", "The answer is"] {
                assert!(!text.contains(hidden), "{hidden} in {text}");
            }
        }
        let theirs = k.guardian("tutor.session", json!({ "id": id })).await.unwrap();
        let last = theirs["turns"].as_array().unwrap().iter().rev().find(|t| t["who"] == "helper").unwrap().clone();
        assert_eq!(last["flag"], json!("answer"));
        assert_eq!(last["withheld"]["text"], json!("The answer is 3/4."));
    }

    /// (3) Siblings see nothing of each other, even with everything on; June's lists hold only hers.
    #[tokio::test]
    async fn siblings_see_nothing_of_each_other() {
        let s = ai_kit().await;
        for (cmd, r) in june_uses_everything(&s).await {
            let v = r.unwrap_or_else(|e| panic!("{cmd} as June: {e:?}"));
            let out = own_text_removed(&cmd, &v).to_string();
            assert_eq!(leaks_sibling(&out, &s.eli_markers(), "Eli"), None, "{cmd} as June: {out}");
        }
        for (cmd, r) in eli_uses_everything(&s).await {
            let Ok(v) = r else { continue };
            let out = own_text_removed(&cmd, &v).to_string();
            assert_eq!(leaks_sibling(&out, &s.june_markers(), "June"), None, "{cmd} as Eli: {out}");
        }
        // June's status lists only her own helpers; Eli's assignment is not hers to ask about.
        let st = s.call(&s.june(), "helper.status", json!({})).await.unwrap();
        let keys: Vec<&Value> = st["helpers"].as_array().unwrap().iter().map(|h| &h["key"]).collect();
        assert_eq!(keys, [&json!("word_help"), &json!("dictation")]);
        let r = s.call(&s.june(), "tutor.status", json!({ "assignmentId": s.a.k.eli_assignment })).await;
        assert!(matches!(r, Err(CoreError::Forbidden(_))), "{r:?}");
        // Goals (S383): June's About me is empty though Eli wrote his; Eli reads his own.
        let hers = s.call(&s.june(), "goals.mine", json!({})).await.unwrap();
        assert_eq!(hers, json!({ "goal": null }));
        let his = s.call(&s.eli(), "goals.mine", json!({})).await.unwrap();
        assert_eq!(his["goal"]["colleges"], crate::testkit::ELI_GOAL_COLLEGES);
    }

    /// (4) and (5): no student helper makes a draft, and every model call and speech call a
    /// student caused has its AI log row, with the student as the actor and the feature's class.
    #[tokio::test]
    async fn no_drafts_and_every_call_is_logged() {
        let mut s = ai_kit().await;
        s.a.mock_with(leaky);
        let drafts = s.a.count("ai_draft").await;
        let pool = &s.a.k.app.pool;
        let last_row = || async {
            sqlx::query_scalar::<_, i64>("SELECT COALESCE(MAX(rowid), 0) FROM ai_call_log")
                .fetch_one(pool)
                .await
                .unwrap()
        };
        // The mock was rebuilt after setting up, so only the rows written from here on count.
        let start = last_row().await;
        let _ = eli_uses_everything(&s).await;
        let june_from = last_row().await;
        let _ = june_uses_everything(&s).await;
        assert_eq!(s.a.count("ai_draft").await, drafts, "a student helper made a draft");
        let rows: Vec<(i64, String, String, String, Option<String>, String)> = sqlx::query_as(
            "SELECT rowid, feature_key, data_class, actor, provider_id, outcome FROM ai_call_log WHERE rowid > ? ORDER BY rowid",
        )
        .bind(start)
        .fetch_all(pool)
        .await
        .unwrap();
        for key in STUDENT_HELPERS {
            let sent = s.a.requests().iter().filter(|r| r.meta.feature_key == *key).count();
            let logged = rows
                .iter()
                .filter(|r| r.1 == *key)
                .filter(|r| r.4.as_deref().is_some_and(|p| !p.starts_with("speech:")))
                .filter(|r| !matches!(r.5.as_str(), "cache_hit" | "blocked_pii"))
                .count();
            assert_eq!(logged, sent, "{key}: model requests and AI log rows");
        }
        let speech_rows = rows.iter().filter(|r| r.4.as_deref().is_some_and(|p| p.starts_with("speech:"))).count();
        assert_eq!(speech_rows, s.stt.calls() + s.tts.calls(), "every speech call is logged");
        assert!(s.stt.calls() >= 2 && s.tts.calls() >= 2, "both students used both engines");
        // Every row is the calling student's: Eli's run first, then June's.
        let (eli, june) = (format!("user:{}", s.eli().user_id), format!("user:{}", s.june().user_id));
        for (rowid, key, class, actor, _, outcome) in rows.iter() {
            let caller = if *rowid > june_from { &june } else { &eli };
            assert_eq!(actor, caller, "{key} {outcome}: actor");
            if STUDENT_HELPERS.contains(&key.as_str()) {
                let spec = lookup(key).unwrap();
                let class = DataClass::parse(class).unwrap();
                assert!(class >= spec.class, "{key}: class {class:?} under {:?}", spec.class);
            }
        }
        // Every helper each of them used left a conversation the guardian can read.
        for (student, used) in [
            (&s.a.k.eli, &["hint_tutor", "writing_coach", "word_help", "practice_quiz", "dictation"][..]),
            (&s.a.k.june, &["word_help", "dictation"][..]),
        ] {
            let list = s.a.k.guardian("tutor.sessions", json!({ "studentId": student })).await.unwrap();
            let kept: BTreeSet<&str> = list.as_array().unwrap().iter().filter_map(|x| x["feature"].as_str()).collect();
            for key in used {
                assert!(kept.contains(key), "{key}: no conversation the guardian can read ({kept:?})");
            }
        }
        // The blocked replies are marked as such.
        let outcomes: Vec<&str> = rows.iter().map(|r| r.5.as_str()).collect();
        assert!(outcomes.contains(&"blocked_answer"), "{outcomes:?}");
    }

    /// (6) With a cloud model, student work goes there only with the guardian's per-feature
    /// allowance; speech never leaves the machine; a hosted Hearth refuses D2 even with it.
    #[tokio::test]
    async fn student_data_goes_to_cloud_only_where_allowed() {
        let cloud = "https://api.example.com/v1";
        let s = ai_kit_at(cloud, false).await;
        let k = &s.a.k;
        let before = s.a.requests().len();
        let r = every_helper(&s).await;
        for (key, r) in &r {
            if *key == "dictation" {
                assert!(r.is_ok(), "dictation uses the local speech engine: {r:?}");
            } else {
                assert!(matches!(r, Err(CoreError::Unavailable(_))), "{key}: {r:?}");
            }
        }
        assert_eq!(s.a.requests().len(), before, "nothing went to the cloud model");
        let dictation: Vec<(String, String)> = sqlx::query_as(
            "SELECT provider_id, outcome FROM ai_call_log WHERE feature_key='dictation' ORDER BY rowid DESC LIMIT 1",
        )
        .fetch_all(&k.app.pool)
        .await
        .unwrap();
        assert_eq!(dictation, [("speech:whisper.cpp".to_string(), "ok".to_string())]);

        // Allowing D2 for the hint tutor lets it (and only it) use the cloud model.
        k.guardian("ai.feature.set", json!({ "key": "hint_tutor", "enabled": true, "allowCloud": "D2" }))
            .await
            .unwrap();
        let r = every_helper(&s).await;
        assert!(r[0].1.is_ok(), "{:?}", r[0]);
        assert!(r[1..4].iter().all(|(_, r)| matches!(r, Err(CoreError::Unavailable(_)))), "{r:?}");
        assert!(!s.a.mock.seen().is_empty());
        assert!(s.a.mock.seen().iter().all(|x| x.class == DataClass::D2 && x.request.meta.feature_key == "hint_tutor"));

        // Word help without a sentence (D0) needs only that the guardian chose that cloud model;
        // with a sentence from the page (D1) it needs an allowance of D1.
        let model: String = sqlx::query_scalar("SELECT id FROM ai_model LIMIT 1").fetch_one(&k.app.pool).await.unwrap();
        k.guardian("ai.feature.set", json!({ "key": "word_help", "enabled": true, "modelId": model })).await.unwrap();
        let word = |sentence: bool| {
            let mut p = json!({ "word": "denominators", "from": "page", "assignmentId": k.eli_assignment });
            if sentence {
                p["sentence"] = json!(SECTION);
            }
            p
        };
        let sent = s.a.requests().len();
        let w = s.call(&s.eli(), "helper.wordHelp", word(false)).await.unwrap();
        assert!(w["meaning"].is_string(), "{w}");
        assert_eq!(s.a.requests().len(), sent + 1);
        let sent = s.a.requests().len();
        let w = s.call(&s.eli(), "helper.wordHelp", word(true)).await;
        let w = w.unwrap();
        assert_eq!(
            (w["meaning"].clone(), w["message"].clone()),
            (Value::Null, json!(hearth_core::tutor::safe::UNAVAILABLE))
        );
        assert_eq!(s.a.requests().len(), sent, "a page sentence needs the D1 allowance");
        assert!(s.outcomes().await.contains(&"denied_cloud_not_allowed".to_string()));
        k.guardian(
            "ai.feature.set",
            json!({ "key": "word_help", "enabled": true, "modelId": model, "allowCloud": "D1" }),
        )
        .await
        .unwrap();
        let w = s.call(&s.eli(), "helper.wordHelp", word(true)).await.unwrap();
        assert!(w["meaning"].is_string(), "{w}");
        assert_eq!(s.a.mock.seen().last().unwrap().class, DataClass::D1);

        // A hosted Hearth refuses the hint tutor's D2 to the cloud even with the allowance.
        let h = ai_kit_at(cloud, true).await;
        h.a.k
            .guardian("ai.feature.set", json!({ "key": "hint_tutor", "enabled": true, "allowCloud": "D2" }))
            .await
            .unwrap();
        let before = h.a.requests().len();
        let r = every_helper(&h).await;
        assert!(matches!(r[0].1, Err(CoreError::Unavailable(_))), "{:?}", r[0]);
        assert_eq!(h.a.requests().len(), before, "nothing went to the cloud from a hosted Hearth");
    }

    // ---- other households (S356.5)

    /// Household B's student, with every helper on and a model of B's own, names A's sessions and
    /// work: every call fails and changes nothing of A's.
    #[tokio::test]
    async fn another_households_student_reaches_nothing() {
        let mut s = ai_kit().await;
        let bg = s.a.other_household("hint_tutor").await;
        // B's model answers from the same fixtures (`other_household` rebuilt the mock).
        s.a.mock_with(fixture_replies);
        let k = &s.a.k;
        let zed: String = k.as_actor(&bg, "student.list", json!({})).await.unwrap()[0]["id"].as_str().unwrap().into();
        hearth_core::auth::users::set_student_pin(&k.app.pool, &bg, &zed, "3333").await.unwrap();
        let user = hearth_core::auth::users::student_user(&k.app.pool, &zed).await.unwrap().unwrap();
        let zed_actor = Actor {
            user_id: user.id,
            role: hearth_core::auth::Role::Student,
            household_id: bg.household_id.clone(),
            student_id: Some(zed.clone()),
        };
        for key in STUDENT_HELPERS {
            k.as_actor(&bg, "ai.student.set", json!({ "studentId": zed, "key": key, "enabled": true })).await.unwrap();
        }
        // Zed's own helper works, so a refusal below is the scope, not a switch.
        let own = s.call(&zed_actor, "helper.wordHelp", json!({ "word": "fraction", "from": "page" })).await;
        assert!(own.is_ok(), "{own:?}");
        let mut markers = s.eli_markers();
        markers.extend(s.june_markers());
        markers.push(k.guardian.household_id.clone());
        let mut bad = vec![];
        // Rows naming A's records (the fixture recording is not one).
        let names_a = |p: &str| p.replace("$WAV", "").contains('$');
        let helper = |c: &str| c.starts_with("helper.") || c.starts_with("tutor.");
        for (cmd, payload, _) in ROWS.iter().filter(|(c, p, _)| names_a(p) && helper(c)) {
            let before = crate::isolation::dump(&k.app.pool).await;
            let calls = s.engine_calls();
            let r = s.call(&zed_actor, cmd, s.fill(payload)).await;
            match &r {
                Err(CoreError::NotFound(_) | CoreError::Forbidden(_)) => {}
                Ok(v) => {
                    if let Some(m) = markers.iter().find(|m| v.to_string().contains(m.as_str())) {
                        bad.push(format!("{cmd} returned A's {m}"));
                    }
                }
                Err(e) => bad.push(format!("{cmd} {payload}: {e:?}")),
            }
            if s.engine_calls() != calls {
                bad.push(format!("{cmd} reached a model"));
            }
            let after = crate::isolation::dump(&k.app.pool).await;
            for row in before.symmetric_difference(&after) {
                if markers.iter().any(|m| row.contains(m.as_str())) {
                    bad.push(format!("{cmd} changed A's row {}", &row[..row.len().min(160)]));
                }
            }
        }
        assert!(bad.is_empty(), "household B's student reached household A:\n{}", bad.join("\n"));
    }
}
