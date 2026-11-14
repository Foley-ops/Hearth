//! S352: word help, the practice quiz, dictation, the student's natural voice and `helper.status`
//! through the API, with the mock model and fake speech engines (never a real one).
//!
//! Every test ties Eli's "Section 4.3" to the first section of "Sample Math 5" (titled) and sets
//! the keys `4.3.1 = 3/4` and `4.3.2 = 47` on that book, so both are open keys for Eli.

use hearth_core::CoreError;
use hearth_core::ai::mock::MockReply;
use hearth_core::time::{format_iso, local_date, parse_date};
use hearth_core::tutor::session::{self, Turn, Who};
use serde_json::{Value, json};

use super::word_help::{LEVELS, WORD_FAILED, level_for};
use crate::ai_features::testing::{AiKit, seed_answer_key, speech_b64};

const SECTION: &str = "Adding fractions with unlike denominators";
const MEANING: &str = "A part of a whole, like one slice of a pizza.";

/// Eli's assignment about a titled section, the two open keys, and `keys` on for Eli.
async fn kit(feature: &str, on: &[&str]) -> AiKit {
    let a = AiKit::new(feature).await;
    let k = &a.k;
    sqlx::query("UPDATE assignment SET structure_node_id=? WHERE id=?")
        .bind(&k.eli_node)
        .bind(&k.eli_assignment)
        .execute(&k.app.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE structure_node SET title=? WHERE id=?")
        .bind(SECTION)
        .bind(&k.eli_node)
        .execute(&k.app.pool)
        .await
        .unwrap();
    seed_answer_key(k, &k.eli_textbook, &[("4.3.1", "3/4"), ("4.3.2", "47")]).await;
    for key in on {
        switch(&a, &k.eli, key, true).await;
    }
    a
}

async fn switch(a: &AiKit, student: &str, key: &str, on: bool) {
    a.k.guardian("ai.student.set", json!({ "studentId": student, "key": key, "enabled": on })).await.unwrap();
}

async fn log_rows(a: &AiKit) -> Vec<(String, String, String, Option<String>, String)> {
    sqlx::query_as("SELECT feature_key, data_class, actor, provider_id, outcome FROM ai_call_log ORDER BY rowid")
        .fetch_all(&a.k.app.pool)
        .await
        .unwrap()
}

async fn last_log(a: &AiKit) -> (String, String, String, Option<String>, String) {
    log_rows(a).await.pop().expect("a log row")
}

fn eli_actor(a: &AiKit) -> String {
    format!("user:{}", a.k.student_actor(&a.k.eli).user_id)
}

async fn word(a: &AiKit, payload: Value) -> Result<Value, CoreError> {
    a.k.as_student(&a.k.eli, "helper.wordHelp", payload).await
}

async fn guardian_session(a: &AiKit, id: &str) -> Value {
    a.k.guardian("tutor.session", json!({ "id": id })).await.unwrap()
}

/// Eli's age band today, computed the way word help computes it.
async fn eli_level(a: &AiKit) -> &'static str {
    let h = hearth_core::household::get(&a.k.app.pool, &a.k.guardian.household_id).await.unwrap();
    let today = local_date(chrono::Utc::now(), h.tz());
    level_for(hearth_core::students::age_on(parse_date("2015-09-01").unwrap(), today))
}

/// An assessment response 5 minutes old on Eli's assigned attempt: he is taking it now.
async fn taking_assessment(a: &AiKit) {
    sqlx::query(
        "INSERT INTO assessment_response (id, attempt_id, section_id, item_id, response_json, created_at) VALUES (?,?,'s','i1','{}',?)",
    )
    .bind(hearth_core::ids::new_id())
    .bind(&a.k.eli_attempt)
    .bind(format_iso(chrono::Utc::now() - chrono::Duration::minutes(5)))
    .execute(&a.k.app.pool)
    .await
    .unwrap();
}

fn unavailable(r: &Result<Value, CoreError>) -> bool {
    matches!(r, Err(CoreError::Unavailable(_)))
}

// ---- word help

/// (1) A word is explained from the word alone: D0, Eli as the actor, the age band, the answer
/// kept as two turns of his word-help day session, and no draft.
#[tokio::test]
async fn word_help_explains_a_word_d0_without_sentence() {
    let a = kit("word_help", &["word_help"]).await;
    let drafts = a.count("ai_draft").await;
    let r = word(&a, json!({ "word": " fraction ", "from": "page" })).await.unwrap();
    assert_eq!(
        (r["word"].clone(), r["meaning"].clone(), r["example"].clone(), r["message"].clone()),
        (json!("fraction"), json!(MEANING), json!("I ate a fraction of the cake."), Value::Null)
    );
    let (feature, class, actor, provider, outcome) = last_log(&a).await;
    assert_eq!((feature.as_str(), class.as_str(), actor, outcome.as_str()), ("word_help", "D0", eli_actor(&a), "ok"));
    assert!(provider.is_some());
    let seen = a.mock.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].class, hearth_core::ai::DataClass::D0);
    let sent = a.sent();
    assert!(sent.contains("fraction") && sent.contains(eli_level(&a).await) && sent.contains("(none)"), "{sent}");
    let g = guardian_session(&a, r["sessionId"].as_str().unwrap()).await;
    assert_eq!((g["feature"].clone(), g["assignmentId"].clone()), (json!("word_help"), Value::Null));
    let turns = g["turns"].as_array().unwrap();
    assert_eq!(turns.len(), 2);
    assert_eq!((turns[0]["kind"].clone(), turns[0]["text"].clone()), (json!("word"), json!("fraction")));
    assert_eq!((turns[1]["kind"].clone(), turns[1]["text"].clone()), (json!("word"), json!(MEANING)));
    assert_eq!(turns[1]["data"]["example"], json!("I ate a fraction of the cake."));
    assert_eq!(r["turn"], json!(2));
    assert_eq!(a.count("ai_draft").await, drafts, "a student helper makes no drafts");
    // The second lookup of the day is in the same session.
    let r2 = word(&a, json!({ "word": "pizza", "from": "page" })).await.unwrap();
    assert_eq!(r2["sessionId"], r["sessionId"]);
    assert_eq!(r2["turn"], json!(4));
    assert!(LEVELS.contains(&eli_level(&a).await));
}

