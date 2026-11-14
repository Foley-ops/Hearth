//! S353: the guardian reads every helper conversation (hint tutor, writing coach, word help with
//! read-aloud, practice quiz, dictation), with what Hearth withheld; a student reads only her own,
//! as she saw it; co-teachers and other households read none.
//!
//! The sessions come from `fixtures/ai/sessions/<kind>.json` (stored as the helpers write them).
//! `<kind>.guardian.json` is what `tutor.session` gives the guardian for each, with the ids made
//! stable; the web viewer's tests render those same files. Regenerate them with
//! `UPDATE_SESSION_FIXTURES=1 cargo test -p hearth-api viewer`.

use std::path::{Path, PathBuf};

use hearth_core::CoreError;
use serde_json::{Value, json};

use crate::testkit::Kit;

const KINDS: [&str; 5] = ["hint_tutor", "writing_coach", "word_help", "practice_quiz", "dictation"];

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ai/sessions")
}

fn stored(kind: &str) -> Value {
    let text = std::fs::read_to_string(dir().join(format!("{kind}.json"))).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// Store a fixture session as the helpers would (Eli's or June's; on `eli_assignment` when the
/// fixture says so). Returns its id.
async fn insert(k: &Kit, kind: &str) -> String {
    let f = stored(kind);
    let student = if f["student"] == "june" { &k.june } else { &k.eli };
    let assignment = f["onAssignment"].as_bool().unwrap().then(|| k.eli_assignment.clone());
    let turns = f["transcript"].as_array().unwrap();
    let held = f["withheld"].as_array().unwrap();
    let blocked = held.iter().filter(|w| w["reason"] != "quiz_key").count() as i64;
    let started = f["startedAt"].as_str().unwrap();
    let id = hearth_core::ids::new_id();
    sqlx::query(
        "INSERT INTO tutor_session (id, student_id, assignment_id, feature_key, started_at, ended_at, on_date, last_at,
           active_seconds, transcript_json, withheld_json, hints_used, blocked) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)",
    )
    .bind(&id)
    .bind(student)
    .bind(&assignment)
    .bind(kind)
    .bind(started)
    .bind(f["endedAt"].as_str())
    .bind(&started[..10])
    .bind(turns.last().unwrap()["at"].as_str())
    .bind(f["activeSeconds"].as_i64().unwrap())
    .bind(serde_json::to_string(turns).unwrap())
    .bind(serde_json::to_string(held).unwrap())
    .bind(f["hintsUsed"].as_i64().unwrap())
    .bind(blocked)
    .execute(&k.app.pool)
    .await
    .unwrap();
    id
}

/// Every fixture stored; ids by kind.
async fn insert_all(k: &Kit) -> Vec<(&'static str, String)> {
    let mut out = vec![];
    for kind in KINDS {
        out.push((kind, insert(k, kind).await));
    }
    out
}

/// The guardian's read with the household's own ids replaced by the names the web fixtures use.
fn stable(k: &Kit, kind: &str, mut v: Value) -> Value {
    v["id"] = json!(kind);
    v["studentId"] = json!(if v["studentId"] == json!(k.june) { "june" } else { "eli" });
    if !v["assignmentId"].is_null() {
        v["assignmentId"] = json!("a1");
    }
    v
}

fn ids(list: &Value) -> Vec<String> {
    list.as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap().to_string()).collect()
}

