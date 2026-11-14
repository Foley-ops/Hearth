//! What a plugin may ask the gateway (`hearth_ai_complete`, PLUGIN_API §6):
//! `{ prompt_template, input? } | { messages: [{role, content}] }`, an optional `schema`, and a
//! required `data_class` of D0–D2.
//!
//! A plugin cannot claim its data is less sensitive than what it can read: the class is raised to
//! what its grants let it see (`floor_class`). Each plugin is switched on by its own setting,
//! `plugin:<id>`, off by default.

use serde_json::Value;

use super::DataClass;
use super::gateway::PromptInput;
use super::types::{Message, Part, Role};
use super::validate::MAX_SCHEMA;
use crate::{CoreError, CoreResult};

/// The largest message text a plugin may send.
pub const MAX_MESSAGES: usize = 64 * 1024;

#[derive(Debug, Clone)]
pub struct PluginInput {
    pub prompt: PromptInput,
    pub schema: Option<Value>,
    pub declared: DataClass,
}

fn bad(why: &str) -> CoreError {
    CoreError::invalid("ai", why)
}

pub fn parse_input(v: &Value) -> CoreResult<PluginInput> {
    let declared = match v["data_class"].as_str() {
        Some("D3") => return Err(CoreError::forbidden("Plugins cannot send sensitive notes (D3) to a model")),
        Some(c) => DataClass::parse(c).ok_or_else(|| bad("data_class is D0, D1 or D2"))?,
        None => return Err(bad("data_class is required (D0, D1 or D2)")),
    };
    let schema = match &v["schema"] {
        Value::Null => None,
        s if s.to_string().len() > MAX_SCHEMA => return Err(bad("the schema is too large")),
        s => Some(s.clone()),
    };
    let prompt = if let Some(t) = v["prompt_template"].as_str() {
        let input = match &v["input"] {
            Value::Null => Value::Object(Default::default()),
            i => i.clone(),
        };
        PromptInput::Template { feature: t.to_string(), input, images: vec![], turns: vec![] }
    } else {
        let list = v["messages"].as_array().ok_or_else(|| bad("send prompt_template or messages"))?;
        if list.is_empty() {
            return Err(bad("messages is empty"));
        }
        let mut total = 0;
        let mut messages = vec![];
        for m in list {
            let role = match m["role"].as_str() {
                Some("user") => Role::User,
                Some("assistant") => Role::Assistant,
                _ => return Err(bad("a message's role is user or assistant")),
            };
            let content = m["content"].as_str().ok_or_else(|| bad("a message's content is text"))?;
            total += content.len();
            messages.push(Message { role, parts: vec![Part::Text(content.to_string())] });
        }
        if total > MAX_MESSAGES {
            return Err(bad("the messages are too long"));
        }
        PromptInput::Messages { system: None, messages }
    };
    Ok(PluginInput { prompt, schema, declared })
}

/// The least sensitive class a plugin's request can be, from what its grants let it read: student
/// work or anything about it makes D2; other household data D1; nothing D0.
pub fn floor_class(granted: &[String]) -> DataClass {
    const STUDENT_WORK: [&str; 6] =
        ["read:submissions", "read:grades", "read:progress", "read:portfolio", "read:reading", "read:assignments"];
    let d2 = granted.iter().any(|g| {
        STUDENT_WORK.contains(&g.as_str())
            || g.starts_with("events:assignment.")
            || g.starts_with("events:reading.")
            || g.starts_with("events:progress.")
    });
    if d2 {
        return DataClass::D2;
    }
    if granted.iter().any(|g| g.starts_with("read:") || g.starts_with("events:")) {
        return DataClass::D1;
    }
    DataClass::D0
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn inputs_are_checked() {
        let ok =
            parse_input(&json!({ "messages": [{ "role": "user", "content": "Hi" }], "data_class": "D1" })).unwrap();
        assert_eq!(ok.declared, DataClass::D1);
        let t = parse_input(&json!({ "prompt_template": "x", "data_class": "D0" })).unwrap();
        assert!(matches!(t.prompt, PromptInput::Template { ref feature, .. } if feature == "x"));
        assert!(matches!(
            parse_input(&json!({ "messages": [{ "role": "user", "content": "x" }], "data_class": "D3" })),
            Err(CoreError::Forbidden(_))
        ));
        for bad in [
            json!({ "messages": [{ "role": "user", "content": "x" }] }),
            json!({ "messages": [{ "role": "system", "content": "x" }], "data_class": "D0" }),
            json!({ "messages": [{ "role": "user", "content": 5 }], "data_class": "D0" }),
            json!({ "messages": [], "data_class": "D0" }),
            json!({ "data_class": "D0" }),
            json!({ "messages": [{ "role": "user", "content": "x".repeat(MAX_MESSAGES + 1) }], "data_class": "D0" }),
        ] {
            assert!(parse_input(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_class_follows_what_a_plugin_can_read() {
        let g = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(floor_class(&g(&["ai:complete"])), DataClass::D0);
        assert_eq!(floor_class(&g(&["read:students"])), DataClass::D1);
        assert_eq!(floor_class(&g(&["read:grades"])), DataClass::D2);
        assert_eq!(floor_class(&g(&["events:assignment.graded"])), DataClass::D2);
        assert_eq!(floor_class(&g(&["events:week.started"])), DataClass::D1);
    }
}