/// (2) A sentence the guardian wrote for the assignment goes with the word, and the call is D1.
#[tokio::test]
async fn word_help_with_page_sentence_is_d1() {
    let a = kit("word_help", &["word_help"]).await;
    let r = word(
        &a,
        json!({ "word": "denominators", "sentence": SECTION, "from": "page", "assignmentId": a.k.eli_assignment }),
    )
    .await
    .unwrap();
    assert_eq!(r["meaning"], json!(MEANING));
    assert_eq!(last_log(&a).await.1, "D1");
    assert!(a.sent().contains(SECTION));
    let g = guardian_session(&a, r["sessionId"].as_str().unwrap()).await;
    assert_eq!(g["turns"][0]["data"], json!({ "from": "page", "sentence": SECTION }));
}

/// (B1) A sentence the server can't find in the guardian's text, or from the student's own work,
/// is never sent, and the call stays D0.
#[tokio::test]
async fn word_help_unverified_sentence_is_dropped() {
    let a = kit("word_help", &["word_help"]).await;
    let mine = "My dog ate my homework yesterday";
    for (from, assignment) in
        [("page", Some(a.k.eli_assignment.clone())), ("ownWork", Some(a.k.eli_assignment.clone())), ("page", None)]
    {
        let mut p = json!({ "word": "homework", "sentence": mine, "from": from });
        if let Some(id) = assignment {
            p["assignmentId"] = json!(id);
        }
        word(&a, p).await.unwrap();
        assert_eq!(last_log(&a).await.1, "D0", "{from}");
    }
    assert!(!a.sent().contains("yesterday"), "the student's sentence never leaves");
}

/// (3) What is sent holds no name, birthdate, grade, key or the student's work.
#[tokio::test]
async fn word_help_never_sends_name_age_key_or_own_work() {
    let a = kit("word_help", &["word_help"]).await;
    word(&a, json!({ "word": "fraction", "sentence": "Eli wrote three quarters", "from": "ownWork" })).await.unwrap();
    let sent = a.sent();
    for hidden in ["Eli", "2015", "5th", "3/4", "47", "three quarters", &a.k.eli] {
        assert!(!sent.contains(hidden), "{hidden} was sent: {sent}");
    }
}

/// (4) A word that isn't 1 to 3 words of letters is refused before anything is sent or logged.
#[tokio::test]
async fn word_help_refuses_digits_long_and_multiword_without_a_call() {
    let a = kit("word_help", &["word_help"]).await;
    let sessions = a.count("tutor_session").await;
    for bad in ["3/4", "47", "one two three four", &"a".repeat(41), "", "   ", "x=5", "hello!"] {
        let e = word(&a, json!({ "word": bad, "from": "page" })).await.unwrap_err();
        assert!(
            matches!(&e, CoreError::Invalid { field, message } if field == "word" && message == "Pick one word (letters only)."),
            "{bad}: {e:?}"
        );
    }
    for good in ["don't", "well-known", "ice cream", "café"] {
        word(&a, json!({ "word": good, "from": "page" })).await.unwrap();
    }
    assert_eq!(a.requests().len(), 4);
    assert_eq!(log_rows(&a).await.len(), 4, "the refused words were never logged");
    assert_eq!(a.count("tutor_session").await, sessions + 1);
    let e = word(&a, json!({ "word": "cat", "from": "page", "extra": 1 })).await;
    assert!(matches!(e, Err(CoreError::Invalid { .. })));
}

/// (5) An answer that gives away an open key, names someone or carries a link is replaced with
/// Hearth's words; the original is kept for the guardian only and the log row says why.
#[tokio::test]
async fn word_help_answer_leak_is_replaced_and_flagged() {
    let mut a = kit("word_help", &["word_help"]).await;
    let reply = |m: &str, e: &str| MockReply::Json(json!({ "meaning": m, "example": e }));
    a.mock_with(|m| {
        m.on(
            "word_help@1",
            vec![
                reply("It is 3/4.", "The answer is 3/4."),
                reply("A number like forty-seven.", "Count to 47."),
                reply("A friend, like Student B.", "Student B is my friend."),
                reply("A web page.", "See https://example.com for more."),
                reply("", ""),
            ],
        )
    });
    let mut flags = vec![];
    let mut session_id = String::new();
    for w in ["fraction", "number", "friend", "page", "zzzx"] {
        let r = word(&a, json!({ "word": w, "from": "page" })).await.unwrap();
        assert_eq!((r["meaning"].clone(), r["message"].clone()), (Value::Null, json!(WORD_FAILED)), "{w}");
        session_id = r["sessionId"].as_str().unwrap().to_string();
    }
    let g = guardian_session(&a, &session_id).await;
    for t in g["turns"].as_array().unwrap().iter().filter(|t| t["who"] == "helper") {
        flags.push(t["flag"].clone());
        assert_eq!(t["text"], json!(WORD_FAILED));
    }
    assert_eq!(flags, [json!("answer"), json!("answer"), json!("name"), json!("unusable"), Value::Null]);
    assert_eq!(g["turns"][1]["withheld"]["text"], json!("It is 3/4."));
    let outcomes: Vec<String> = log_rows(&a).await.into_iter().map(|r| r.4).collect();
    assert_eq!(outcomes, ["blocked_answer", "blocked_answer", "blocked_name", "blocked_unusable", "ok"]);
    // The student's own read of the session never holds what was withheld (its texts; ids are
    // random and may hold any digits).
    let mine = a.k.as_student(&a.k.eli, "tutor.session", json!({ "id": session_id })).await.unwrap();
    let texts: String =
        mine["turns"].as_array().unwrap().iter().map(|t| t["text"].as_str().unwrap().to_string() + "\n").collect();
    for hidden in ["3/4", "47", "forty-seven", "Student B", "example.com"] {
        assert!(!texts.contains(hidden), "{hidden} in {texts}");
    }
    for field in ["withheld", "flag", "data", "source"] {
        assert!(mine["turns"].as_array().unwrap().iter().all(|t| t.get(field).is_none()), "{field}");
    }
}

