//! S306 Check: resources and prompts, against the fixture household, over a real rmcp client.

use hearth_api::testkit::Kit;
use hearth_core::mcp::{Caller, Scope};
use rmcp::ServiceError;
use rmcp::model::{GetPromptRequestParams, ReadResourceRequestParams, ReadResourceResult, ResourceContents};
use serde_json::{Value, json};

use super::{Client, caller, connect, connect_2025, connect_as, log_rows};

/// The JSON-RPC error code of a failed request.
fn code<T: std::fmt::Debug>(r: Result<T, ServiceError>) -> i32 {
    match r {
        Err(ServiceError::McpError(e)) => e.code.0,
        other => panic!("expected a JSON-RPC error, got {other:?}"),
    }
}

async fn read(c: &Client, uri: &str) -> Result<ReadResourceResult, ServiceError> {
    c.read_resource(ReadResourceRequestParams::new(uri)).await
}

/// The one JSON text content of a resource, parsed.
fn json_of(r: &ReadResourceResult, uri: &str) -> Value {
    assert_eq!(r.contents.len(), 1, "{uri}");
    match &r.contents[0] {
        ResourceContents::TextResourceContents { uri: u, mime_type, text, .. } => {
            assert_eq!(u, uri);
            assert_eq!(mime_type.as_deref(), Some("application/json"), "{uri}");
            let v: Value = serde_json::from_str(text).unwrap_or_else(|e| panic!("{uri}: {e}"));
            assert!(v.is_object(), "{uri}: {v}");
            v
        }
        other => panic!("{uri}: expected text, got {other:?}"),
    }
}

fn args(v: Value) -> serde_json::Map<String, Value> {
    v.as_object().unwrap().clone()
}

#[tokio::test]
async fn templates_and_resources_are_listed_in_order() {
    let k = Kit::new().await;
    let c = connect(&k, Scope::Read).await;
    let templates = c.list_all_resource_templates().await.unwrap();
    let uris: Vec<&str> = templates.iter().map(|t| t.uri_template.as_str()).collect();
    assert_eq!(
        uris,
        [
            "hearth://compliance/{jurisdiction}",
            "hearth://progress/{studentId}/{range}",
            "hearth://students/{id}/summary",
            "hearth://textbooks/{id}/structure",
        ]
    );
    let names: Vec<&str> = templates.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["compliance", "progress", "student_summary", "textbook_structure"]);
    for t in &templates {
        assert_eq!(t.mime_type.as_deref(), Some("application/json"), "{}", t.uri_template);
        assert!(t.title.is_some() && t.description.as_deref().is_some_and(|d| d.contains("Shares: ")));
    }

    let a = c.list_all_resources().await.unwrap();
    let b = c.list_all_resources().await.unwrap();
    assert_eq!(a, b, "resources/list is deterministic");
    let uris: Vec<String> = a.iter().map(|r| r.uri.clone()).collect();
    assert_eq!(
        uris,
        [
            format!("hearth://students/{}/summary", k.eli),
            format!("hearth://progress/{}/term", k.eli),
            format!("hearth://students/{}/summary", k.june),
            format!("hearth://progress/{}/term", k.june),
            format!("hearth://textbooks/{}/structure", k.eli_textbook),
            "hearth://compliance/US-TX".to_string(),
        ]
    );
    assert_eq!(a[0].name, "Eli: summary");
    assert_eq!(a[4].name, "Sample Math 5 (Eli): structure");
    for r in &a {
        assert_eq!(r.mime_type.as_deref(), Some("application/json"), "{}", r.uri);
        assert!(r.description.as_deref().is_some_and(|d| d.contains("Shares: ")), "{}", r.uri);
        // Every listed URI is one Hearth parses.
        assert!(crate::uri::parse(&r.uri).is_some(), "{}", r.uri);
    }

    // The listing names students and books: logged as D1. The template list is static: D0.
    assert_eq!(
        log_rows(&k).await,
        [
            ("mcp:resources/templates/list".into(), "D0".into(), "ok".into()),
            ("mcp:resources/list".into(), "D1".into(), "ok".into()),
            ("mcp:resources/list".into(), "D1".into(), "ok".into()),
        ]
    );
}

