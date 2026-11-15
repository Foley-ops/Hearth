//! Hearth Plugin API v1 test probe. Inputs are the §6 export inputs; `params` choose behaviour.

use extism_pdk::*;
use serde_json::{Value, json};

#[host_fn]
extern "ExtismHost" {
    fn hearth_query(input: String) -> String;
    fn hearth_draft(input: String) -> String;
    fn hearth_kv_get(input: String) -> String;
    fn hearth_kv_set(input: String) -> String;
    fn hearth_kv_delete(input: String) -> String;
    fn hearth_http(input: String) -> String;
    fn hearth_ai_complete(input: String) -> String;
    fn hearth_log(input: String) -> String;
    fn hearth_now(input: String) -> String;
}

fn parse(s: &str) -> FnResult<Value> {
    Ok(serde_json::from_str(s)?)
}

/// Call a host function by name with JSON input; returns its JSON output.
fn host(name: &str, input: &Value) -> FnResult<Value> {
    let i = input.to_string();
    let out = unsafe {
        match name {
            "query" => hearth_query(i)?,
            "draft" => hearth_draft(i)?,
            "kv_get" => hearth_kv_get(i)?,
            "kv_set" => hearth_kv_set(i)?,
            "kv_delete" => hearth_kv_delete(i)?,
            "http" => hearth_http(i)?,
            "ai" => hearth_ai_complete(i)?,
            "log" => hearth_log(i)?,
            _ => hearth_now(i)?,
        }
    };
    parse(&out)
}

fn misbehave(what: &str) -> FnResult<Option<String>> {
    match what {
        "spin" => {
            let mut n: u64 = 0;
            loop {
                n = std::hint::black_box(n.wrapping_add(1));
                if n == u64::MAX {
                    break;
                }
            }
            Ok(None)
        }
        "big" => Ok(Some("x".repeat(6 * 1024 * 1024))),
        "flood" => {
            for _ in 0..20_000 {
                host("log", &json!({ "level": "debug", "message": "x" }))?;
            }
            Ok(None)
        }
        "memory" => {
            let v: Vec<u8> = vec![7u8; 300 * 1024 * 1024];
            Ok(Some(format!("{}", std::hint::black_box(v).len())))
        }
        _ => Ok(None),
    }
}

#[plugin_fn]
pub fn hearth_init(input: String) -> FnResult<String> {
    let i = parse(&input)?;
    // A plugin id ending in `.fail-init` does not start (tests of install refusing it).
    if i["plugin_id"].as_str().is_some_and(|id| id.ends_with(".fail-init")) {
        // It leaves something behind first, to show a refused install cleans up.
        let _ = host("kv_set", &json!({ "key": "left", "value": true }));
        return Err(WithReturnCode::new(Error::msg("init failed on purpose"), 1));
    }
    host("log", &json!({ "level": "info", "message": format!("init {}", i["plugin_id"].as_str().unwrap_or("")) }))?;
    // `config.init_call`: a host function to call at start with `config.init_input` (tests of what
    // hearth_init may reach); a failed call means the plugin does not start.
    if let Some(name) = i["config"]["init_call"].as_str() {
        host(name, &i["config"]["init_input"])?;
    }
    Ok(json!({ "ok": true }).to_string())
}

/// `params.call`: a host function to call with `params.input`; `params.misbehave`: spin/big/memory;
/// `params.then_call`/`then_input`: a second host call; `params.fail`: fail with this text after them.
#[plugin_fn]
pub fn run_action(input: String) -> FnResult<String> {
    let i = parse(&input)?;
    let p = &i["params"];
    if let Some(out) = misbehave(p["misbehave"].as_str().unwrap_or(""))? {
        return Ok(out);
    }
    let result = match p["call"].as_str() {
        Some(name) => host(name, &p["input"])?,
        None => Value::Null,
    };
    if let Some(name) = p["then_call"].as_str() {
        host(name, &p["then_input"])?;
    }
    if let Some(m) = p["fail"].as_str() {
        return Err(WithReturnCode::new(Error::msg(m.to_string()), 1));
    }
    let mut out = json!({ "ok": true, "message": format!("did {}", i["action"].as_str().unwrap_or("")), "result": result });
    // `params.output`: fields copied into the result (drafts, download, message, ok).
    if let Some(extra) = p["output"].as_object() {
        for (k, v) in extra {
            out[k] = v.clone();
        }
    }
    Ok(out.to_string())
}

#[plugin_fn]
pub fn run_report(input: String) -> FnResult<String> {
    let i = parse(&input)?;
    let p = &i["params"];
    if let Some(out) = misbehave(p["misbehave"].as_str().unwrap_or(""))? {
        return Ok(out);
    }
    let rows = host("query", &json!({ "entity": "students", "fields": ["displayName"] }))?;
    let names: Vec<Value> = rows["rows"].as_array().cloned().unwrap_or_default().iter().map(|r| json!([r["displayName"]])).collect();
    Ok(json!({ "ui": "1", "title": "Students", "blocks": [
        { "type": "stat", "label": "Students", "value": names.len() },
        { "type": "table", "columns": ["Name"], "rows": names } ] })
    .to_string())
}

#[plugin_fn]
pub fn render_view(input: String) -> FnResult<String> {
    let i = parse(&input)?;
    Ok(json!({ "ui": "1", "title": format!("View {}", i["view"].as_str().unwrap_or("")), "blocks": [
        { "type": "text", "text": "Hello from the probe." },
        { "type": "button", "label": "Do it", "action": "do_it" } ] })
    .to_string())
}

/// Records each event id in plugin storage; `payload.fail` makes delivery fail;
/// `payload.draft` is returned as a proposed draft.
#[plugin_fn]
pub fn on_event(input: String) -> FnResult<String> {
    let i = parse(&input)?;
    if i["payload"]["fail"] == true {
        return Err(WithReturnCode::new(Error::msg("asked to fail"), 1));
    }
    let seen = host("kv_get", &json!({ "key": "events" }))?;
    let mut list = seen["value"].as_array().cloned().unwrap_or_default();
    list.push(json!({ "id": i["id"], "event": i["event"] }));
    host("kv_set", &json!({ "key": "events", "value": list }))?;
    if !i["payload"]["draft"].is_null() {
        return Ok(json!({ "ok": true, "drafts": [i["payload"]["draft"]] }).to_string());
    }
    Ok(json!({ "ok": true }).to_string())
}