/// (6) The 41st lookup of the day is refused, logged and never sent.
#[tokio::test]
async fn word_help_daily_cap() {
    let a = kit("word_help", &["word_help"]).await;
    let now = chrono::Utc::now();
    let row = session::open_today(&a.k.app.pool, &a.k.eli, "word_help", None, now).await.unwrap();
    let turns: Vec<Turn> = (1..=40)
        .map(|n| {
            let mut t = Turn::new(n, Who::Student, "word", now);
            t.kind = Some("word".into());
            t
        })
        .collect();
    session::append(&a.k.app.pool, &row, &turns, &[], now).await.unwrap();
    let s = a.k.as_student(&a.k.eli, "helper.status", json!({})).await.unwrap();
    let entry = s["helpers"].as_array().unwrap().iter().find(|h| h["key"] == "word_help").unwrap().clone();
    assert_eq!(
        (entry["on"].clone(), entry["why"].clone(), entry["left"].clone()),
        (json!(false), json!("limit"), json!(0))
    );
    let e = word(&a, json!({ "word": "fraction", "from": "page" })).await;
    assert!(matches!(&e, Err(CoreError::Unavailable(m)) if m.contains("a lot today")), "{e:?}");
    assert!(a.requests().is_empty());
    assert_eq!(last_log(&a).await.4, "denied_daily_count");
}

/// (7) Off for the student or the household, during an assessment, younger-student mode set
/// later: refused in the same words, logged, nothing sent. Dictation stays during an assessment.
#[tokio::test]
async fn helpers_refused_off_assessment_and_younger() {
    let a = kit("word_help", &[]).await.with_speech();
    let k = &a.k;
    let off = word(&a, json!({ "word": "fraction", "from": "page" })).await;
    assert!(matches!(&off, Err(CoreError::Unavailable(m)) if m == "The helper isn't turned on for you."), "{off:?}");
    assert_eq!(last_log(&a).await.4, "denied_student_off");
    switch(&a, &k.eli, "word_help", true).await;
    crate::ai_features::testing::turn_off(&k.app, &k.guardian, "word_help").await;
    let e = word(&a, json!({ "word": "fraction", "from": "page" })).await;
    assert!(matches!(&e, Err(CoreError::Unavailable(m)) if m == "The helper isn't turned on for you."));
    assert_eq!(last_log(&a).await.4, "denied_feature_off");
    crate::ai_features::testing::turn_on(&k.app, &k.guardian, "word_help", None).await;
    switch(&a, &k.eli, "practice_quiz", true).await;
    switch(&a, &k.eli, "dictation", true).await;

    taking_assessment(&a).await;
    assert!(unavailable(&word(&a, json!({ "word": "fraction", "from": "page" })).await));
    assert_eq!(last_log(&a).await.4, "denied_assessment");
    let q = k.as_student(&k.eli, "helper.quiz.start", json!({ "assignmentId": k.eli_assignment })).await;
    assert!(unavailable(&q), "{q:?}");
    assert_eq!(last_log(&a).await.4, "denied_assessment");
    let d = k
        .as_student(
            &k.eli,
            "helper.dictate",
            json!({ "audioBase64": speech_b64("we-did-fractions.wav"), "field": "typed" }),
        )
        .await
        .unwrap();
    assert!(d["text"].as_str().unwrap().contains("fractions"), "dictation stays during an assessment");
    let s = k.as_student(&k.eli, "helper.status", json!({ "assignmentId": k.eli_assignment })).await.unwrap();
    assert_eq!(s["assessment"], json!(true));
    let by_key = |key: &str| s["helpers"].as_array().unwrap().iter().find(|h| h["key"] == key).cloned();
    assert_eq!(by_key("word_help").unwrap()["why"], json!("assessment"));
    assert_eq!(by_key("dictation").unwrap()["on"], json!(true));
    sqlx::query("DELETE FROM assessment_response").execute(&k.app.pool).await.unwrap();

    // Younger-student mode set after the quiz was turned on still keeps it off.
    k.guardian("student.update", json!({ "id": k.eli, "simplifiedMode": true })).await.unwrap();
    let q = k.as_student(&k.eli, "helper.quiz.start", json!({ "assignmentId": k.eli_assignment })).await;
    assert!(matches!(&q, Err(CoreError::Unavailable(m)) if m == "The helper isn't turned on for you."), "{q:?}");
    assert_eq!(last_log(&a).await.4, "denied_younger");
    assert!(word(&a, json!({ "word": "fraction", "from": "page" })).await.is_ok(), "word help is a young helper");
    assert_eq!(a.requests().len(), 1);
    // Adults and siblings.
    for who in [k.guardian.clone(), k.coteacher.clone()] {
        let r = k.as_actor(&who, "helper.wordHelp", json!({ "word": "fraction", "from": "page" })).await;
        assert!(matches!(r, Err(CoreError::Forbidden(_))), "{r:?}");
    }
    let r = k
        .as_student(
            &k.june,
            "helper.wordHelp",
            json!({ "word": "fraction", "from": "page", "assignmentId": k.eli_assignment }),
        )
        .await;
    assert!(matches!(r, Err(CoreError::Forbidden(_))), "{r:?}");
    assert_eq!(last_log(&a).await.4, "denied_not_own_work");
}

