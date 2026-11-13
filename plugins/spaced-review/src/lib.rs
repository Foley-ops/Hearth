//! org.hearth.example.spaced-review (Plugin API v1 §12): on `textbook.section_done`, propose a
//! short review assignment 3 and 10 days later, as drafts the guardian accepts or discards.
//! Spacing review out over days is one of the better-supported study habits; the plugin only
//! suggests, and nothing reaches a child until a guardian accepts it.
use chrono::{Duration, NaiveDate};
use extism_pdk::*;
use serde_json::{Value, json};

#[host_fn("extism:host/user")]
extern "ExtismHost" {
    fn hearth_query(input: String) -> String;
    fn hearth_draft(input: String) -> String;
    fn hearth_now(input: String) -> String;
    fn hearth_log(input: String) -> String;
}

/// Days after the section is done.
const SPACING: [i64; 2] = [3, 10];

fn host(f: unsafe fn(String) -> Result<String, Error>, input: Value) -> FnResult<Value> {
    Ok(serde_json::from_str(&unsafe { f(input.to_string())? })?)
}

fn log(message: String) -> FnResult<()> {
    host(hearth_log, json!({ "level": "info", "message": message }))?;
    Ok(())
}

#[plugin_fn]
pub fn hearth_init(_input: String) -> FnResult<String> {
    Ok(json!({ "ok": true }).to_string())
}

#[plugin_fn]
pub fn on_event(input: String) -> FnResult<String> {
    let i: Value = serde_json::from_str(&input)?;
    if i["event"] != "textbook.section_done" {
        return Ok(json!({ "ok": true }).to_string());
    }
    let p = &i["payload"];
    let (Some(textbook), Some(node), Some(student)) =
        (p["textbook_id"].as_str(), p["node_id"].as_str(), p["student_id"].as_str())
    else {
        return Ok(json!({ "ok": true }).to_string());
    };
    let books = host(hearth_query, json!({ "entity": "textbooks", "fields": ["title", "courseId"], "filter": { "id": textbook } }))?;
    let Some(book) = books["rows"].as_array().and_then(|r| r.first()).cloned() else {
        return Ok(json!({ "ok": true }).to_string());
    };
    let Some(course) = book["courseId"].as_str() else {
        log(format!("{textbook} has no course, so no review was suggested"))?;
        return Ok(json!({ "ok": true }).to_string());
    };
    let now = host(hearth_now, json!({}))?;
    let today = now["local_date"].as_str().or_else(|| now["utc"].as_str().and_then(|u| u.get(..10))).unwrap_or("");
    let today = NaiveDate::parse_from_str(today, "%Y-%m-%d").map_err(|_| Error::msg("no date from hearth_now"))?;
    let title = book["title"].as_str().unwrap_or("textbook");
    for (n, days) in SPACING.iter().enumerate() {
        let due = (today + Duration::days(*days)).format("%Y-%m-%d").to_string();
        let data = json!({
            "courseId": course,
            "studentId": student,
            "structureNodeId": node,
            "title": format!("Quick review {} of 2: {title}", n + 1),
            "steps": [
                { "id": "recall", "label": "Without looking, write down what you remember from this section" },
                { "id": "redo", "label": "Redo 3 problems from the section" }
            ],
            "answerMode": "none",
            "gradingMode": "self",
            "category": "review",
            "dueDate": due,
        });
        host(hearth_draft, json!({ "entity": "assignments", "op": "create", "data": data }))?;
    }
    Ok(json!({ "ok": true }).to_string())
}