/// (1) Every session of every kind is listed newest first with its counts; "blocked only" and the
/// student filter narrow it; the guardian's read has the withheld original and the problem labels.
#[tokio::test]
async fn guardian_reads_every_session() {
    let k = Kit::new().await;
    let made = insert_all(&k).await;
    let id = |kind: &str| made.iter().find(|(k, _)| *k == kind).unwrap().1.clone();
    let all = k.guardian("tutor.sessions", json!({})).await.unwrap();
    let listed = all.as_array().unwrap();
    assert_eq!(listed.len(), 7, "the Kit's two and the five fixtures");
    let started: Vec<&str> = listed.iter().map(|s| s["startedAt"].as_str().unwrap()).collect();
    let mut sorted = started.clone();
    sorted.sort_by(|a, b| b.cmp(a));
    assert_eq!(started, sorted, "newest first");
    // The fixtures by start: quiz 17:00, coach 16:00, hint 15:00, word help 14:00, dictation 13:00.
    assert_eq!(
        ids(&all)[2..],
        [id("practice_quiz"), id("writing_coach"), id("hint_tutor"), id("word_help"), id("dictation")]
    );
    let hint = listed.iter().find(|s| s["id"] == json!(id("hint_tutor"))).unwrap();
    assert_eq!(
        [&hint["feature"], &hint["messages"], &hint["hints"], &hint["blocked"], &hint["minutes"]],
        [&json!("hint_tutor"), &json!(6), &json!(2), &json!(1), &json!(5)]
    );
    assert_eq!(
        [&hint["studentName"], &hint["assignmentTitle"], &hint["courseTitle"], &hint["onDate"]],
        [&json!("Eli"), &json!("Section 4.3"), &json!("Math 5"), &json!("2026-11-10")]
    );
    let words = listed.iter().find(|s| s["id"] == json!(id("word_help"))).unwrap();
    assert_eq!((words["studentName"].clone(), words["assignmentId"].clone()), (json!("June"), Value::Null));
    assert!(!all.to_string().contains("The answer is"), "the list holds no transcript");

    let blocked = k.guardian("tutor.sessions", json!({ "blockedOnly": true })).await.unwrap();
    assert!(!ids(&blocked).contains(&id("dictation")), "nothing was blocked in dictation");
    assert_eq!(blocked.as_array().unwrap().len(), 6);
    let june = k.guardian("tutor.sessions", json!({ "studentId": k.june, "blockedOnly": true })).await.unwrap();
    assert_eq!(ids(&june), [k.june_tutor.clone(), id("word_help")]);
    let on_work = k.guardian("tutor.sessions", json!({ "assignmentId": k.eli_assignment, "limit": 2 })).await.unwrap();
    assert_eq!(ids(&on_work), [k.eli_tutor.clone(), id("practice_quiz")]);

    let g = k.guardian("tutor.session", json!({ "id": id("hint_tutor") })).await.unwrap();
    let turns = g["turns"].as_array().unwrap();
    assert_eq!(turns.len(), 6);
    assert_eq!(turns[3]["withheld"]["text"], json!("The answer is 3/4."));
    assert_eq!((turns[3]["flag"].clone(), turns[3]["source"].clone()), (json!("answer"), json!("hearth")));
    assert_eq!(turns[5]["flag"], json!("unavailable"));
    let labels: Vec<&Value> = turns.iter().map(|t| &t["itemLabel"]).collect();
    assert_eq!(labels, [&json!("4.3.1"); 4].into_iter().chain([&json!("4.3.2"); 2]).collect::<Vec<_>>());
}

/// (2) A student reads only her own session, as she saw it: never what was withheld, never a
/// flag, source or a turn's data. A sibling and a co-teacher are refused.
#[tokio::test]
async fn student_reads_only_her_own_without_originals() {
    let k = Kit::new().await;
    let made = insert_all(&k).await;
    for (kind, id) in &made {
        let owner = if *kind == "word_help" { &k.june } else { &k.eli };
        let other = if *kind == "word_help" { &k.eli } else { &k.june };
        let mine = k.as_student(owner, "tutor.session", json!({ "id": id })).await.unwrap();
        let text = mine.to_string();
        for hidden in
            ["\"withheld\":", "\"alsoWithheld\":", "\"flag\":", "\"source\":", "\"data\":", "quiz_key", "quiz_dropped"]
        {
            assert!(!text.contains(hidden), "{kind}: {hidden} in {text}");
        }
        for original in ["The answer is", "better version", "like 3/4", "Add the tops", "1/4 + 2/4", "denominator"] {
            assert!(!text.contains(original), "{kind}: {original} in {text}");
        }
        let stored = stored(kind);
        assert_eq!(mine["turns"].as_array().unwrap().len(), stored["transcript"].as_array().unwrap().len());
        assert!(matches!(
            k.as_student(other, "tutor.session", json!({ "id": id })).await,
            Err(CoreError::Forbidden(_))
        ));
        assert!(matches!(
            k.as_actor(&k.coteacher, "tutor.session", json!({ "id": id })).await,
            Err(CoreError::Forbidden(_))
        ));
    }
    assert!(matches!(k.as_actor(&k.coteacher, "tutor.sessions", json!({})).await, Err(CoreError::Forbidden(_))));
    assert!(matches!(k.as_student(&k.eli, "tutor.sessions", json!({})).await, Err(CoreError::Forbidden(_))));
}

