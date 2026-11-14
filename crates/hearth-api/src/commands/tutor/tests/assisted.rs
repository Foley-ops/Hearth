//! S354: a problem done after the hint tutor showed a hint for it is assisted, and C3 and the
//! crutch-pattern flag carry real numbers. The Check: `assisted_items_feed_c3_and_the_crutch_flag`,
//! from `fixtures/tutor/crutch.json` (a key and Eli's answer per problem: 10 hinted, 9 right; 12
//! without hints, 6 right).

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::ai_features::testing::{AiKit, seed_answer_key};

#[derive(Deserialize)]
struct Crutch {
    course: String,
    /// `[label, key, Eli's answer]`
    assisted: Vec<[String; 3]>,
    unassisted: Vec<[String; 3]>,
}

fn crutch() -> Crutch {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/tutor/crutch.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// One auto-checked assignment for Eli from his textbook section with every fixture problem, and
/// the guardian's key for each. Returns the assignment id and the item ids by label.
async fn crutch_work(a: &AiKit, f: &Crutch) -> (String, BTreeMap<String, String>) {
    let k = &a.k;
    let all: Vec<&[String; 3]> = f.assisted.iter().chain(&f.unassisted).collect();
    let work = hearth_core::assignments::create(
        &k.app.pool,
        &k.guardian,
        hearth_core::assignments::AssignmentInput {
            course_id: k.course.clone(),
            student_id: k.eli.clone(),
            structure_node_id: Some(k.eli_node.clone()),
            title: "Sections 2.1 and 2.2".into(),
            answer_mode: Some("answer".into()),
            grading_mode: Some("auto".into()),
            items: all
                .iter()
                .map(|p| hearth_core::assignments::ItemInput { label: p[0].clone(), ..Default::default() })
                .collect(),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let keys: Vec<(&str, &str)> = all.iter().map(|p| (p[0].as_str(), p[1].as_str())).collect();
    seed_answer_key(k, &k.eli_textbook, &keys).await;
    (work.row.id, work.items.iter().map(|i| (i.label.clone(), i.id.clone())).collect())
}

/// The hint tutor on for Eli: one hint per problem, 600 minutes a day.
async fn turn_on(a: &AiKit) {
    a.k.guardian(
        "ai.student.set",
        json!({ "studentId": a.k.eli, "key": "hint_tutor", "enabled": true, "dailyMinutes": 600, "hintsPerProblem": 1 }),
    )
    .await
    .unwrap();
}

/// Eli saves every fixture answer and turns the work in.
async fn turn_in(a: &AiKit, f: &Crutch, work: &str, items: &BTreeMap<String, String>) {
    let k = &a.k;
    let d = k.as_student(&k.eli, "submission.getOrCreateDraft", json!({ "assignmentId": work })).await.unwrap();
    let answers: Vec<Value> =
        f.assisted.iter().chain(&f.unassisted).map(|p| json!({ "itemId": items[&p[0]], "value": p[2] })).collect();
    k.as_student(&k.eli, "submission.saveDraft", json!({ "id": d["id"], "answers": answers })).await.unwrap();
    let done = k.as_student(&k.eli, "submission.submit", json!({ "id": d["id"] })).await.unwrap();
    assert_eq!(done["status"], "submitted", "wrong answers wait for the guardian");
}

async fn summary(a: &AiKit) -> Value {
    a.k.guardian("progress.summary", json!({ "studentId": a.k.eli, "range": "term" })).await.unwrap()
}

/// The course's C3 as (assisted %, assisted n, unassisted %, unassisted n).
fn c3(s: &Value, course: &str) -> (Option<f64>, u64, Option<f64>, u64) {
    let c = s["courses"].as_array().unwrap().iter().find(|c| c["courseId"] == course).expect("the course has charts");
    let c3 = &c["c3"];
    (
        c3["assistedPct"].as_f64(),
        c3["assistedN"].as_u64().unwrap(),
        c3["unassistedPct"].as_f64(),
        c3["unassistedN"].as_u64().unwrap(),
    )
}

fn crutch_flags(s: &Value) -> Vec<Value> {
    let f = &s["flags"];
    f["shown"]
        .as_array()
        .unwrap()
        .iter()
        .chain(f["waiting"].as_array().unwrap())
        .filter(|x| x["rule"] == "crutch_pattern")
        .cloned()
        .collect()
}

/// (3, the Check) Hints asked through the mock make exactly the hinted problems assisted; C3 and
/// the crutch-pattern flag come out of those attempts for the guardian, and nothing of either
/// reaches Eli's own progress view.
#[tokio::test]
async fn assisted_items_feed_c3_and_the_crutch_flag() {
    let a = AiKit::new("hint_tutor").await;
    let k = &a.k;
    let f = crutch();
    let title: String =
        sqlx::query_scalar("SELECT title FROM course WHERE id=?").bind(&k.course).fetch_one(&k.app.pool).await.unwrap();
    assert_eq!(title, f.course);
    let (work, items) = crutch_work(&a, &f).await;
    turn_on(&a).await;
    for p in &f.assisted {
        let s = k
            .as_student(
                &k.eli,
                "tutor.ask",
                json!({ "assignmentId": work, "feature": "hint_tutor", "itemId": items[&p[0]], "message": "I'm stuck" }),
            )
            .await
            .unwrap();
        assert_eq!(s["hintsLeft"][&items[&p[0]]], json!(0), "one hint for {}", p[0]);
    }
    assert_eq!(a.mock.seen().len(), f.assisted.len(), "one model call per hinted problem");
    turn_in(&a, &f, &work, &items).await;

    let mut assisted: Vec<String> = sqlx::query_scalar(
        "SELECT i.label FROM item_attempt t JOIN assignment_item i ON i.id=t.assignment_item_id
         WHERE i.assignment_id=? AND t.attempt_no=1 AND t.assisted=1",
    )
    .bind(&work)
    .fetch_all(&k.app.pool)
    .await
    .unwrap();
    assisted.sort();
    let mut hinted: Vec<String> = f.assisted.iter().map(|p| p[0].clone()).collect();
    hinted.sort();
    assert_eq!(assisted, hinted, "exactly the hinted problems are assisted");

    let s = summary(&a).await;
    assert_eq!(c3(&s, &k.course), (Some(90.0), 10, Some(50.0), 12));
    assert_eq!(s["tutorUsed"], json!(true));
    let flags = crutch_flags(&s);
    assert_eq!(flags.len(), 1, "{}", s["flags"]);
    let n = &flags[0]["numbers"];
    assert_eq!(
        (n["assisted"].as_f64(), n["unassisted"].as_f64(), n["assistedN"].as_u64(), n["unassistedN"].as_u64()),
        (Some(90.0), Some(50.0), Some(10), Some(12))
    );
    assert_eq!(flags[0]["metric"], json!("C3"));
    assert_eq!(flags[0]["subject"], json!(k.course));
    assert_eq!(flags[0]["ruleText"], json!("assisted − unassisted ≥ 25 points; 10+ of each"));

    // Eli's own progress page (turned on, with course trends) has no flag and no C3.
    k.guardian("progress.setStudentOptions", json!({ "studentId": k.eli, "enabled": true, "showGrades": true }))
        .await
        .unwrap();
    let view = k.as_student(&k.eli, "progress.studentView", json!({})).await.unwrap();
    assert_eq!(view["enabled"], json!(true));
    let text = view.to_string();
    for hidden in ["crutch", "flag", "c3", "C3", "assisted", "hint", "tutor"] {
        assert!(!text.contains(hidden), "{hidden} in {text}");
    }
}

/// (4) C3 shows once the guardian turns the hint tutor on, before any hint: nothing is assisted
/// yet, so the hinted bar is empty (null), not 0.
#[tokio::test]
async fn tutor_used_when_turned_on() {
    let a = AiKit::new("hint_tutor").await;
    let f = crutch();
    let (work, items) = crutch_work(&a, &f).await;
    turn_in(&a, &f, &work, &items).await;
    let off = summary(&a).await;
    assert_eq!(off["tutorUsed"], json!(false), "off by default: C3 stays hidden");
    turn_on(&a).await;
    let s = summary(&a).await;
    assert_eq!(s["tutorUsed"], json!(true));
    assert_eq!(c3(&s, &a.k.course), (None, 0, Some(15.0 * 100.0 / 22.0), 22));
    assert!(crutch_flags(&s).is_empty(), "no hinted problems, no crutch flag");
    assert!(a.requests().is_empty(), "no model was asked");
}