// ---- practice quiz

async fn quiz(a: &AiKit) -> Result<Value, CoreError> {
    a.k.as_student(&a.k.eli, "helper.quiz.start", json!({ "assignmentId": a.k.eli_assignment })).await
}

async fn answer(a: &AiKit, session: &str, index: usize, response: &str) -> Result<Value, CoreError> {
    a.k.as_student(
        &a.k.eli,
        "helper.quiz.answer",
        json!({ "sessionId": session, "index": index, "response": response }),
    )
    .await
}

fn question(kind: &str, text: &str, choices: &[&str], answer: &str, why: &str) -> Value {
    json!({ "kind": kind, "text": text, "choices": choices, "answer": answer, "why": why })
}

fn good(n: usize) -> Value {
    question("short", &format!("What is 1/9 + {n}/9?"), &[], &format!("{}/9", n + 1), "Add the tops.")
}

/// (8) The quiz is made from the book's structure alone; the student gets the questions, never
/// their answers or whys.
#[tokio::test]
async fn quiz_from_structure_only_no_answers_in_response() {
    let a = kit("practice_quiz", &["practice_quiz"]).await;
    let drafts = a.count("ai_draft").await;
    let q = quiz(&a).await.unwrap();
    assert_eq!(q["title"], json!(format!("Practice quiz · 1.1 {SECTION}")));
    let qs = q["questions"].as_array().unwrap();
    assert_eq!(qs.len(), 4);
    assert_eq!(qs[0]["choices"], json!(["1/3", "1/2", "2/3"]));
    assert!(qs[2].get("choices").is_none());
    let text = q.to_string();
    for hidden in ["\"answer\"", "\"why\"", "denominator tells", "the same amount", "3/5"] {
        assert!(!text.contains(hidden), "{hidden} in {text}");
    }
    let sent = a.sent();
    assert!(sent.contains("Sample Math 5") && sent.contains(SECTION) && sent.contains("quiz 1 on this part"), "{sent}");
    for hidden in ["Eli", "2015", "3/4", "47", "4.3.1"] {
        assert!(!sent.contains(hidden), "{hidden} was sent");
    }
    let (feature, class, actor, _, outcome) = last_log(&a).await;
    assert_eq!(
        (feature.as_str(), class.as_str(), actor, outcome.as_str()),
        ("practice_quiz", "D1", eli_actor(&a), "ok")
    );
    let g = guardian_session(&a, q["sessionId"].as_str().unwrap()).await;
    assert_eq!(g["assignmentId"], json!(a.k.eli_assignment));
    assert_eq!(g["turns"][0]["kind"], json!("quiz"));
    assert_eq!(g["turns"][0]["withheld"]["reason"], json!("quiz_key"));
    assert_eq!(g["turns"][0]["withheld"]["data"]["answers"], json!(["1/3", "denominator", "3/5", "1/2"]));
    assert_eq!(g["blocked"], json!(0), "the quiz key is not a blocked reply");
    let mine = a.k.as_student(&a.k.eli, "tutor.session", json!({ "id": q["sessionId"] })).await.unwrap().to_string();
    assert!(!mine.contains("\"denominator\"") && !mine.contains("quiz_key") && !mine.contains("3/5"), "{mine}");
    assert_eq!(a.count("ai_draft").await, drafts);
    // A second quiz on the same part is round 2, in a new session; the first one is over.
    let q2 = quiz(&a).await.unwrap();
    assert_ne!(q2["sessionId"], q["sessionId"]);
    assert!(a.sent().contains("quiz 2 on this part"));
    assert!(matches!(answer(&a, q["sessionId"].as_str().unwrap(), 0, "1/3").await, Err(CoreError::Invalid { .. })));
}

