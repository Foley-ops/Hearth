//! Numbers only from code (AI_INTEGRATION non-negotiable 15): a feature whose prose cites numbers
//! (a digest, a flag explanation, report comments) may only repeat numbers Hearth gave it. This
//! finds the numbers in a model's answer that are not among the numbers it was sent, so the inbox
//! can say "Check numbers". It never blocks: the guardian decides.
//!
//! A number is a run of digits, with optional thousands separators and decimals, standing on its
//! own (`u12`, a ref, is not a number, and neither is `5th`). Numbers compare by value: `97%`, `97`
//! and `97.0` are the same, and `1,200` equals `1200`. A time (`10:30`) or a date (`2026-11-13`)
//! counts as its parts. A spelled-out number ("ninety-seven") is not checked.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use regex::Regex;

fn number() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\b\d{1,3}(?:,\d{3})+(?:\.\d+)?\b|\b\d+(?:\.\d+)?\b").expect("number"))
}

/// A number written as its value: separators removed, `97.0` → `97`, `007` → `7`.
fn value(raw: &str) -> String {
    let plain = raw.replace(',', "");
    match plain.parse::<f64>() {
        Ok(v) if v.is_finite() => format!("{v}"),
        _ => plain,
    }
}

/// Every number in `text`, by value.
pub fn numbers(text: &str) -> BTreeSet<String> {
    number().find_iter(text).map(|m| value(m.as_str())).collect()
}

/// The numbers in `text` (as written) that are not among the numbers in `evidence`, in order,
/// each once.
pub fn unsourced_numbers(text: &str, evidence: &str) -> Vec<String> {
    let known = numbers(evidence);
    let mut out: Vec<String> = vec![];
    for m in number().find_iter(text) {
        let raw = m.as_str().to_string();
        if !known.contains(&value(&raw)) && !out.contains(&raw) {
            out.push(raw);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_compare_by_value() {
        let evidence = r#"{"accuracy":"97","minutes":"1200","at":"10:30","on":"2026-11-13","refs":["u12"]}"#;
        assert!(unsourced_numbers("Eli scored 97% (97.0 exactly) in 1,200 minutes.", evidence).is_empty());
        assert!(unsourced_numbers("At 10:30 on 13 November 2026.", evidence).is_empty());
        assert_eq!(unsourced_numbers("Eli scored 98% then 98% again, and 3.5 hours.", evidence), ["98", "3.5"]);
        // A ref and an ordinal are not numbers; a spelled-out number is not checked.
        assert!(unsourced_numbers("See u7 and the 5th lesson; ninety-nine problems.", evidence).is_empty());
        assert_eq!(unsourced_numbers("12 problems", r#"{"ref":"u12"}"#), ["12"], "u12 is a ref, not 12");
    }
}
