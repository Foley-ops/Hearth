//! S305 Check: tools generated from the registry, and each read tool against the fixture household.

use hearth_api::testkit::Kit;
use hearth_core::mcp::{Caller, Scope};
use rmcp::ServiceError;
use rmcp::model::ProtocolVersion;
use serde_json::{Value, json};

use super::{call, caller, connect, connect_2025, connect_as, error_text, log_rows};

const READ_TOOLS: [&str; 9] = [
    "hearth_get_compliance",
    "hearth_get_gradebook",
    "hearth_get_progress",
    "hearth_get_reading_log",
    "hearth_get_schedule",
    "hearth_get_textbook_structure",
    "hearth_list_assignments",
    "hearth_list_students",
    "hearth_search_library",
];

#[tokio::test]
async fn tools_list_is_deterministic_and_scoped() {
    let k = Kit::new().await;
    let read = connect(&k, Scope::Read).await;
    let a = read.list_all_tools().await.unwrap();
    let b = read.list_all_tools().await.unwrap();
    assert_eq!(a, b, "tools/list is deterministic");
    let names: Vec<&str> = a.iter().map(|t| t.name.as_ref()).collect();
    assert_eq!(names, READ_TOOLS, "a read app sees the read tools, in name order");
    for t in &a {
        let ann = t.annotations.as_ref().expect("annotations");
        assert_eq!(ann.read_only_hint, Some(true), "{}", t.name);
        assert_eq!(ann.destructive_hint, Some(false), "{}", t.name);
        assert_eq!(t.input_schema.get("type"), Some(&json!("object")), "{}", t.name);
        assert!(t.title.is_some() && t.description.as_deref().is_some_and(|d| d.contains("Shares: ")), "{}", t.name);
    }

    let draft = connect(&k, Scope::Draft).await.list_all_tools().await.unwrap();
    assert_eq!(draft.len(), 15);
    assert!(!draft.iter().any(|t| t.name == "hearth_apply_draft"), "apply needs admin");
    let admin = connect(&k, Scope::Admin).await.list_all_tools().await.unwrap();
    assert_eq!(admin.len(), 16);
    let names: Vec<&str> = admin.iter().map(|t| t.name.as_ref()).collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    assert_eq!(names, sorted, "name order");
    for t in admin.iter().filter(|t| t.name.starts_with("hearth_draft_")) {
        assert_eq!(t.annotations.as_ref().unwrap().read_only_hint, Some(false), "{}", t.name);
    }

    // Every listing is in the AI log (D17), as D0.
    let rows = log_rows(&k).await;
    assert_eq!(rows.len(), 4);
    assert!(rows.iter().all(|r| r == &("mcp:tools/list".into(), "D0".into(), "ok".into())), "{rows:?}");
}

