//! The tutor commands through the API, with the mock model (never a real one).
//!
//! - S349: who may use the helpers, that a refusal is logged and stores nothing, and what each
//!   reader sees (every helper is off in the Kit).
//! - S350 (`hint` below): the hint tutor's answers, what the checker withholds, the caps, and that
//!   the key never reaches the student.
//! - S351 (`coach` below): the writing coach asks questions about the saved draft, and what its
//!   checker withholds.
//! - S353 (`viewer` below): the guardian reads every kind of helper conversation.
//! - S354 (`assisted` below): problems done after a hint are assisted; C3 and the crutch flag.

use hearth_core::CoreError;
use serde_json::json;

use crate::ai_features::testing::AiKit;

mod assisted;
mod coach;
mod hint;
mod viewer;

async fn log_rows(a: &AiKit) -> Vec<(String, String, String, Option<String>, String)> {
    sqlx::query_as("SELECT feature_key, data_class, actor, provider_id, outcome FROM ai_call_log ORDER BY rowid")
        .fetch_all(&a.k.app.pool)
        .await
        .unwrap()
}

fn ask_payload(a: &AiKit) -> serde_json::Value {
    json!({ "assignmentId": a.k.eli_assignment, "feature": "hint_tutor", "itemId": a.k.eli_item1, "message": "help" })
}

/// (17) Only the student uses a helper, on her own work; nothing is stored or sent otherwise.
#[tokio::test]
async fn only_the_student_uses_the_helper() {
    let a = AiKit::new("hint_tutor").await;
    let k = &a.k;
    let sessions = a.count("tutor_session").await;
    let status = json!({ "assignmentId": k.eli_assignment });
    for who in [k.guardian.clone(), k.coteacher.clone(), k.student_actor(&k.june)] {
        for (cmd, payload) in [("tutor.status", status.clone()), ("tutor.ask", ask_payload(&a))] {
            let r = k.as_actor(&who, cmd, payload).await;
            assert!(matches!(r, Err(CoreError::Forbidden(_))), "{cmd} as {:?}: {r:?}", who.role);
        }
    }
    for who in [k.guardian.clone(), k.coteacher.clone(), k.student_actor(&k.june)] {
        let r = k.as_actor(&who, "tutor.end", json!({ "sessionId": k.eli_tutor })).await;
        assert!(matches!(r, Err(CoreError::Forbidden(_))), "{r:?}");
    }
    assert_eq!(a.count("tutor_session").await, sessions, "no session made");
    assert!(a.requests().is_empty(), "the model was never asked");
    // June's ask and end on Eli's work are in the AI log; the adults' never reached the gate.
    let rows = log_rows(&a).await;
    assert_eq!(rows.iter().map(|r| r.4.as_str()).collect::<Vec<_>>(), ["denied_not_own_work", "denied_not_own_work"]);
    // Unknown fields are malformed, not a refusal.
    let mut extra = ask_payload(&a);
    extra["answer"] = json!("x");
    assert!(matches!(k.as_student(&k.eli, "tutor.ask", extra).await, Err(CoreError::Invalid { .. })));
}

