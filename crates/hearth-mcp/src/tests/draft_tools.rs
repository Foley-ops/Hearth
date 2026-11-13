//! S307 Check: a draft tool never changes live data. Draft tools write pending rows to the
//! guardian's drafts inbox and nothing else; the guardian's accept applies them through the normal
//! commands; `hearth_apply_draft` only reports.

use std::collections::BTreeMap;

use hearth_api::testkit::Kit;
use hearth_core::mcp::Scope;
use serde_json::{Value, json};

use super::{CONNECTION, Client, call, caller, connect, connect_as, error_text};

/// Every table of the database except the drafts inbox and the AI log, row by row.
async fn live(k: &Kit) -> BTreeMap<String, Vec<Value>> {
    let mut t = hearth_core::export::snapshot(&k.app.pool).await.unwrap().tables;
    t.remove("ai_draft");
    t.remove("ai_call_log");
    t
}

/// The tables whose rows differ between two snapshots.
fn changed(a: &BTreeMap<String, Vec<Value>>, b: &BTreeMap<String, Vec<Value>>) -> Vec<String> {
    let mut names: Vec<&String> = a.keys().chain(b.keys()).collect();
    names.sort();
    names.dedup();
    names.into_iter().filter(|t| a.get(*t) != b.get(*t)).cloned().collect()
}

async fn scalar_i64(k: &Kit, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(&k.app.pool).await.unwrap()
}

async fn drafts_count(k: &Kit) -> i64 {
    scalar_i64(k, "SELECT COUNT(*) FROM ai_draft").await
}

async fn block_field(k: &Kit, field: &'static str, id: &str) -> String {
    let sql = match field {
        "title" => "SELECT title FROM schedule_block WHERE id=?",
        "start_at" => "SELECT start_at FROM schedule_block WHERE id=?",
        _ => unreachable!(),
    };
    sqlx::query_scalar(sql).bind(id).fetch_one(&k.app.pool).await.unwrap()
}

/// Eli turns in his work, so feedback can be drafted for it (Risk 23).
async fn submit_eli(k: &Kit) {
    k.as_student(&k.eli, "submission.submit", json!({ "id": k.eli_submission })).await.unwrap();
}

async fn eli_category(k: &Kit) -> String {
    sqlx::query_scalar("SELECT category_id FROM schedule_block WHERE id=?")
        .bind(&k.eli_block)
        .fetch_one(&k.app.pool)
        .await
        .unwrap()
}

/// A valid call of every draft tool with the fixture household, and how many drafts it writes.
fn inputs(k: &Kit, cat: &str) -> Vec<(&'static str, Value, usize)> {
    vec![
        (
            "hearth_draft_assignments",
            json!({ "textbookId": k.eli_textbook, "nodeIds": [k.eli_node], "templateKey": "aops-section",
                    "days": ["MO", "WE", "FR"], "startDate": "2026-11-16", "note": "The next section" }),
            1,
        ),
        (
            "hearth_draft_schedule_change",
            json!({ "summary": "A lighter Tuesday", "changes": [
                { "op": "add", "title": "Nature walk", "categoryId": cat, "startAt": "2026-11-12T15:00Z",
                  "durationMin": 30, "studentIds": [k.eli] },
                { "op": "update", "blockId": k.eli_block, "patch": { "title": "Math: ratios" } },
                { "op": "move", "blockId": k.june_block, "occurrenceStart": "2026-11-10T16:00:00Z",
                  "newStart": "2026-11-11T16:00:00Z" },
            ] }),
            3,
        ),
        (
            "hearth_draft_message",
            json!({ "kind": "email", "toLabel": "Co-op leader", "subject": "Friday", "body": "See you Friday." }),
            1,
        ),
        (
            "hearth_draft_feedback",
            json!({ "submissionId": k.eli_submission, "body": "Nice work on 4.3.", "suggestedScore": 5,
                    "criteria": [{ "label": "Accuracy", "score": 5 }] }),
            1,
        ),
        (
            "hearth_draft_report_comments",
            json!({ "studentId": k.eli, "comments": [{ "courseId": k.course, "body": "Eli grew in ratios." }] }),
            1,
        ),
        (
            "hearth_draft_plan",
            json!({ "kind": "unit_study", "title": "Ratios unit", "body": "Two weeks on ratios.", "studentIds": [k.eli],
                    "courseId": k.course, "milestones": [{ "title": "Quiz", "due": "2026-11-20" }],
                    "lessons": [{ "unitId": k.unit, "title": "Ratio tables", "studentId": k.eli, "estMinutes": 30 }] }),
            2,
        ),
    ]
}

