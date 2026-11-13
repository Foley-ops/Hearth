//! Checking structured answers (AI_INTEGRATION §4.1): small local models are less reliable at
//! producing valid JSON for complex schemas, so every structured answer is checked against its JSON
//! Schema; a bad one gets one repair attempt with the errors, then the feature's fallback.

pub use jsonschema::Validator;
use serde_json::Value;

use super::types::Message;
use crate::{CoreError, CoreResult};

/// What a feature does when a structured answer is still wrong after the repair attempt.
#[derive(Debug, Clone, PartialEq)]
pub enum Fallback {
    /// Report that the answer could not be used.
    Fail,
    /// Return the text as `{text, unstructured: true}` for the guardian to read.
    Text,
    /// Ask once more with this simpler schema.
    Schema(Value),
}

/// The largest schema Hearth sends.
pub const MAX_SCHEMA: usize = 32 * 1024;

/// Check a schema before any call: it must compile and be small.
pub fn compile(schema: &Value) -> CoreResult<jsonschema::Validator> {
    if schema.to_string().len() > MAX_SCHEMA {
        return Err(CoreError::invalid("schema", "The answer schema is too large"));
    }
    jsonschema::validator_for(schema)
        .map_err(|e| CoreError::invalid("schema", format!("The answer schema is not valid: {e}")))
}

/// The JSON in a model's text: the whole text, or inside a ``` fence, or the first balanced
/// top-level object or array.
pub fn extract_json(text: &str) -> Result<Value, String> {
    let t = text.trim();
    if let Ok(v) = serde_json::from_str(t) {
        return Ok(v);
    }
    let unfenced = t
        .strip_prefix("```json")
        .or_else(|| t.strip_prefix("```JSON"))
        .or_else(|| t.strip_prefix("```"))
        .and_then(|s| s.rsplit_once("```").map(|(body, _)| body))
        .map(str::trim);
    if let Some(body) = unfenced
        && let Ok(v) = serde_json::from_str(body)
    {
        return Ok(v);
    }
    // The first balanced {…} or […], minding strings.
    let bytes = t.as_bytes();
    let Some(start) = t.find(['{', '[']) else { return Err("the answer has no JSON".into()) };
    let (mut depth, mut in_str, mut esc) = (0i32, false, false);
    for (i, &b) in bytes.iter().enumerate().skip(start) {
        if in_str {
            match b {
                _ if esc => esc = false,
                b'\\' => esc = true,
                b'"' => in_str = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' | b'[' => depth += 1,
            b'}' | b']' => {
                depth -= 1;
                if depth == 0 {
                    return serde_json::from_str(&t[start..=i])
                        .map_err(|e| format!("the answer's JSON does not parse: {e}"));
                }
            }
            _ => {}
        }
    }
    Err("the answer's JSON is not finished".into())
}

/// Up to five errors, as "/path: message".
pub fn check(v: &jsonschema::Validator, value: &Value) -> Result<(), Vec<String>> {
    let errs: Vec<String> = v
        .iter_errors(value)
        .take(5)
        .map(|e| {
            let at = e.instance_path().to_string();
            format!("{}: {e}", if at.is_empty() { "/" } else { &at })
        })
        .collect();
    if errs.is_empty() { Ok(()) } else { Err(errs) }
}

/// A new user turn asking for corrected JSON. The bad answer is quoted as data, never as an
/// assistant turn (current models reject prefilled answers).
pub fn repair_message(bad: &str, errors: &[String]) -> Message {
    let bad: String = bad.chars().take(8000).collect();
    Message::user(format!(
        "Your previous answer did not match the required JSON Schema.\n\nProblems:\n{}\n\nYour previous answer, as data:\n```\n{}\n```\n\nReply with only the corrected JSON.",
        errors.iter().map(|e| format!("- {e}")).collect::<Vec<_>>().join("\n"),
        bad.replace("```", "'''")
    ))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn json_found_in_fences_and_prose() {
        assert_eq!(extract_json("{\"sum\": 5}").unwrap(), json!({ "sum": 5 }));
        assert_eq!(extract_json("```json\n{\"sum\": 5}\n```").unwrap(), json!({ "sum": 5 }));
        assert_eq!(
            extract_json("Sure! Here it is: {\"a\": \"}\", \"b\": [1]} Hope that helps.").unwrap(),
            json!({ "a": "}", "b": [1] })
        );
        assert!(extract_json("{\"sum\": fi").is_err());
        assert!(extract_json("no json here").is_err());
    }

    #[test]
    fn errors_name_the_path() {
        let v =
            compile(&json!({ "type": "object", "properties": { "sum": { "type": "integer" } }, "required": ["sum"] }))
                .unwrap();
        assert!(check(&v, &json!({ "sum": 5 })).is_ok());
        let e = check(&v, &json!({ "sum": "five" })).unwrap_err();
        assert!(e[0].starts_with("/sum: "), "{e:?}");
        assert!(check(&v, &json!({})).unwrap_err()[0].starts_with("/: "));
    }

    #[test]
    fn bad_or_huge_schemas_are_refused() {
        assert!(compile(&json!({ "type": 12 })).is_err());
        let huge = json!({ "description": "x".repeat(MAX_SCHEMA + 1) });
        assert!(compile(&huge).is_err());
    }

    #[test]
    fn the_repair_turn_quotes_the_answer_as_data() {
        let m = repair_message("```{\"sum\": fi```", &["/sum: not a number".into()]);
        let crate::ai::types::Part::Text(t) = &m.parts[0] else { panic!() };
        assert!(t.contains("- /sum: not a number") && t.contains("'''{\"sum\": fi'''"));
        assert_eq!(m.role, crate::ai::types::Role::User);
    }
}