/// (18) Off by default: Eli's ask is refused in plain words, logged and not stored.
#[tokio::test]
async fn off_by_default_is_refused_and_logged() {
    let a = AiKit::new("hint_tutor").await;
    let k = &a.k;
    let sessions = a.count("tutor_session").await;
    let e = k.as_student(&k.eli, "tutor.ask", ask_payload(&a)).await.unwrap_err();
    assert!(matches!(&e, CoreError::Unavailable(m) if m == "The helper isn't turned on for you."), "{e:?}");
    let eli_user = k.student_actor(&k.eli).user_id;
    assert_eq!(
        log_rows(&a).await,
        [(
            "hint_tutor".to_string(),
            "D2".to_string(),
            format!("user:{eli_user}"),
            None,
            "denied_student_off".to_string()
        )]
    );
    assert_eq!(a.count("tutor_session").await, sessions);
    assert!(a.requests().is_empty());
    // Status shows nothing for a helper that is off, and only Eli's own session.
    let s = k.as_student(&k.eli, "tutor.status", json!({ "assignmentId": k.eli_assignment })).await.unwrap();
    assert_eq!((s["hintTutor"].clone(), s["writingCoach"].clone()), (json!(null), json!(null)));
    assert_eq!(s["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(s["sessions"][0]["id"], json!(k.eli_tutor));
    let text = s.to_string();
    for hidden in ["The answer is", "withheld", "flag", "source", &k.june_tutor] {
        assert!(!text.contains(hidden), "{hidden} in {text}");
    }
    assert_eq!(log_rows(&a).await.len(), 1, "status logs nothing");
}

/// (19) `ai.student.set` takes the limits; Settings → AI shows them with the household switch,
/// younger-student mode and the conversations to read.
#[tokio::test]
async fn ai_student_set_takes_limits() {
    let a = AiKit::new("hint_tutor").await;
    let k = &a.k;
    k.guardian(
        "ai.student.set",
        json!({ "studentId": k.eli, "key": "hint_tutor", "enabled": false, "dailyMinutes": 15, "hintsPerProblem": 2 }),
    )
    .await
    .unwrap();
    let bad = k
        .guardian(
            "ai.student.set",
            json!({ "studentId": k.eli, "key": "writing_coach", "enabled": false, "hintsPerProblem": 2 }),
        )
        .await;
    assert!(matches!(bad, Err(CoreError::Invalid { ref field, .. }) if field == "hintsPerProblem"), "{bad:?}");
    k.guardian("student.update", json!({ "id": k.june, "simplifiedMode": true })).await.unwrap();
    let young =
        k.guardian("ai.student.set", json!({ "studentId": k.june, "key": "hint_tutor", "enabled": true })).await;
    assert!(matches!(young, Err(CoreError::Invalid { ref message, .. }) if message.contains("Younger-student mode")));
    let s = k.guardian("ai.settings", json!({})).await.unwrap();
    let eli = s["students"].as_array().unwrap().iter().find(|r| r["id"] == json!(k.eli)).unwrap().clone();
    let june = s["students"].as_array().unwrap().iter().find(|r| r["id"] == json!(k.june)).unwrap().clone();
    let hint = eli["features"].as_array().unwrap().iter().find(|f| f["key"] == "hint_tutor").unwrap().clone();
    assert_eq!(
        (
            hint["enabled"].clone(),
            hint["dailyMinutes"].clone(),
            hint["hintsPerProblem"].clone(),
            hint["householdOn"].clone()
        ),
        (json!(false), json!(15), json!(2), json!(true))
    );
    let coach = eli["features"].as_array().unwrap().iter().find(|f| f["key"] == "writing_coach").unwrap().clone();
    assert_eq!(coach["householdOn"], json!(false));
    assert_eq!(
        (eli["younger"].clone(), eli["conversations"].clone(), eli["blocked"].clone()),
        (json!(false), json!(1), json!(1))
    );
    assert_eq!((june["younger"].clone(), june["conversations"].clone()), (json!(true), json!(1)));
    // Student helpers stay out of the Features tab (local only in the UI, ADR-149).
    assert!(s["features"].as_array().unwrap().iter().all(|f| f["audience"] != "student"));
}

/// (20) A connected AI app never reaches a student helper.
#[test]
fn tutor_commands_are_not_mcp() {
    let r = crate::registry();
    assert!(r.exposed().iter().all(|(c, _)| !c.starts_with("tutor.")));
    for c in
        ["tutor.status", "tutor.ask", "tutor.end", "tutor.session", "tutor.sessions", "tutor.setOff", "tutor.offList"]
    {
        assert!(r.names().contains(&c), "{c} is registered");
    }
}

/// The guardian reads every conversation with what Hearth withheld; the student reads only her
/// own, as she saw it; co-teachers read none.
#[tokio::test]
async fn who_reads_a_conversation() {
    let a = AiKit::new("hint_tutor").await;
    let k = &a.k;
    let g = k.guardian("tutor.session", json!({ "id": k.eli_tutor })).await.unwrap();
    assert_eq!(g["turns"][1]["withheld"]["text"], json!("The answer is 3/4."));
    assert_eq!((g["turns"][1]["flag"].clone(), g["turns"][1]["itemLabel"].clone()), (json!("answer"), json!("4.3.1")));
    assert_eq!(
        (g["studentName"].clone(), g["assignmentTitle"].clone(), g["blocked"].clone()),
        (json!("Eli"), json!("Section 4.3"), json!(1))
    );
    let mine = k.as_student(&k.eli, "tutor.session", json!({ "id": k.eli_tutor })).await.unwrap();
    let text = mine.to_string();
    assert!(!text.contains("The answer is") && !text.contains("withheld") && !text.contains("hearth"), "{text}");
    assert_eq!(mine["turns"].as_array().unwrap().len(), 2);
    assert!(matches!(
        k.as_actor(&k.coteacher, "tutor.session", json!({ "id": k.eli_tutor })).await,
        Err(CoreError::Forbidden(_))
    ));
    assert!(matches!(
        k.as_student(&k.june, "tutor.session", json!({ "id": k.eli_tutor })).await,
        Err(CoreError::Forbidden(_))
    ));
    let all = k.guardian("tutor.sessions", json!({})).await.unwrap();
    assert_eq!(all.as_array().unwrap().len(), 2);
    let eli = k.guardian("tutor.sessions", json!({ "studentId": k.eli, "blockedOnly": true })).await.unwrap();
    assert_eq!(eli.as_array().unwrap().iter().map(|s| s["id"].clone()).collect::<Vec<_>>(), [json!(k.eli_tutor)]);
    assert!(!all.to_string().contains("The answer is"), "the list holds no transcript");
    // Eli ends his session; twice is fine.
    let ended = k.as_student(&k.eli, "tutor.end", json!({ "sessionId": k.eli_tutor })).await.unwrap();
    assert_eq!(ended["ended"], json!(true));
    k.as_student(&k.eli, "tutor.end", json!({ "sessionId": k.eli_tutor })).await.unwrap();
}

/// The guardian turns helpers off for a course or an assignment, and lists where they are off.
#[tokio::test]
async fn helpers_off_for_course_and_assignment() {
    let a = AiKit::new("hint_tutor").await;
    let k = &a.k;
    k.guardian("tutor.setOff", json!({ "targetType": "course", "targetId": k.course, "off": true })).await.unwrap();
    k.guardian("tutor.setOff", json!({ "targetType": "assignment", "targetId": k.eli_assignment, "off": true }))
        .await
        .unwrap();
    let off = k.guardian("tutor.offList", json!({})).await.unwrap();
    assert_eq!(
        off,
        json!([
            { "targetType": "course", "targetId": k.course, "title": "Math 5", "studentId": null },
            { "targetType": "assignment", "targetId": k.eli_assignment, "title": "Section 4.3", "studentId": k.eli },
        ])
    );
    let listed = k.guardian("tutor.sessions", json!({ "assignmentId": k.eli_assignment })).await.unwrap();
    assert_eq!(listed[0]["helperOff"], json!(true));
    k.guardian("tutor.setOff", json!({ "targetType": "course", "targetId": k.course, "off": false })).await.unwrap();
    assert_eq!(k.guardian("tutor.offList", json!({})).await.unwrap().as_array().unwrap().len(), 1);
    let missing =
        k.guardian("tutor.setOff", json!({ "targetType": "assignment", "targetId": "nope", "off": true })).await;
    assert!(matches!(missing, Err(CoreError::NotFound(_))));
    assert_eq!(a.count("tutor_off").await, 1);
}