/// Call every draft tool; returns each tool's draft ids, in call order.
async fn draft_everything(k: &Kit, c: &Client) -> Vec<(&'static str, Vec<String>)> {
    let cat = eli_category(k).await;
    let mut out = Vec::new();
    for (name, args, n) in inputs(k, &cat) {
        let r = call(c, name, args).await.unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(r.is_error, Some(false), "{name}: {r:?}");
        let v = r.structured_content.clone().unwrap();
        assert_eq!(v["status"], "pending", "{name}");
        assert_eq!(v["where"], "Settings → AI → Drafts inbox", "{name}");
        let ids: Vec<String> =
            v["draftIds"].as_array().unwrap().iter().map(|i| i.as_str().unwrap().to_string()).collect();
        assert_eq!(ids.len(), n, "{name}");
        out.push((name, ids));
    }
    out
}

/// The S307 Check.
#[tokio::test]
async fn draft_tools_never_change_live_data() {
    let k = Kit::new().await;
    submit_eli(&k).await;
    let before = live(&k).await;
    let c = connect(&k, Scope::Admin).await;
    let drafted = draft_everything(&k, &c).await;
    let tools: Vec<&str> = drafted.iter().map(|(t, _)| *t).collect();
    let listed = c.list_all_tools().await.unwrap();
    let draft_tools: Vec<&str> =
        listed.iter().map(|t| t.name.as_ref()).filter(|n| n.starts_with("hearth_draft_")).collect();
    let mut sorted = tools.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, draft_tools, "every draft tool is called");
    // Asking about a pending draft applies nothing either.
    let first = &drafted[0].1[0];
    let r = call(&c, "hearth_apply_draft", json!({ "draftId": first })).await.unwrap();
    assert!(error_text(&r).contains("Waiting for the guardian"));

    let after = live(&k).await;
    assert_eq!(changed(&before, &after), Vec::<String>::new(), "a draft tool changed live data");

    let rows: Vec<(String, String, String, Option<String>)> =
        sqlx::query_as("SELECT status, source, feature_key, mcp_app_id FROM ai_draft ORDER BY created_at, id")
            .fetch_all(&k.app.pool)
            .await
            .unwrap();
    assert_eq!(rows.len(), 1 + 3 + 1 + 1 + 1 + (1 + 1));
    for (status, source, feature_key, app) in &rows {
        assert_eq!(status, "pending");
        assert_eq!(source, "ai");
        assert!(feature_key.starts_with("mcp:hearth_draft_"), "{feature_key}");
        assert_eq!(app.as_deref(), Some(CONNECTION));
    }
}

