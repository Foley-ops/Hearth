//! Hearth test plugin. Its `report` function does one thing per report id:
//! `students` reads students, `reading` reads the reading log, `note` writes a note,
//! `fetch` makes an HTTP GET to the URL in the input, `spin` loops forever (timeout test).

use extism_pdk::*;
use serde_json::{Value, json};

#[host_fn]
extern "ExtismHost" {
    fn hearth_read(entity: String) -> String;
    fn hearth_write(entity: String, data: String) -> String;
    fn hearth_http_get(url: String) -> String;
}

#[plugin_fn]
pub fn report(input: String) -> FnResult<String> {
    let input: Value = serde_json::from_str(&input)?;
    let id = input["report"].as_str().unwrap_or("");
    let (title, rows): (&str, Vec<Vec<Value>>) = match id {
        "students" => {
            let list: Value = serde_json::from_str(&unsafe { hearth_read("students".into())? })?;
            ("Students", list.as_array().cloned().unwrap_or_default().iter().map(|s| vec![s["displayName"].clone()]).collect())
        }
        "reading" => {
            let list: Value = serde_json::from_str(&unsafe { hearth_read("reading".into())? })?;
            ("Reading", vec![vec![json!(list.as_array().map(|a| a.len()).unwrap_or(0))]])
        }
        "note" => {
            let students: Value = serde_json::from_str(&unsafe { hearth_read("students".into())? })?;
            let sid = students[0]["id"].as_str().unwrap_or("").to_string();
            let out = unsafe { hearth_write("notes".into(), json!({ "studentId": sid, "body": "From the probe" }).to_string())? };
            ("Note", vec![vec![json!(out)]])
        }
        "fetch" => {
            let url = input["url"].as_str().unwrap_or("https://example.org/").to_string();
            let out = unsafe { hearth_http_get(url)? };
            ("Fetch", vec![vec![json!(out)]])
        }
        "spin" => {
            let mut n: u64 = 0;
            loop {
                n = std::hint::black_box(n.wrapping_add(1));
                if n == u64::MAX {
                    break;
                }
            }
            ("Spin", vec![])
        }
        _ => ("Unknown", vec![]),
    };
    Ok(json!({ "title": title, "columns": ["value"], "rows": rows }).to_string())
}
