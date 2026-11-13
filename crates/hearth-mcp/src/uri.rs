//! Hearth resource URIs (AI_INTEGRATION §3.4, ADR-105). A strict grammar: anything that does not
//! match a template exactly is not a resource, so an app can never reach past the four templates
//! with dots, encodings or extra segments.
//!
//! ```text
//! hearth://students/{id}/summary
//! hearth://textbooks/{id}/structure
//! hearth://progress/{studentId}/{range}     range: weeks4 | term | year
//! hearth://compliance/{jurisdiction}        jurisdiction: US-TX style
//! ```

use serde_json::{Value, json};

const SCHEME: &str = "hearth://";

/// The four templates, as the registry names them, with a short programmatic name each.
pub const TEMPLATES: [(&str, &str); 4] = [
    ("hearth://compliance/{jurisdiction}", "compliance"),
    ("hearth://progress/{studentId}/{range}", "progress"),
    ("hearth://students/{id}/summary", "student_summary"),
    ("hearth://textbooks/{id}/structure", "textbook_structure"),
];

/// A parsed resource URI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResourceRef {
    StudentSummary(String),
    TextbookStructure(String),
    /// Student id and range.
    Progress(String, String),
    Compliance(String),
}

impl ResourceRef {
    /// The URI template this resource is an instance of (the registry's resource name).
    pub fn template(&self) -> &'static str {
        match self {
            Self::Compliance(_) => TEMPLATES[0].0,
            Self::Progress(..) => TEMPLATES[1].0,
            Self::StudentSummary(_) => TEMPLATES[2].0,
            Self::TextbookStructure(_) => TEMPLATES[3].0,
        }
    }

    /// The command payload: the template's variables by name.
    pub fn payload(&self) -> Value {
        match self {
            Self::StudentSummary(id) | Self::TextbookStructure(id) => json!({ "id": id }),
            Self::Progress(student, range) => json!({ "studentId": student, "range": range }),
            Self::Compliance(j) => json!({ "jurisdiction": j }),
        }
    }

    /// The canonical URI.
    pub fn uri(&self) -> String {
        match self {
            Self::StudentSummary(id) => format!("{SCHEME}students/{id}/summary"),
            Self::TextbookStructure(id) => format!("{SCHEME}textbooks/{id}/structure"),
            Self::Progress(student, range) => format!("{SCHEME}progress/{student}/{range}"),
            Self::Compliance(j) => format!("{SCHEME}compliance/{j}"),
        }
    }
}

/// `^[A-Za-z0-9_-]{1,64}$`, the shape of every Hearth id.
fn is_id(s: &str) -> bool {
    (1..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// `^[A-Z]{2}(-[A-Z0-9]{1,3})?$`, a jurisdiction such as `US` or `US-TX`.
fn is_jurisdiction(s: &str) -> bool {
    let (country, region) = match s.split_once('-') {
        Some((c, r)) => (c, Some(r)),
        None => (s, None),
    };
    country.len() == 2
        && country.bytes().all(|b| b.is_ascii_uppercase())
        && region.is_none_or(|r| {
            (1..=3).contains(&r.len()) && r.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        })
}

fn is_range(s: &str) -> bool {
    matches!(s, "weeks4" | "term" | "year")
}

/// Parse a resource URI. `None` for anything that is not exactly one of the templates.
pub fn parse(uri: &str) -> Option<ResourceRef> {
    let rest = uri.strip_prefix(SCHEME)?;
    if rest.contains(['?', '#', '%']) {
        return None;
    }
    let parts: Vec<&str> = rest.split('/').collect();
    if parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    match parts.as_slice() {
        ["students", id, "summary"] if is_id(id) => Some(ResourceRef::StudentSummary(id.to_string())),
        ["textbooks", id, "structure"] if is_id(id) => Some(ResourceRef::TextbookStructure(id.to_string())),
        ["progress", id, range] if is_id(id) && is_range(range) => {
            Some(ResourceRef::Progress(id.to_string(), range.to_string()))
        }
        ["compliance", j] if is_jurisdiction(j) => Some(ResourceRef::Compliance(j.to_string())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_four_templates_parse_and_round_trip() {
        for (uri, want) in [
            ("hearth://students/s_1-a/summary", ResourceRef::StudentSummary("s_1-a".into())),
            ("hearth://textbooks/T9/structure", ResourceRef::TextbookStructure("T9".into())),
            ("hearth://progress/s1/weeks4", ResourceRef::Progress("s1".into(), "weeks4".into())),
            ("hearth://progress/s1/term", ResourceRef::Progress("s1".into(), "term".into())),
            ("hearth://progress/s1/year", ResourceRef::Progress("s1".into(), "year".into())),
            ("hearth://compliance/US-TX", ResourceRef::Compliance("US-TX".into())),
            ("hearth://compliance/US", ResourceRef::Compliance("US".into())),
            ("hearth://compliance/CA-ON1", ResourceRef::Compliance("CA-ON1".into())),
        ] {
            let got = parse(uri).unwrap_or_else(|| panic!("{uri}"));
            assert_eq!(got, want, "{uri}");
            assert_eq!(got.uri(), uri);
            assert!(TEMPLATES.iter().any(|(t, _)| *t == got.template()));
        }
        assert_eq!(
            parse("hearth://progress/s1/term").unwrap().payload(),
            json!({ "studentId": "s1", "range": "term" })
        );
    }

    #[test]
    fn anything_else_is_not_a_resource() {
        let long = format!("hearth://students/{}/summary", "a".repeat(65));
        for uri in [
            "",
            "hearth://",
            "hearth://nope",
            "https://students/s1/summary",
            "HEARTH://students/s1/summary",
            "hearth://students/../summary",
            "hearth://students/./summary",
            "hearth://students/s1/summary?y",
            "hearth://students/s1/summary#x",
            "hearth://students/s%2F1/summary",
            "hearth://students//summary",
            "hearth://students/s1/summary/",
            "hearth://students/s1/summary/extra",
            "hearth://students/s 1/summary",
            "hearth://students/s1",
            "hearth://textbooks/t1/text",
            "hearth://progress/s1/decade",
            "hearth://progress/s1",
            "hearth://compliance/us-tx",
            "hearth://compliance/USA",
            "hearth://compliance/US-TEXAS",
            "hearth://compliance/US-",
            "hearth://compliance/US-TX/extra",
            "hearth://students/é/summary",
            long.as_str(),
        ] {
            assert_eq!(parse(uri), None, "{uri}");
        }
    }
}