#[tokio::test]
async fn each_draft_tool_returns_pending_ids_and_the_inbox_lists_them() {
    let k = Kit::new().await;
    submit_eli(&k).await;
    let c = connect(&k, Scope::Draft).await;
    let drafted = draft_everything(&k, &c).await;
    let inbox = k.guardian("draft.list", json!({ "status": "pending" })).await.unwrap();
    let inbox = inbox.as_array().unwrap();
    let by_id = |id: &str| inbox.iter().find(|d| d["id"] == id).unwrap_or_else(|| panic!("{id} not in the inbox"));
    for (tool, ids) in &drafted {
        for id in ids {
            let d = by_id(id);
            assert_eq!(d["source"], "ai");
            assert_eq!(d["featureKey"], format!("mcp:{tool}"));
            assert_eq!(d["mcpAppId"], CONNECTION);
            assert!(d["mcpAppName"].is_null(), "no connection row: the inbox says the app was removed");
            assert!(d["payload"]["op"].is_string() && d["payload"]["data"].is_object(), "{d}");
        }
    }
    assert_eq!(inbox.len(), drafted.iter().map(|(_, ids)| ids.len()).sum::<usize>());

    let ids = |tool: &str| drafted.iter().find(|(t, _)| *t == tool).unwrap().1.clone();
    // Assignments: the commit request, with a preview for the guardian.
    let a = by_id(&ids("hearth_draft_assignments")[0]);
    assert_eq!((a["targetType"].as_str(), a["payload"]["op"].as_str()), (Some("assignments"), Some("generate")));
    assert_eq!(a["payload"]["data"]["textbookId"], json!(k.eli_textbook));
    assert!(a["payload"]["data"].get("note").is_none(), "the note is shown, never applied");
    assert_eq!(a["payload"]["meta"]["note"], "The next section");
    assert_eq!(a["payload"]["meta"]["preview"][0]["structureNodeId"], json!(k.eli_node));
    // Schedule: one draft per change, grouped; the change names the record it shows (Critique A2).
    let s = ids("hearth_draft_schedule_change");
    let (add, update, mv) = (by_id(&s[0]), by_id(&s[1]), by_id(&s[2]));
    let group = &add["payload"]["meta"]["groupId"];
    assert!(group.is_string());
    for d in [add, update, mv] {
        assert_eq!(&d["payload"]["meta"]["groupId"], group);
        assert_eq!(d["payload"]["meta"]["summary"], "A lighter Tuesday");
    }
    assert_eq!(add["payload"]["op"], "create");
    assert!(add["payload"]["data"].get("source").is_none() && add["payload"]["data"].get("rrule").is_none());
    // The schema allows a time without seconds; the draft stores it in full.
    assert_eq!(add["payload"]["data"]["startAt"], "2026-11-12T15:00:00Z");
    assert_eq!(update["payload"]["op"], "update");
    assert_eq!(update["targetId"], json!(k.eli_block));
    assert_eq!(update["payload"]["data"]["id"], json!(k.eli_block));
    assert_eq!(update["payload"]["meta"]["before"]["title"], "Math");
    assert_eq!(mv["payload"]["op"], "move");
    assert_eq!(mv["targetId"], json!(k.june_block));
    assert_eq!(mv["payload"]["data"]["blockId"], json!(k.june_block));
    assert_eq!(mv["payload"]["data"]["scope"], "this");
    assert_eq!(mv["payload"]["meta"]["before"]["title"], "Phonics");
    assert_eq!(mv["payload"]["meta"]["before"]["start"], "2026-11-10T16:00:00Z");
    // Feedback: a comment on the submission; the suggested score is only shown.
    let f = by_id(&ids("hearth_draft_feedback")[0]);
    assert_eq!(f["targetId"], json!(k.eli_submission));
    assert_eq!(
        f["payload"]["data"],
        json!({ "targetType": "submission", "targetId": k.eli_submission, "body": "Nice work on 4.3." })
    );
    assert_eq!(f["payload"]["meta"]["suggestedScore"], 5.0);
    assert_eq!(f["payload"]["meta"]["maxScore"], 6.0);
    // Documents and lessons.
    let rc = by_id(&ids("hearth_draft_report_comments")[0]);
    assert_eq!(rc["targetType"], "documents");
    assert_eq!(rc["payload"]["data"]["title"], "Report comments: Eli");
    let plan = ids("hearth_draft_plan");
    assert_eq!(by_id(&plan[0])["targetType"], "documents");
    assert_eq!(by_id(&plan[1])["targetType"], "lessons");
    assert_eq!(by_id(&plan[1])["payload"]["data"]["unitId"], json!(k.unit));
    let m = by_id(&ids("hearth_draft_message")[0]);
    assert_eq!(m["payload"]["data"]["body"], "See you Friday.");
}