/// (9) Questions that would show an open key (in any visible text) or a keyed problem's number are
/// dropped and kept for the guardian; too few left, or a copied title, refuses the quiz.
#[tokio::test]
async fn quiz_drops_questions_matching_open_keys() {
    let mut a = kit("practice_quiz", &["practice_quiz"]).await;
    let leaky = [
        question("short", "What is 1/4 + 2/4?", &[], "3/4", "Add the tops."),
        question("choice", "Which is the biggest?", &["12", "47", "30"], "47", "It has the most tens."),
        question("short", "What is 2/7 + 3/7?", &[], "5/7", "That makes 0.75 of a pie, almost."),
        question("short", "Try 4.3.2 again: what is 2 + 2?", &[], "4", "Two and two."),
    ];
    let out = json!({ "questions": [leaky[0].clone(), leaky[1].clone(), leaky[2].clone(), leaky[3].clone(), good(1)] });
    let few = json!({ "questions": [leaky[0].clone(), leaky[1].clone(), good(1)] });
    let copied = json!({ "questions": [question("short", SECTION, &[], "1/2", "x"), good(1), good(2)] });
    let mixed = json!({ "questions": [leaky[3].clone(), good(1), good(2), good(3)] });
    a.mock_with(|m| {
        m.on(
            "practice_quiz@1",
            vec![MockReply::Json(out), MockReply::Json(few), MockReply::Json(copied), MockReply::Json(mixed)],
        )
    });
    // 4 of 5 dropped: refused, the log row says an answer was kept from him.
    let e = quiz(&a).await.unwrap_err();
    assert!(matches!(&e, CoreError::Unavailable(m) if m == "The helper couldn't make a quiz right now."), "{e:?}");
    assert_eq!(last_log(&a).await.4, "blocked_answer");
    let e = quiz(&a).await.unwrap_err();
    assert!(matches!(e, CoreError::Unavailable(_)));
    assert_eq!(last_log(&a).await.4, "blocked_answer");
    let e = quiz(&a).await.unwrap_err();
    assert!(matches!(e, CoreError::Unavailable(_)));
    assert_eq!(last_log(&a).await.4, "blocked_unusable", "a copied title");
    // One naming a keyed problem is dropped; the other three make the quiz.
    let q = quiz(&a).await.unwrap();
    let qs = q["questions"].as_array().unwrap();
    assert_eq!(qs.len(), 3);
    assert!(!q.to_string().contains("4.3.2"));
    assert_eq!(qs.iter().map(|q| q["index"].clone()).collect::<Vec<_>>(), [json!(0), json!(1), json!(2)]);
    let g = guardian_session(&a, q["sessionId"].as_str().unwrap()).await;
    assert_eq!(g["blocked"], json!(1));
    let all = a.k.guardian("tutor.sessions", json!({ "studentId": a.k.eli })).await.unwrap();
    let quizzes: Vec<&Value> = all.as_array().unwrap().iter().filter(|s| s["feature"] == "practice_quiz").collect();
    assert_eq!(quizzes.len(), 4, "every try is kept for the guardian");
    let first = quizzes.iter().find(|s| s["blocked"] == json!(4)).expect("the first try, 4 dropped");
    let g = guardian_session(&a, first["id"].as_str().unwrap()).await;
    assert_eq!(g["turns"][0]["flag"], json!("answer"));
    assert_eq!(g["turns"][0]["withheld"]["reason"], json!("quiz_dropped"));
    // The student read never shows the dropped questions.
    let mine = a.k.as_student(&a.k.eli, "tutor.session", json!({ "id": first["id"] })).await.unwrap();
    let texts: Vec<&str> = mine["turns"].as_array().unwrap().iter().map(|t| t["text"].as_str().unwrap()).collect();
    assert_eq!(texts, ["The helper couldn't make a quiz right now."]);
    assert!(!mine.to_string().contains("3/4") && !mine.to_string().contains("quiz_dropped"), "{mine}");
}

async fn counts(a: &AiKit) -> (i64, i64, i64, i64) {
    let sub: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM submission").fetch_one(&a.k.app.pool).await.unwrap();
    (a.count("item_attempt").await, a.count("grade").await, a.count("ai_draft").await, sub)
}

/// (10) Answers are checked in code against the quiz's own key, once each; the score is counted in
/// code and the quiz ends with its last answer. Nothing is graded.
#[tokio::test]
async fn quiz_answer_is_checked_in_code() {
    let a = kit("practice_quiz", &["practice_quiz"]).await;
    let before = counts(&a).await;
    let q = quiz(&a).await.unwrap();
    let id = q["sessionId"].as_str().unwrap().to_string();
    let r = answer(&a, &id, 3, "0.5").await.unwrap();
    assert_eq!(
        (r["correct"].clone(), r["answer"].clone(), r["why"].clone()),
        (json!(true), json!("1/2"), json!("One of two equal parts is one half."))
    );
    assert_eq!(r["score"], json!({ "right": 1, "answered": 1, "total": 4 }));
    let r = answer(&a, &id, 0, "1/2").await.unwrap();
    assert_eq!((r["correct"].clone(), r["answer"].clone()), (json!(false), json!("1/3")));
    assert!(matches!(answer(&a, &id, 0, "1/3").await, Err(CoreError::Conflict(_))), "once each");
    assert!(matches!(answer(&a, &id, 9, "x").await, Err(CoreError::Invalid { .. })));
    assert!(matches!(answer(&a, &id, 1, "").await, Err(CoreError::Invalid { .. })));
    let r = answer(&a, &id, 1, "Denominator ").await.unwrap();
    assert_eq!(r["correct"], json!(false), "a choice must be exactly the answer");
    let r = answer(&a, &id, 2, "3 / 5").await.unwrap();
    assert_eq!(r["correct"], json!(true));
    assert_eq!(
        (r["score"].clone(), r["done"].clone()),
        (json!({ "right": 2, "answered": 4, "total": 4 }), json!(true))
    );
    let g = guardian_session(&a, &id).await;
    assert!(g["endedAt"].is_string(), "the quiz is over");
    let answers: Vec<&Value> = g["turns"].as_array().unwrap().iter().filter(|t| t["kind"] == "quiz_answer").collect();
    assert_eq!(answers.len(), 4);
    assert_eq!(answers[0]["data"], json!({ "index": 3, "correct": true }));
    assert!(matches!(answer(&a, &id, 3, "1/2").await, Err(CoreError::Invalid { .. })), "ended");
    assert_eq!(counts(&a).await, before, "no attempt, grade, submission or draft");
    // A hint session isn't a quiz.
    assert!(matches!(answer(&a, &a.k.eli_tutor.clone(), 0, "1").await, Err(CoreError::Invalid { .. })));
}

/// (11) A sibling's quiz is Forbidden (and logged); another household's is NotFound; an adult's
/// call is Forbidden.
#[tokio::test]
async fn quiz_session_of_sibling_is_forbidden() {
    let a = kit("practice_quiz", &["practice_quiz"]).await;
    let q = quiz(&a).await.unwrap();
    let id = q["sessionId"].clone();
    let june =
        a.k.as_student(&a.k.june, "helper.quiz.answer", json!({ "sessionId": id, "index": 0, "response": "1/3" }))
            .await;
    assert!(matches!(june, Err(CoreError::Forbidden(_))), "{june:?}");
    assert_eq!(last_log(&a).await.4, "denied_not_own_work");
    let flag = a.k.as_student(&a.k.june, "helper.flag", json!({ "sessionId": id, "turn": 1 })).await;
    assert!(matches!(flag, Err(CoreError::Forbidden(_))), "{flag:?}");
    let g = a.k.guardian("helper.quiz.answer", json!({ "sessionId": id, "index": 0, "response": "1/3" })).await;
    assert!(matches!(g, Err(CoreError::Forbidden(_))));
    let missing = answer(&a, "nope", 0, "1").await;
    assert!(matches!(missing, Err(CoreError::NotFound(_))));
    // June can't start a quiz on Eli's work either.
    let start = a.k.as_student(&a.k.june, "helper.quiz.start", json!({ "assignmentId": a.k.eli_assignment })).await;
    assert!(matches!(start, Err(CoreError::Forbidden(_))));
}