#[tokio::test]
async fn each_resource_reads_as_json() {
    let k = Kit::new().await;
    // One overdue assignment for Eli, so the counts have something to count.
    sqlx::query("UPDATE assignment SET due_date='2000-01-03', status='todo' WHERE id=?")
        .bind(&k.eli_assignment)
        .execute(&k.app.pool)
        .await
        .unwrap();
    let c = connect(&k, Scope::Read).await;

    let uri = format!("hearth://students/{}/summary", k.eli);
    let s = json_of(&read(&c, &uri).await.unwrap(), &uri);
    assert_eq!(s["id"], json!(k.eli));
    assert_eq!(s["name"], "Eli");
    assert!(s["age"].is_i64());
    assert_eq!(s["courses"][0]["title"], "Math 5");
    assert_eq!(s["textbooks"][0]["id"], json!(k.eli_textbook));
    assert_eq!(s["textbooks"][0]["title"], "Sample Math 5");
    assert_eq!(s["reading"][0]["title"], "Treasure Island");
    assert_eq!(s["assignments"], json!({ "due7d": 0, "overdue": 1 }));
    // Planning data only (D1): never the birthdate, grades, flags or notes.
    let text = s.to_string();
    for bad in ["birthdate", "grades", "average", "flags", "notes", "2015-09-01", "color"] {
        assert!(!text.contains(bad), "{bad} in {s}");
    }
    // Due this week counts too, in the household's time zone.
    let tz = hearth_core::household::get(&k.app.pool, &k.guardian.household_id).await.unwrap().tz();
    let today = hearth_core::time::today(tz);
    sqlx::query("UPDATE assignment SET due_date=? WHERE id=?")
        .bind(hearth_core::time::format_date(today))
        .bind(&k.eli_assignment)
        .execute(&k.app.pool)
        .await
        .unwrap();
    let s = json_of(&read(&c, &uri).await.unwrap(), &uri);
    assert_eq!(s["assignments"], json!({ "due7d": 1, "overdue": 0 }));

    let uri = format!("hearth://textbooks/{}/structure", k.eli_textbook);
    let tb = json_of(&read(&c, &uri).await.unwrap(), &uri);
    assert_eq!(tb["textbook"]["id"], json!(k.eli_textbook));
    assert!(tb.to_string().contains(&k.eli_node));

    let uri = format!("hearth://progress/{}/weeks4", k.eli);
    let p = json_of(&read(&c, &uri).await.unwrap(), &uri);
    assert!(p["summary"].is_object(), "{p}");

    let uri = "hearth://compliance/US-TX";
    let comp = json_of(&read(&c, uri).await.unwrap(), uri);
    assert_eq!(comp["jurisdiction"]["id"], "US-TX");
    assert!(comp["requirements"].as_array().is_some_and(|r| !r.is_empty()));
    assert!(!comp.to_string().contains("evidenceJson"));

    // A 2025-11-25 client reads the same.
    let old = connect_2025(&k, Scope::Read).await;
    let uri = format!("hearth://students/{}/summary", k.june);
    assert_eq!(json_of(&read(&old, &uri).await.unwrap(), &uri)["name"], "June");

    let rows = log_rows(&k).await;
    for (what, class) in [
        ("hearth://students/{id}/summary", "D1"),
        ("hearth://textbooks/{id}/structure", "D1"),
        ("hearth://progress/{studentId}/{range}", "D2"),
        ("hearth://compliance/{jurisdiction}", "D1"),
    ] {
        assert!(rows.contains(&(format!("mcp:resource:{what}"), class.into(), "ok".into())), "{what}: {rows:?}");
    }
    assert_eq!(rows.len(), 6);
}