/// (3) Another household's guardian reads nothing of this one: NotFound for a session, an empty
/// list for one of its students.
#[tokio::test]
async fn another_household_sees_nothing() {
    let k = Kit::new().await;
    let made = insert_all(&k).await;
    let b = crate::isolation::other_household(&k).await;
    for (_, id) in made.iter().chain([("kit", k.eli_tutor.clone())].iter()) {
        assert!(matches!(
            k.as_actor(&b.guardian, "tutor.session", json!({ "id": id })).await,
            Err(CoreError::NotFound(_))
        ));
        assert!(matches!(
            k.as_actor(&b.student, "tutor.session", json!({ "id": id })).await,
            Err(CoreError::NotFound(_))
        ));
    }
    for f in [json!({ "studentId": k.eli }), json!({ "assignmentId": k.eli_assignment }), json!({})] {
        assert_eq!(k.as_actor(&b.guardian, "tutor.sessions", f).await.unwrap(), json!([]));
    }
}

/// (4) A session opened but never used is not a conversation.
#[tokio::test]
async fn empty_sessions_are_not_listed() {
    let k = Kit::new().await;
    let before = ids(&k.guardian("tutor.sessions", json!({})).await.unwrap());
    let empty = hearth_core::tutor::session::open_today(
        &k.app.pool,
        &k.eli,
        "writing_coach",
        Some(&k.eli_assignment),
        chrono::Utc::now(),
    )
    .await
    .unwrap();
    assert_eq!(empty.transcript_json, "[]");
    let after = ids(&k.guardian("tutor.sessions", json!({})).await.unwrap());
    assert_eq!(after, before);
    assert!(!after.contains(&empty.id));
    // It can still be opened by id (the guardian sees no turns).
    let g = k.guardian("tutor.session", json!({ "id": empty.id })).await.unwrap();
    assert_eq!(g["turns"], json!([]));
}

/// The practice quiz: the guardian's read has its questions, the student's answers marked right
/// or wrong, the dropped question and the key; the student's read of the same row has none of it.
#[tokio::test]
async fn guardian_reads_the_quiz_with_its_key() {
    let k = Kit::new().await;
    let id = insert(&k, "practice_quiz").await;
    let g = k.guardian("tutor.session", json!({ "id": id })).await.unwrap();
    assert_eq!((g["blocked"].clone(), g["messages"].clone()), (json!(1), json!(5)), "the key is not a blocked reply");
    let quiz = &g["turns"][0];
    assert_eq!(quiz["kind"], json!("quiz"));
    assert_eq!(quiz["data"]["questions"].as_array().unwrap().len(), 3);
    assert_eq!(quiz["withheld"]["reason"], json!("quiz_dropped"));
    assert_eq!(quiz["withheld"]["data"]["answer"], json!("3/4"));
    assert_eq!(quiz["alsoWithheld"][0]["reason"], json!("quiz_key"));
    assert_eq!(quiz["alsoWithheld"][0]["data"]["answers"], json!(["2/6", "denominator", "3/5"]));
    let answers: Vec<(Value, Value)> = g["turns"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["kind"] == "quiz_answer")
        .map(|t| (t["text"].clone(), t["data"]["correct"].clone()))
        .collect();
    assert_eq!(answers, [(json!("2/6"), json!(true)), (json!("numerator"), json!(false)), (json!("3/5"), json!(true))]);
    assert_eq!(g["turns"][3]["kind"], json!("flag"));
    let mine = k.as_student(&k.eli, "tutor.session", json!({ "id": id })).await.unwrap();
    assert!(mine["turns"].as_array().unwrap().iter().all(|t| t.get("data").is_none() && t.get("withheld").is_none()));
    assert!(!mine.to_string().contains("denominator") && !mine.to_string().contains("3/4"), "{mine}");
}

/// What the guardian reads for each kind is the web fixture the viewer is tested with.
#[tokio::test]
async fn guardian_reads_match_the_web_fixtures() {
    let k = Kit::new().await;
    let update = std::env::var("UPDATE_SESSION_FIXTURES").is_ok();
    for (kind, id) in insert_all(&k).await {
        let g = stable(&k, kind, k.guardian("tutor.session", json!({ "id": id })).await.unwrap());
        let path = dir().join(format!("{kind}.guardian.json"));
        if update {
            std::fs::write(&path, serde_json::to_string_pretty(&g).unwrap() + "\n").unwrap();
        }
        let want: Value = serde_json::from_str(
            &std::fs::read_to_string(&path)
                .unwrap_or_else(|_| panic!("{kind}: no {}; run with UPDATE_SESSION_FIXTURES=1", path.display())),
        )
        .unwrap();
        assert_eq!(g, want, "{kind}: rerun with UPDATE_SESSION_FIXTURES=1 and check the diff");
    }
}