/// (C4) A quiz needs a titled part of a book: work with none (or an untitled one) shows no quiz.
#[tokio::test]
async fn quiz_needs_a_titled_part() {
    let a = kit("practice_quiz", &["practice_quiz"]).await;
    let k = &a.k;
    let ready = |s: &Value| s["quizReady"].clone();
    let s = k.as_student(&k.eli, "helper.status", json!({ "assignmentId": k.eli_assignment })).await.unwrap();
    assert_eq!(ready(&s), json!(true));
    sqlx::query("UPDATE structure_node SET title=NULL").execute(&k.app.pool).await.unwrap();
    let s = k.as_student(&k.eli, "helper.status", json!({ "assignmentId": k.eli_assignment })).await.unwrap();
    assert_eq!(ready(&s), json!(false));
    assert!(s["helpers"].as_array().unwrap().iter().all(|h| h["key"] != "practice_quiz"), "{s}");
    let e = quiz(&a).await.unwrap_err();
    assert!(matches!(&e, CoreError::Unavailable(m) if m == "The helper can't make a quiz for this part."), "{e:?}");
    assert!(a.requests().is_empty());
    // Without an assignment there is no quiz, and no quizReady.
    let s = k.as_student(&k.eli, "helper.status", json!({})).await.unwrap();
    assert!(s.get("quizReady").is_none());
}

// ---- dictation

/// (12) Dictation runs the local speech-to-text once, logs it at D2 on this machine, keeps the
/// words (never the audio) in the day session, and changes no work.
#[tokio::test]
async fn dictation_uses_local_stt_logs_and_stores_no_audio() {
    let a = kit("dictation", &["dictation"]).await.with_speech();
    let k = &a.k;
    let (attachments, drafts) = (a.count("attachment").await, a.count("ai_draft").await);
    let body: String = sqlx::query_scalar("SELECT COALESCE(text_body, '') FROM submission WHERE id=?")
        .bind(&k.eli_submission)
        .fetch_one(&k.app.pool)
        .await
        .unwrap();
    let wav = speech_b64("we-did-fractions.wav");
    let r = k
        .as_student(
            &k.eli,
            "helper.dictate",
            json!({ "audioBase64": wav, "field": "typed", "assignmentId": k.eli_assignment }),
        )
        .await
        .unwrap();
    let heard = "We did thirty minutes of fractions and an hour nature walk with June.";
    assert_eq!(r, json!({ "text": heard }));
    assert_eq!(a.stt().calls(), 1);
    let (feature, class, actor, provider, outcome) = last_log(&a).await;
    assert_eq!((feature.as_str(), class.as_str(), actor, outcome.as_str()), ("dictation", "D2", eli_actor(&a), "ok"));
    assert!(provider.is_some_and(|p| p.starts_with("speech:")), "the local engine");
    let local: bool = sqlx::query_scalar("SELECT provider_local FROM ai_call_log ORDER BY rowid DESC LIMIT 1")
        .fetch_one(&k.app.pool)
        .await
        .unwrap();
    assert!(local);
    assert!(a.requests().is_empty(), "no chat model");
    assert_eq!(a.count("attachment").await, attachments, "the audio is never stored");
    assert_eq!(a.count("ai_draft").await, drafts);
    let after: String = sqlx::query_scalar("SELECT COALESCE(text_body, '') FROM submission WHERE id=?")
        .bind(&k.eli_submission)
        .fetch_one(&k.app.pool)
        .await
        .unwrap();
    assert_eq!(after, body, "the student adds the words herself");
    let all = k.guardian("tutor.sessions", json!({ "studentId": k.eli })).await.unwrap();
    let s = all.as_array().unwrap().iter().find(|s| s["feature"] == "dictation").unwrap().clone();
    let g = guardian_session(&a, s["id"].as_str().unwrap()).await;
    assert_eq!((g["turns"][0]["kind"].clone(), g["turns"][0]["text"].clone()), (json!("dictation"), json!(heard)));
    assert_eq!(g["assignmentId"], Value::Null);
    // Off for June: refused before the engine; a bad recording is Invalid.
    let e = k
        .as_student(
            &k.june,
            "helper.dictate",
            json!({ "audioBase64": speech_b64("we-did-fractions.wav"), "field": "typed" }),
        )
        .await;
    assert!(unavailable(&e), "{e:?}");
    assert_eq!(a.stt().calls(), 1);
    let e = k.as_student(&k.eli, "helper.dictate", json!({ "audioBase64": "AAAA", "field": "typed" })).await;
    assert!(matches!(e, Err(CoreError::Invalid { ref field, .. }) if field == "audioBase64"), "{e:?}");
    let e = k.as_student(&k.eli, "helper.dictate", json!({ "audioBase64": "AAAA", "field": "essay" })).await;
    assert!(matches!(e, Err(CoreError::Invalid { ref field, .. }) if field == "field"), "{e:?}");
    let e = k
        .as_student(&k.eli, "helper.dictate", json!({ "audioBase64": "AAAA", "field": "typed", "mime": "audio/webm" }))
        .await;
    assert!(matches!(e, Err(CoreError::Invalid { .. })), "no mime field");
    assert_eq!(a.stt().calls(), 1);
}