#[tokio::test]
async fn each_read_tool_answers_for_the_fixture_household() {
    let k = Kit::new().await;
    let c = connect(&k, Scope::Read).await;
    let cases: [(&str, Value); 9] = [
        ("hearth_get_compliance", json!({})),
        ("hearth_get_gradebook", json!({ "studentId": k.eli, "courseId": k.course })),
        ("hearth_get_progress", json!({ "studentId": k.eli, "range": "term" })),
        ("hearth_get_reading_log", json!({ "studentId": k.eli })),
        ("hearth_get_schedule", json!({ "from": "2026-11-09", "to": "2026-11-15" })),
        ("hearth_get_textbook_structure", json!({ "textbookId": k.eli_textbook })),
        ("hearth_list_assignments", json!({ "studentId": k.eli })),
        ("hearth_list_students", json!({})),
        ("hearth_search_library", json!({})),
    ];
    assert_eq!(cases.each_ref().map(|(n, _)| *n), READ_TOOLS, "every read tool is called");
    let mut out = std::collections::BTreeMap::new();
    for (name, args) in cases {
        let r = call(&c, name, args).await.unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(r.is_error, Some(false), "{name}: {r:?}");
        let v = r.structured_content.clone().unwrap_or_else(|| panic!("{name}: no structured content"));
        assert!(v.is_object(), "{name}: {v}");
        out.insert(name, v);
    }

    let students = out["hearth_list_students"]["students"].as_array().unwrap();
    let names: Vec<&str> = students.iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Eli", "June"]);
    for s in students {
        assert!(s["age"].is_i64(), "{s}");
        assert!(s.get("birthdate").is_none() && s.get("color").is_none(), "{s}");
    }
    assert_eq!(students[0]["courses"][0]["title"], "Math 5");
    assert!(!out["hearth_list_students"].to_string().contains("2015-09-01"), "never a birthdate");

    let sched = &out["hearth_get_schedule"];
    assert_eq!(sched["timezone"], "America/Chicago");
    let blocks: Vec<&str> =
        sched["occurrences"].as_array().unwrap().iter().map(|o| o["blockId"].as_str().unwrap()).collect();
    assert!(blocks.contains(&k.eli_block.as_str()) && blocks.contains(&k.june_block.as_str()), "{blocks:?}");
    assert_eq!(blocks.len(), 3, "Eli's Math, June's Phonics, the together Read-aloud");

    let gb = &out["hearth_get_gradebook"]["courses"];
    assert_eq!(gb.as_array().unwrap().len(), 1);
    assert_eq!(gb[0]["courseId"], json!(k.course));
    assert_eq!(gb[0]["items"][0]["assignmentId"], json!(k.eli_assignment));

    let tb = &out["hearth_get_textbook_structure"];
    assert_eq!(tb["textbook"]["id"], json!(k.eli_textbook));
    assert_eq!(tb["book"]["title"], "Sample Math 5");
    assert!(tb.to_string().contains(&k.eli_node), "nodes carry their ids");

    let asg = &out["hearth_list_assignments"];
    assert_eq!(asg["truncated"], false);
    assert_eq!(asg["assignments"][0]["id"], json!(k.eli_assignment));
    assert_eq!(asg["assignments"][0]["itemCount"], 6);

    let reading = &out["hearth_get_reading_log"];
    assert_eq!(reading["entries"][0]["id"], json!(k.eli_reading));
    assert_eq!(reading["entries"][0]["title"], "Treasure Island");
    assert!(reading["stats"].is_object());
    assert!(reading["entries"][0].get("checks").is_none() && reading["entries"][0].get("notes").is_none());

    assert!(out["hearth_get_progress"]["summary"].is_object());
    let comp = &out["hearth_get_compliance"];
    assert_eq!(comp["jurisdiction"]["id"], "US-TX");
    assert!(comp["requirements"].as_array().is_some_and(|r| !r.is_empty()));
    assert!(!comp.to_string().contains("evidenceJson"), "evidence stays in Hearth");

    let lib = &out["hearth_search_library"];
    assert!(lib["resources"].as_array().is_some_and(|r| !r.is_empty() && r.len() <= 20));
    assert!(lib["studies"].is_array());

    // Filters narrow it; the library is a shared catalog (D0).
    let r = call(&c, "hearth_search_library", json!({ "query": "khan", "kind": "resources" })).await.unwrap();
    let found = r.structured_content.unwrap();
    assert_eq!(found["resources"].as_array().unwrap().len(), 1, "{found}");
    assert_eq!(found["studies"], json!([]));
    let r = call(&c, "hearth_search_library", json!({ "maxResults": 1 })).await.unwrap();
    assert_eq!(r.structured_content.unwrap()["resources"].as_array().unwrap().len(), 1);
    // A grade is matched against grade ranges ("K–12" covers 5), not as text.
    let r = call(&c, "hearth_search_library", json!({ "grade": "5", "query": "khan" })).await.unwrap();
    assert_eq!(r.structured_content.unwrap()["resources"].as_array().unwrap().len(), 1);

    // Each call is in the AI log with its tool, class and outcome.
    let rows = log_rows(&k).await;
    for (name, class) in [
        ("hearth_list_students", "D1"),
        ("hearth_get_schedule", "D1"),
        ("hearth_get_gradebook", "D2"),
        ("hearth_get_progress", "D2"),
        ("hearth_search_library", "D0"),
    ] {
        assert!(rows.contains(&(format!("mcp:{name}"), class.into(), "ok".into())), "{name}: {rows:?}");
    }
    assert_eq!(rows.iter().filter(|r| r.0 == "mcp:hearth_search_library").count(), 4);
}

#[tokio::test]
async fn textbook_structure_never_carries_answers_or_book_text() {
    let k = Kit::new().await;
    sqlx::query(
        "INSERT INTO answer_key (id,household_id,textbook_id,problem_label,answer) VALUES ('k1',?,?,'1.1.1','secret-answer-forty-two')",
    )
    .bind(&k.guardian.household_id)
    .bind(&k.eli_textbook)
    .execute(&k.app.pool)
    .await
    .unwrap();
    let c = connect(&k, Scope::Read).await;
    let r = call(&c, "hearth_get_textbook_structure", json!({ "textbookId": k.eli_textbook })).await.unwrap();
    assert_eq!(r.is_error, Some(false));
    let v = r.structured_content.unwrap();
    let text = v.to_string();
    assert!(!text.contains("secret-answer-forty-two"), "never the answer key");
    fn keys(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Object(m) => {
                for (k, c) in m {
                    out.push(k.clone());
                    keys(c, out);
                }
            }
            Value::Array(a) => a.iter().for_each(|c| keys(c, out)),
            _ => {}
        }
    }
    let mut all = Vec::new();
    keys(&v, &mut all);
    for bad in ["answer", "answers", "answer_key", "answerKey", "text", "problem_text", "body", "content", "status"] {
        assert!(!all.iter().any(|k| k == bad), "{bad} in {v}");
    }
    // The text copy of the result carries the same allow-listed data.
    assert!(!r.content.iter().any(|c| c.as_text().is_some_and(|t| t.text.contains("secret-answer"))));
}