#[tokio::test]
async fn invalid_drafts_write_nothing() {
    let k = Kit::new().await;
    let cat = eli_category(&k).await;
    let c = connect(&k, Scope::Draft).await;
    let refused = |r: &rmcp::model::CallToolResult| error_text(r);

    // One bad change among valid ones: the whole call is refused, nothing is stored.
    let r = call(
        &c,
        "hearth_draft_schedule_change",
        json!({ "changes": [
            { "op": "add", "title": "Nature walk", "categoryId": cat, "startAt": "2026-11-12T15:00:00Z", "durationMin": 30,
              "studentIds": [k.eli] },
            { "op": "add", "title": "Art", "categoryId": "nope", "startAt": "2026-11-12T16:00:00Z", "durationMin": 30,
              "studentIds": [k.eli] },
        ] }),
    )
    .await
    .unwrap();
    assert!(refused(&r).contains("changes[1].categoryId"), "{r:?}");

    // Feedback on work that hasn't been turned in (the Kit's submission is a draft).
    let r =
        call(&c, "hearth_draft_feedback", json!({ "submissionId": k.eli_submission, "body": "Good" })).await.unwrap();
    assert!(refused(&r).contains("turned in"), "{r:?}");

    // A forged update can't name another block in its patch (Critique A2), add a program date or a
    // repeat rule (Critique A3).
    for change in [
        json!({ "op": "update", "blockId": k.eli_block, "patch": { "id": k.june_block, "title": "X" } }),
        json!({ "op": "update", "blockId": k.eli_block, "patch": { "rrule": "FREQ=DAILY" } }),
        json!({ "op": "add", "title": "Window opens", "categoryId": cat, "startAt": "2026-11-12T15:00:00Z",
                "durationMin": 30, "together": true, "source": "program" }),
        json!({ "op": "delete", "blockId": k.eli_block }),
    ] {
        let r = call(&c, "hearth_draft_schedule_change", json!({ "changes": [change] })).await.unwrap();
        assert!(refused(&r).contains("Input doesn't match the schema"), "{change}: {r:?}");
    }
    // A program window's tentative date comes only from the signed feed: an app can't move it.
    let program = hearth_core::scheduler::blocks::insert(
        &k.app.pool,
        &k.guardian.household_id,
        &hearth_core::scheduler::blocks::NewBlock {
            title: "Application window".into(),
            category_id: cat.clone(),
            start_at: "2026-11-12T15:00:00Z".into(),
            duration_min: 30,
            together: true,
            source: Some("program".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .row
    .id;
    for change in [
        json!({ "op": "update", "blockId": program, "patch": { "title": "Moved" } }),
        json!({ "op": "move", "blockId": program, "occurrenceStart": "2026-11-12T15:00:00Z",
                "newStart": "2026-11-13T15:00:00Z" }),
    ] {
        let r = call(&c, "hearth_draft_schedule_change", json!({ "changes": [change] })).await.unwrap();
        assert!(refused(&r).contains("program"), "{r:?}");
    }
    // A move of an occurrence that doesn't exist.
    let r = call(
        &c,
        "hearth_draft_schedule_change",
        json!({ "changes": [{ "op": "move", "blockId": k.eli_block, "occurrenceStart": "2026-11-11T15:00:00Z",
                              "newStart": "2026-11-12T15:00:00Z" }] }),
    )
    .await
    .unwrap();
    assert!(refused(&r).contains("changes[0].occurrenceStart"), "{r:?}");
    // Other tools check live data too.
    let bad: [(&str, Value, &str); 5] = [
        (
            "hearth_draft_assignments",
            json!({ "textbookId": k.eli_textbook, "nodeIds": ["nope"], "templateKey": "aops-section", "days": ["MO"] }),
            "nodeIds",
        ),
        (
            "hearth_draft_report_comments",
            json!({ "studentId": k.eli, "comments": [{ "courseId": "nope", "body": "x" }] }),
            "comments[0].courseId",
        ),
        (
            "hearth_draft_report_comments",
            json!({ "studentId": k.eli, "termId": "nope", "comments": [{ "courseId": k.course, "body": "x" }] }),
            "termId",
        ),
        (
            "hearth_draft_plan",
            json!({ "kind": "unit_study", "title": "T", "body": "", "lessons": [{ "unitId": "nope", "title": "L" }] }),
            "lessons[0].unitId",
        ),
        ("hearth_draft_message", json!({ "kind": "email", "body": "   " }), "body"),
    ];
    for (tool, args, field) in bad {
        let r = call(&c, tool, args).await.unwrap();
        assert!(refused(&r).contains(field), "{tool}: {r:?}");
    }
    // A read-only app can't draft at all.
    let read = connect(&k, Scope::Read).await;
    let r = call(&read, "hearth_draft_message", json!({ "kind": "note", "body": "Hi" })).await.unwrap();
    assert!(refused(&r).contains("access doesn't include"), "{r:?}");

    assert_eq!(drafts_count(&k).await, 0, "a refused call stores no draft");
}

#[tokio::test]
async fn accepting_mcp_drafts_applies_through_the_normal_commands() {
    let k = Kit::new().await;
    submit_eli(&k).await;
    let c = connect(&k, Scope::Draft).await;
    let drafted = draft_everything(&k, &c).await;
    let assignments = scalar_i64(&k, "SELECT COUNT(*) FROM assignment").await;
    let grades = live(&k).await.get("grade").cloned();
    let lessons = scalar_i64(&k, "SELECT COUNT(*) FROM lesson").await;
    // Nothing applied yet.
    assert_eq!(block_field(&k, "title", &k.eli_block).await, "Math");
    assert_eq!(block_field(&k, "start_at", &k.june_block).await, "2026-11-10T16:00:00Z");

    let mut results = BTreeMap::new();
    for (tool, ids) in &drafted {
        for id in ids {
            let out = k.guardian("draft.accept", json!({ "id": id })).await.unwrap_or_else(|e| panic!("{tool}: {e}"));
            assert_eq!(out["draft"]["status"], "accepted", "{tool}");
            results.entry(*tool).or_insert_with(Vec::new).push(out["result"].clone());
        }
    }
    // Schedule: the added block exists, the update changed only the block it named, the move moved June's block.
    let walks: i64 = scalar_i64(&k, "SELECT COUNT(*) FROM schedule_block WHERE title='Nature walk'").await;
    assert_eq!(walks, 1);
    assert_eq!(block_field(&k, "title", &k.eli_block).await, "Math: ratios");
    assert_eq!(block_field(&k, "title", &k.june_block).await, "Phonics");
    assert_eq!(block_field(&k, "start_at", &k.june_block).await, "2026-11-11T16:00:00Z");
    // Assignments: generated from the textbook section.
    assert_eq!(scalar_i64(&k, "SELECT COUNT(*) FROM assignment").await, assignments + 1);
    // Feedback: the guardian's comment on the submission; no grade is set.
    let (author, body): (String, String) =
        sqlx::query_as("SELECT author_id, body FROM comment WHERE target_type='submission' AND target_id=?")
            .bind(&k.eli_submission)
            .fetch_one(&k.app.pool)
            .await
            .unwrap();
    assert_eq!((author.as_str(), body.as_str()), (k.guardian.user_id.as_str(), "Nice work on 4.3."));
    assert_eq!(live(&k).await.get("grade").cloned(), grades, "a feedback draft never grades");
    // A plan's lessons are created; the plan itself, report comments and messages apply nothing.
    assert_eq!(scalar_i64(&k, "SELECT COUNT(*) FROM lesson").await, lessons + 1);
    for tool in ["hearth_draft_message", "hearth_draft_report_comments"] {
        assert_eq!(results[tool], [Value::Null], "{tool}");
    }
    assert_eq!(results["hearth_draft_plan"][0], Value::Null, "the plan document");
    assert_eq!(drafts_count(&k).await, 9);
    let pending = scalar_i64(&k, "SELECT COUNT(*) FROM ai_draft WHERE status='pending'").await;
    assert_eq!(pending, 0);
}

#[tokio::test]
async fn apply_draft_never_applies() {
    let k = Kit::new().await;
    let c = connect(&k, Scope::Admin).await;
    let draft_one = |args: Value| {
        let c = &c;
        async move {
            let r = call(c, "hearth_draft_schedule_change", args).await.unwrap();
            r.structured_content.unwrap()["draftIds"][0].as_str().unwrap().to_string()
        }
    };
    let rename = draft_one(
        json!({ "changes": [{ "op": "update", "blockId": k.eli_block, "patch": { "title": "Math: ratios" } }] }),
    )
    .await;
    let other = draft_one(
        json!({ "changes": [{ "op": "update", "blockId": k.june_block, "patch": { "title": "Phonics: blends" } }] }),
    )
    .await;
    let r = call(&c, "hearth_draft_message", json!({ "kind": "note", "body": "Field trip Friday" })).await.unwrap();
    let note = r.structured_content.unwrap()["draftIds"][0].as_str().unwrap().to_string();
    let before = live(&k).await;

    // Pending: the app is told to wait, and nothing is applied.
    let r = call(&c, "hearth_apply_draft", json!({ "draftId": rename })).await.unwrap();
    assert!(error_text(&r).contains("Waiting for the guardian. Accept it in Hearth → Settings → AI → Drafts inbox."));
    assert_eq!(k.guardian("draft.get", json!({ "id": rename })).await.unwrap()["status"], "pending");
    assert_eq!(changed(&before, &live(&k).await), Vec::<String>::new());
    assert_eq!(block_field(&k, "title", &k.eli_block).await, "Math");

    // After the guardian accepts, the app learns it was applied.
    k.guardian("draft.accept", json!({ "id": rename })).await.unwrap();
    let r = call(&c, "hearth_apply_draft", json!({ "draftId": rename })).await.unwrap();
    assert_eq!(r.is_error, Some(false), "{r:?}");
    let v = r.structured_content.unwrap();
    assert_eq!(v["status"], "applied");
    assert_eq!(v["draftId"], json!(rename));
    assert_eq!(v["edited"], false);
    assert_eq!(v["targetType"], "schedule");
    assert!(v["decidedAt"].is_string());
    // Edited before accepting.
    k.guardian("draft.accept", json!({ "id": note, "data": { "kind": "note", "body": "Field trip Saturday" } }))
        .await
        .unwrap();
    let v = call(&c, "hearth_apply_draft", json!({ "draftId": note })).await.unwrap().structured_content.unwrap();
    assert_eq!(v["edited"], true);
    // Discarded.
    k.guardian("draft.discard", json!({ "id": other })).await.unwrap();
    let r = call(&c, "hearth_apply_draft", json!({ "draftId": other })).await.unwrap();
    assert!(error_text(&r).contains("discarded"), "{r:?}");
    assert_eq!(block_field(&k, "title", &k.june_block).await, "Phonics");

    // Another app's drafts, and drafts no app proposed, are not found.
    let mut stranger = caller(&k, Scope::Admin);
    stranger.connection_id = "conn-other".into();
    let s = connect_as(&k, stranger).await;
    let r = call(&s, "hearth_apply_draft", json!({ "draftId": rename })).await.unwrap();
    assert!(error_text(&r).to_lowercase().contains("not found"), "{r:?}");
    let plugin = hearth_core::drafts::create(
        &k.app.pool,
        &k.guardian.household_id,
        hearth_core::drafts::NewDraft {
            source: hearth_core::drafts::Source::Plugin,
            feature_key: "org.example.p".into(),
            plugin_id: Some("org.example.p".into()),
            target_type: "messages".into(),
            target_id: None,
            payload: json!({ "op": "create", "data": { "body": "x" } }),
            provenance: None,
            mcp_app_id: None,
        },
    )
    .await
    .unwrap();
    let r = call(&c, "hearth_apply_draft", json!({ "draftId": plugin })).await.unwrap();
    assert!(error_text(&r).to_lowercase().contains("not found"), "{r:?}");

    // A read or draft app doesn't see the tool at all.
    for scope in [Scope::Read, Scope::Draft] {
        let tools = connect(&k, scope).await.list_all_tools().await.unwrap();
        assert!(!tools.iter().any(|t| t.name == "hearth_apply_draft"), "{scope:?}");
    }
}