/// Without speech-to-text set up, dictation isn't shown and is refused in plain words.
#[tokio::test]
async fn dictation_needs_speech_to_text() {
    let a = kit("dictation", &["dictation"]).await;
    let k = &a.k;
    let s = k.as_student(&k.eli, "helper.status", json!({})).await.unwrap();
    assert!(s["helpers"].as_array().unwrap().iter().all(|h| h["key"] != "dictation"), "{s}");
    assert_eq!(k.as_student(&k.eli, "speech.available", json!({})).await.unwrap()["listen"], json!(false));
    let e = k.as_student(&k.eli, "helper.dictate", json!({ "audioBase64": "AAAA", "field": "typed" })).await;
    assert!(matches!(&e, Err(CoreError::Unavailable(m)) if m.contains("isn't ready")), "{e:?}");
    assert_eq!(last_log(&a).await.4, "denied_no_speech");
}

// ---- read-aloud, status, flag

/// (speech.md 19) A student's natural voice is behind her Read-aloud switch: off → refused; on →
/// Kokoro reads as her (D2, her own id), during an assessment too, and the guardian sees what was
/// read in her word-help day session.
#[tokio::test]
async fn student_read_aloud_needs_word_help_and_is_kept() {
    let a = kit("word_help", &[]).await.with_speech();
    let k = &a.k;
    let both = |v: &Value| (v["read"].clone(), v["listen"].clone());
    assert_eq!(both(&k.as_student(&k.eli, "speech.available", json!({})).await.unwrap()), (json!(false), json!(false)));
    let e = k.as_student(&k.eli, "speech.speak", json!({ "text": "Add the tops." })).await;
    assert!(unavailable(&e), "{e:?}");
    assert_eq!(last_log(&a).await.4, "denied_student_off");
    switch(&a, &k.eli, "word_help", true).await;
    switch(&a, &k.eli, "dictation", true).await;
    assert_eq!(both(&k.as_student(&k.eli, "speech.available", json!({})).await.unwrap()), (json!(true), json!(true)));
    assert_eq!(
        both(&k.as_student(&k.june, "speech.available", json!({})).await.unwrap()),
        (json!(false), json!(false))
    );
    taking_assessment(&a).await;
    let spoken = k.as_student(&k.eli, "speech.speak", json!({ "text": "Add the tops." })).await.unwrap();
    assert_eq!(spoken["mime"], json!("audio/wav"));
    let (feature, class, actor, provider, outcome) = last_log(&a).await;
    assert_eq!((feature.as_str(), class.as_str(), actor, outcome.as_str()), ("word_help", "D2", eli_actor(&a), "ok"));
    assert!(provider.is_some_and(|p| p.starts_with("speech:")));
    let all = k.guardian("tutor.sessions", json!({ "studentId": k.eli })).await.unwrap();
    let s = all.as_array().unwrap().iter().find(|s| s["feature"] == "word_help").unwrap().clone();
    let g = guardian_session(&a, s["id"].as_str().unwrap()).await;
    assert_eq!(
        (g["turns"][0]["kind"].clone(), g["turns"][0]["text"].clone()),
        (json!("read_aloud"), json!("Add the tops."))
    );
    assert_eq!(g["turns"][0]["who"], json!("student"));
    assert!(a.requests().is_empty(), "no chat model");
}

/// `helper.status`: only the student's own helpers, the ones that are on (or off here and why);
/// nothing about settings, models, siblings or keys; adults are Forbidden.
#[tokio::test]
async fn helper_status_shows_only_what_is_on() {
    let a = kit("word_help", &[]).await;
    let k = &a.k;
    let s = k.as_student(&k.eli, "helper.status", json!({})).await.unwrap();
    assert_eq!(s, json!({ "helpers": [], "assessment": false }));
    switch(&a, &k.eli, "word_help", true).await;
    switch(&a, &k.eli, "practice_quiz", true).await;
    let s = k.as_student(&k.eli, "helper.status", json!({ "assignmentId": k.eli_assignment })).await.unwrap();
    let keys: Vec<&str> = s["helpers"].as_array().unwrap().iter().map(|h| h["key"].as_str().unwrap()).collect();
    assert_eq!(keys, ["word_help", "practice_quiz"]);
    let quiz = s["helpers"][1].clone();
    assert_eq!(
        (quiz["on"].clone(), quiz["minutesLeft"].clone(), quiz["left"].clone()),
        (json!(true), json!(20), json!(10))
    );
    assert_eq!((s["helpers"][0]["left"].clone(), s["quizReady"].clone()), (json!(40), json!(true)));
    let text = s.to_string();
    for hidden in ["4.3.1", "3/4", "47", "mock", "D1", &k.june] {
        assert!(!text.contains(hidden), "{hidden} in {text}");
    }
    assert!(k.as_student(&k.june, "helper.status", json!({})).await.unwrap()["helpers"].as_array().unwrap().is_empty());
    for who in [k.guardian.clone(), k.coteacher.clone()] {
        assert!(matches!(k.as_actor(&who, "helper.status", json!({})).await, Err(CoreError::Forbidden(_))));
    }
    let june = k.as_student(&k.june, "helper.status", json!({ "assignmentId": k.eli_assignment })).await;
    assert!(matches!(june, Err(CoreError::Forbidden(_))));
    // The guardian turns helpers off for this work: off here, and why.
    k.guardian("tutor.setOff", json!({ "targetType": "assignment", "targetId": k.eli_assignment, "off": true }))
        .await
        .unwrap();
    let s = k.as_student(&k.eli, "helper.status", json!({ "assignmentId": k.eli_assignment })).await.unwrap();
    assert!(s["helpers"].as_array().unwrap().iter().all(|h| h["why"] == "offHere"), "{s}");
    assert!(log_rows(&a).await.is_empty(), "status logs nothing");
}