#[tokio::test]
async fn schedule_drops_notes_and_external_events() {
    let k = Kit::new().await;
    sqlx::query("UPDATE schedule_block SET notes='private-note-sentinel' WHERE id=?")
        .bind(&k.eli_block)
        .execute(&k.app.pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO calendar_link (id,household_id,provider,config_json) VALUES ('link1',?,'google','{}')")
        .bind(&k.guardian.household_id)
        .execute(&k.app.pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO external_event (id,calendar_link_id,external_id,title,start_at,end_at,student_id)
         VALUES ('ev1','link1','x1','Dentist sentinel','2026-11-11T15:00:00Z','2026-11-11T16:00:00Z',?)",
    )
    .bind(&k.eli)
    .execute(&k.app.pool)
    .await
    .unwrap();
    // The UI's own command does show both (that is why apps get a wrapper).
    let ui = k
        .guardian("schedule.listRange", json!({ "from": "2026-11-09T00:00:00Z", "to": "2026-11-16T00:00:00Z" }))
        .await
        .unwrap()
        .to_string();
    assert!(ui.contains("Dentist sentinel") && ui.contains("private-note-sentinel"));

    let c = connect(&k, Scope::Read).await;
    let r = call(&c, "hearth_get_schedule", json!({ "from": "2026-11-09", "to": "2026-11-15", "studentId": k.eli }))
        .await
        .unwrap();
    let v = r.structured_content.unwrap();
    let text = v.to_string();
    assert!(!text.contains("Dentist sentinel") && !text.contains("ext:"), "no external events: {v}");
    assert!(!text.contains("private-note-sentinel") && !text.contains("\"notes\""), "no notes: {v}");
    // Eli's lane plus the together block; June's Phonics is not Eli's.
    let titles: Vec<&str> = v["occurrences"].as_array().unwrap().iter().map(|o| o["title"].as_str().unwrap()).collect();
    assert_eq!(titles, ["Read-aloud", "Math"]);
}

#[tokio::test]
async fn bad_input_is_a_tool_error() {
    let k = Kit::new().await;
    let c = connect(&k, Scope::Read).await;
    let r = call(&c, "hearth_get_schedule", json!({ "from": "nope" })).await.unwrap();
    let text = error_text(&r);
    assert!(text.contains("/from") && text.starts_with("Input doesn't match the schema"), "{text}");
    let r = call(&c, "hearth_list_students", json!({ "everything": true })).await.unwrap();
    error_text(&r);
    // Valid by schema, refused by the handler: still a tool error the model can read.
    let r = call(&c, "hearth_get_schedule", json!({ "from": "2026-11-15", "to": "2026-11-09" })).await.unwrap();
    assert!(error_text(&r).contains("before the first day"));
    let r = call(&c, "hearth_get_schedule", json!({ "from": "2026-01-01", "to": "2026-12-31" })).await.unwrap();
    assert!(error_text(&r).contains("62 days"));
    let r = call(&c, "hearth_get_gradebook", json!({ "studentId": "nobody" })).await.unwrap();
    assert!(error_text(&r).starts_with("Not found"));
    let outcomes: Vec<String> = log_rows(&k).await.into_iter().map(|r| r.2).collect();
    assert_eq!(outcomes, ["invalid_input", "invalid_input", "tool_error", "tool_error", "tool_error"]);
}

#[tokio::test]
async fn a_tool_above_the_apps_scope_is_refused_and_logged() {
    let k = Kit::new().await;
    let c = connect(&k, Scope::Read).await;
    let r = call(&c, "hearth_draft_message", json!({ "kind": "note", "body": "Hi" })).await.unwrap();
    assert!(error_text(&r).contains("Settings → AI → Connected apps"));
    assert_eq!(log_rows(&k).await, [("mcp:hearth_draft_message".into(), "D2".into(), "denied_scope".into())]);
}

#[tokio::test]
async fn unknown_tool_is_a_protocol_error() {
    let k = Kit::new().await;
    let c = connect(&k, Scope::Admin).await;
    match call(&c, "hearth_nope", json!({})).await {
        Err(ServiceError::McpError(e)) => assert_eq!(e.code.0, -32602, "{e:?}"),
        other => panic!("expected a JSON-RPC error, got {other:?}"),
    }
    // Logged under a fixed key, never the name the client sent (Critique A1).
    assert_eq!(log_rows(&k).await, [("mcp:unknown_tool".into(), "D0".into(), "invalid_input".into())]);
}

#[tokio::test]
async fn a_2025_11_25_client_is_answered() {
    let k = Kit::new().await;
    let c = connect_2025(&k, Scope::Read).await;
    assert_eq!(c.peer_info().unwrap().protocol_version, ProtocolVersion::V_2025_11_25);
    assert_eq!(c.list_all_tools().await.unwrap().len(), 9);
    let r = call(&c, "hearth_list_students", json!({})).await.unwrap();
    assert_eq!(r.is_error, Some(false));
}

#[tokio::test]
async fn hosted_refuses_d2_tools() {
    let k = Kit::with_config(|c| c.server.hosted = true).await;
    let c = connect(&k, Scope::Read).await;
    let r = call(&c, "hearth_get_gradebook", json!({ "studentId": k.eli })).await.unwrap();
    assert!(error_text(&r).contains("parental consent"));
    // Planning data (D1) still answers.
    let r = call(&c, "hearth_list_students", json!({})).await.unwrap();
    assert_eq!(r.is_error, Some(false));
    let rows = log_rows(&k).await;
    assert!(
        rows.contains(&("mcp:hearth_get_gradebook".into(), "D2".into(), "denied_hosted_consent".into())),
        "{rows:?}"
    );
    assert!(rows.contains(&("mcp:hearth_list_students".into(), "D1".into(), "ok".into())), "{rows:?}");
}

/// Another household's guardian connects an app (a hosted Hearth: one database). With this
/// household's ids, every read tool refuses or answers with nothing of this household's.
#[tokio::test]
async fn another_households_app_reaches_nothing_of_this_household() {
    let k = Kit::new().await;
    let (_, g) = hearth_core::auth::users::signup_guardian(
        &k.app.pool,
        hearth_core::auth::users::SetupGuardian {
            guardian_name: "Ada".into(),
            login: "ada".into(),
            password: "another long password".into(),
            household_name: "Other Homeschool".into(),
            jurisdiction_id: "US-TX".into(),
            timezone: "America/Chicago".into(),
        },
    )
    .await
    .unwrap();
    let ada = g.actor().unwrap();
    let zed = hearth_core::students::create(
        &k.app.pool,
        &ada,
        hearth_core::students::NewStudent {
            display_name: "Zed".into(),
            birthdate: "2016-04-01".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let c = connect_as(&k, Caller { actor: ada, ..caller(&k, Scope::Read) }).await;
    let cases: Vec<(&str, Value)> = vec![
        ("hearth_list_students", json!({})),
        ("hearth_get_schedule", json!({ "from": "2026-11-09", "to": "2026-11-15" })),
        ("hearth_get_schedule", json!({ "from": "2026-11-09", "to": "2026-11-15", "studentId": k.eli })),
        ("hearth_get_textbook_structure", json!({ "textbookId": k.eli_textbook })),
        ("hearth_list_assignments", json!({})),
        ("hearth_list_assignments", json!({ "studentId": k.eli, "courseId": k.course })),
        ("hearth_get_gradebook", json!({ "studentId": k.eli })),
        ("hearth_get_gradebook", json!({ "studentId": zed.id, "courseId": k.course })),
        ("hearth_get_reading_log", json!({ "studentId": k.eli })),
        ("hearth_get_progress", json!({ "studentId": k.eli })),
        ("hearth_get_compliance", json!({})),
    ];
    let theirs = [
        "Math 5",
        "Treasure Island",
        "Sample Math 5",
        &k.eli,
        &k.june,
        &k.course,
        &k.eli_textbook,
        &k.eli_block,
        &k.eli_assignment,
        &k.eli_reading,
    ];
    let r = call(&c, "hearth_list_students", json!({})).await.unwrap();
    let names: Vec<&str> = r.structured_content.as_ref().unwrap()["students"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Zed"], "only the app's own household");
    for (name, args) in cases {
        let r = call(&c, name, args.clone()).await.unwrap_or_else(|e| panic!("{name} {args}: {e}"));
        let text = serde_json::to_string(&r).unwrap();
        for t in theirs {
            assert!(!text.contains(t), "{name} {args} shows {t}: {text}");
        }
    }
}