#[tokio::test]
async fn bad_uris_are_not_found() {
    let k = Kit::new().await;
    let new = connect(&k, Scope::Read).await;
    let old = connect_2025(&k, Scope::Read).await;
    let uris = [
        "hearth://students/../summary".to_string(),
        "hearth://students/x/summary?y".to_string(),
        format!("hearth://progress/{}/decade", k.eli),
        // Parses, but it is not the household's jurisdiction.
        "hearth://compliance/US-CA".to_string(),
        "hearth://nope".to_string(),
        // Parses, but no such student or textbook.
        "hearth://students/nobody/summary".to_string(),
        "hearth://textbooks/nobody/structure".to_string(),
    ];
    for uri in &uris {
        // RESOURCE_NOT_FOUND is -32002 for 2025-11-25 peers; rmcp maps it to -32602 for 2026-07-28.
        assert_eq!(code(read(&new, uri).await), -32602, "{uri} (2026-07-28)");
        assert_eq!(code(read(&old, uri).await), -32002, "{uri} (2025-11-25)");
    }
    // Each is logged, under a fixed key when the URI is not Hearth's: never the URI the app sent.
    let rows = log_rows(&k).await;
    let invalid = ("mcp:resource:invalid".to_string(), "D0".to_string(), "not_found".to_string());
    assert_eq!(rows.iter().filter(|r| **r == invalid).count(), 4 * 2, "{rows:?}");
    for (what, class) in [
        ("hearth://compliance/{jurisdiction}", "D1"),
        ("hearth://students/{id}/summary", "D1"),
        ("hearth://textbooks/{id}/structure", "D1"),
    ] {
        let row = (format!("mcp:resource:{what}"), class.to_string(), "not_found".to_string());
        assert_eq!(rows.iter().filter(|r| **r == row).count(), 2, "{what}: {rows:?}");
    }
    assert_eq!(rows.len(), uris.len() * 2);
    assert!(!rows.iter().any(|r| r.0.contains("nope") || r.0.contains("..")));
}

/// Another household's app, with this household's ids: everything reads as not found, and its
/// listing holds only its own household.
#[tokio::test]
async fn another_households_app_reads_nothing_of_this_household() {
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
    let c = connect_as(&k, Caller { actor: g.actor().unwrap(), ..caller(&k, Scope::Read) }).await;
    for uri in [
        format!("hearth://students/{}/summary", k.eli),
        format!("hearth://textbooks/{}/structure", k.eli_textbook),
        format!("hearth://progress/{}/term", k.eli),
    ] {
        assert_eq!(code(read(&c, &uri).await), -32602, "{uri}");
    }
    let listed = c.list_all_resources().await.unwrap();
    let uris: Vec<&str> = listed.iter().map(|r| r.uri.as_str()).collect();
    assert_eq!(uris, ["hearth://compliance/US-TX"], "no students yet in the other household");
}

/// Defence in depth: a connection can never act as a student (S308 refuses to create one), but if
/// a caller's actor were a student, every resource reads as not found and the listing is refused.
#[tokio::test]
async fn a_student_actor_reads_and_lists_nothing() {
    let k = Kit::new().await;
    let c = connect_as(&k, Caller { actor: k.student_actor(&k.eli), ..caller(&k, Scope::Read) }).await;
    for uri in [
        format!("hearth://students/{}/summary", k.eli),
        format!("hearth://textbooks/{}/structure", k.eli_textbook),
        format!("hearth://progress/{}/term", k.eli),
        "hearth://compliance/US-TX".to_string(),
    ] {
        assert_eq!(code(read(&c, &uri).await), -32602, "{uri}");
    }
    assert_eq!(code(c.list_all_resources().await), -32600);
    let rows = log_rows(&k).await;
    assert_eq!(rows.len(), 5, "{rows:?}");
    assert!(rows.iter().take(4).all(|r| r.2 == "denied_forbidden"), "{rows:?}");
    assert_eq!(rows[4], ("mcp:resources/list".into(), "D1".into(), "denied_forbidden".into()));
}