/// "This looks wrong" is kept in the student's own session for the guardian; it needs a helper on.
#[tokio::test]
async fn helper_flag_is_kept_for_the_guardian() {
    let a = kit("word_help", &["word_help"]).await;
    let k = &a.k;
    let r = word(&a, json!({ "word": "fraction", "from": "page" })).await.unwrap();
    let id = r["sessionId"].clone();
    let ok = k
        .as_student(&k.eli, "helper.flag", json!({ "sessionId": id, "turn": r["turn"], "reason": "That's not it" }))
        .await;
    assert_eq!(ok.unwrap(), json!({ "ok": true }));
    let g = guardian_session(&a, id.as_str().unwrap()).await;
    let t = g["turns"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(
        (t["who"].clone(), t["kind"].clone(), t["text"].clone(), t["data"].clone()),
        (json!("student"), json!("flag"), json!("This looks wrong"), json!({ "turn": 2, "reason": "That's not it" }))
    );
    for (turn, reason) in [(1, None), (99, None), (2, Some("x".repeat(201)))] {
        let mut p = json!({ "sessionId": id, "turn": turn });
        if let Some(r) = reason {
            p["reason"] = json!(r);
        }
        assert!(matches!(k.as_student(&k.eli, "helper.flag", p).await, Err(CoreError::Invalid { .. })), "{turn}");
    }
    // Eli may flag his old hint session (no hint tutor on: a helper is enough).
    k.as_student(&k.eli, "helper.flag", json!({ "sessionId": k.eli_tutor, "turn": 2 })).await.unwrap();
    // With every helper off, flagging is refused.
    switch(&a, &k.eli, "word_help", false).await;
    let e = k.as_student(&k.eli, "helper.flag", json!({ "sessionId": k.eli_tutor, "turn": 2 })).await;
    assert!(unavailable(&e), "{e:?}");
}

/// Settings → AI → Students: the mockup's labels and order, whether each helper can run here, and
/// younger-student mode.
#[tokio::test]
async fn students_tab_lists_helpers_with_readiness() {
    let a = kit("word_help", &[]).await;
    let k = &a.k;
    k.guardian("student.update", json!({ "id": k.june, "simplifiedMode": true })).await.unwrap();
    let s = k.guardian("ai.settings", json!({})).await.unwrap();
    let card = |id: &str| s["students"].as_array().unwrap().iter().find(|r| r["id"] == json!(id)).unwrap().clone();
    let eli = card(&k.eli);
    let row = |c: &Value, f: &str| c["features"].as_array().unwrap().iter().find(|x| x["key"] == f).unwrap().clone();
    let keys: Vec<Value> = eli["features"].as_array().unwrap().iter().map(|f| f["key"].clone()).collect();
    assert_eq!(
        keys,
        [json!("hint_tutor"), json!("writing_coach"), json!("word_help"), json!("dictation"), json!("practice_quiz")]
    );
    assert_eq!(row(&eli, "word_help")["label"], json!("Read-aloud"));
    assert_eq!(row(&eli, "dictation")["label"], json!("Dictation"));
    assert!(eli["features"].as_array().unwrap().iter().all(|f| f["available"] == json!(true)), "every helper ships");
    assert_eq!(row(&eli, "word_help")["ready"], json!(true), "a probed local model");
    assert_eq!(row(&eli, "dictation")["ready"], json!(false), "no speech-to-text yet");
    assert!(eli["features"].as_array().unwrap().iter().all(|f| f["youngBlocked"] == json!(false)));
    let june = card(&k.june);
    let blocked: Vec<Value> = june["features"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["youngBlocked"] == json!(true))
        .map(|f| f["key"].clone())
        .collect();
    assert_eq!(blocked, [json!("hint_tutor"), json!("writing_coach"), json!("practice_quiz")]);
    // The quiz takes a daily time limit; word help doesn't.
    k.guardian(
        "ai.student.set",
        json!({ "studentId": k.eli, "key": "practice_quiz", "enabled": true, "dailyMinutes": 10 }),
    )
    .await
    .unwrap();
    let e = k
        .guardian(
            "ai.student.set",
            json!({ "studentId": k.eli, "key": "word_help", "enabled": true, "dailyMinutes": 10 }),
        )
        .await;
    assert!(matches!(e, Err(CoreError::Invalid { ref field, .. }) if field == "dailyMinutes"));
}

/// No helper command is reachable by a connected AI app.
#[test]
fn helper_commands_are_not_mcp() {
    let r = crate::registry();
    assert!(r.exposed().iter().all(|(c, _)| !c.starts_with("helper.")));
    for c in
        ["helper.status", "helper.wordHelp", "helper.quiz.start", "helper.quiz.answer", "helper.flag", "helper.dictate"]
    {
        assert!(r.names().contains(&c), "{c} is registered");
    }
}

/// The helpers here never read the answer key: only the core's key screen does (overview D2).
#[test]
fn student_ai_never_reads_keys() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/student_ai");
    let mut checked = 0;
    for e in std::fs::read_dir(&dir).unwrap() {
        let path = e.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if !name.ends_with(".rs") || name == "tests.rs" {
            continue;
        }
        for l in std::fs::read_to_string(&path).unwrap().lines() {
            if l.trim_start().starts_with("//") {
                continue;
            }
            for t in ["answers::", "answer_key", "keys::"] {
                assert!(!l.contains(t), "{name} reads {t}: {l}");
            }
        }
        checked += 1;
    }
    assert!(checked >= 4, "mod, word_help, practice_quiz, dictation");
}