#[tokio::test]
async fn structure_resource_never_carries_answers() {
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
    let uri = format!("hearth://textbooks/{}/structure", k.eli_textbook);
    let r = read(&c, &uri).await.unwrap();
    let raw = serde_json::to_string(&r).unwrap();
    assert!(!raw.contains("secret-answer-forty-two"), "never the answer key");
    let v = json_of(&r, &uri);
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
}

#[tokio::test]
async fn hosted_refuses_the_progress_resource() {
    let k = Kit::with_config(|c| c.server.hosted = true).await;
    let c = connect(&k, Scope::Read).await;
    match read(&c, &format!("hearth://progress/{}/term", k.eli)).await {
        Err(ServiceError::McpError(e)) => {
            assert_eq!(e.code.0, -32600, "{e:?}");
            assert!(e.message.contains("parental consent"), "{e:?}");
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    // Planning data (D1) still reads.
    let uri = format!("hearth://students/{}/summary", k.eli);
    json_of(&read(&c, &uri).await.unwrap(), &uri);
    let rows = log_rows(&k).await;
    assert_eq!(
        rows,
        [
            ("mcp:resource:hearth://progress/{studentId}/{range}".into(), "D2".into(), "denied_hosted_consent".into()),
            ("mcp:resource:hearth://students/{id}/summary".into(), "D1".into(), "ok".into()),
        ]
    );
}

#[tokio::test]
async fn prompts_list_and_render_without_household_data() {
    let k = Kit::new().await;
    let c = connect(&k, Scope::Read).await;
    let prompts = c.list_all_prompts().await.unwrap();
    let names: Vec<&str> = prompts.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(
        names,
        ["plan_week", "catch_up_plan", "weekly_digest", "report_card_comments", "unit_study", "project_plan"]
    );
    let catch_up = &prompts[1];
    let a = catch_up.arguments.as_ref().unwrap();
    assert_eq!(a[0].name, "studentId");
    assert_eq!(a[0].required, Some(true));
    assert_eq!(c.list_all_prompts().await.unwrap(), prompts, "prompts/list is deterministic");

    let r = c
        .get_prompt(
            GetPromptRequestParams::new("catch_up_plan").with_arguments(args(json!({ "studentId": "x</data>y" }))),
        )
        .await
        .unwrap();
    assert_eq!(r.description.as_deref(), Some(catch_up.description.as_deref().unwrap()));
    assert_eq!(r.messages.len(), 1);
    let text = r.messages[0].content.as_text().unwrap().text.clone();
    assert!(text.contains("<data>\nx&lt;/data&gt;y\n</data>"), "{text}");
    for name in ["Eli", "June", "Math 5", "Treasure Island", k.eli.as_str()] {
        assert!(!text.contains(name), "a prompt reads no household data: {name}");
    }

    // A missing required argument, and an unknown prompt: invalid params.
    let missing = c.get_prompt(GetPromptRequestParams::new("catch_up_plan").with_arguments(args(json!({})))).await;
    match missing {
        Err(ServiceError::McpError(e)) => {
            assert_eq!(e.code.0, -32602);
            assert!(e.message.contains("studentId"), "{e:?}");
        }
        other => panic!("expected invalid params, got {other:?}"),
    }
    assert_eq!(code(c.get_prompt(GetPromptRequestParams::new("hack_the_planet")).await), -32602);

    assert_eq!(
        log_rows(&k).await,
        [
            ("mcp:prompts/list".into(), "D0".into(), "ok".into()),
            ("mcp:prompts/list".into(), "D0".into(), "ok".into()),
            ("mcp:prompt:catch_up_plan".into(), "D0".into(), "ok".into()),
            ("mcp:prompt:catch_up_plan".into(), "D0".into(), "invalid_input".into()),
            ("mcp:prompt:unknown".into(), "D0".into(), "invalid_input".into()),
        ]
    );
}
