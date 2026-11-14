//! Printing an accepted document draft (S333, ADR-131): a worksheet, an answer sheet, vocabulary
//! cards or a text becomes a PDF the guardian prints. Only `documents` drafts the guardian already
//! accepted (or edited and accepted) print, so nothing an AI wrote reaches a child's hands before
//! the guardian approved it; an edited draft prints the guardian's version (`keep_edit`).
//!
//! The standard PDF fonts show Latin text only: any other character prints as `?`, and the caller
//! is told which ones (`Printed::unprintable`) so the inbox can say so.

use serde_json::Value;

use super::Draft;
use crate::pdf::{self, Doc, Font, MARGIN, PAGE_W};
use crate::{CoreError, CoreResult};

/// A printed draft.
#[derive(Debug, Clone)]
pub struct Printed {
    /// `slug(title).pdf`, e.g. `fractions-practice-sheet.pdf`.
    pub file_name: String,
    pub bytes: Vec<u8>,
    /// Characters the PDF fonts can't show (printed as `?`), each once.
    pub unprintable: Vec<char>,
}

const CONTENT_W: f32 = PAGE_W - 2.0 * MARGIN;
/// `Doc::table`'s text size.
const TABLE_SIZE: f32 = 9.5;

/// A `Doc` that remembers every text it laid out, to report what can't print.
struct Page {
    doc: Doc,
    seen: String,
}

impl Page {
    fn new(title: &str) -> Page {
        Page { doc: Doc::new(title), seen: String::new() }
    }
    fn note(&mut self, s: &str) {
        self.seen.push_str(s);
        self.seen.push('\n');
    }
    fn heading(&mut self, s: &str, size: f32) {
        self.note(s);
        self.doc.heading(s, size);
    }
    fn text(&mut self, s: &str, size: f32) {
        self.note(s);
        self.doc.text(s, size, Font::Regular);
    }
    /// A table whose cells wrap onto more rows instead of being cut short.
    fn table(&mut self, headers: &[&str], rows: &[Vec<String>], widths: &[f32], gap: bool) {
        let mut lines: Vec<Vec<String>> = vec![];
        for (n, r) in rows.iter().enumerate() {
            if gap && n > 0 {
                lines.push(vec![String::new(); widths.len()]);
            }
            let cols: Vec<Vec<String>> = r
                .iter()
                .zip(widths)
                .map(|(c, w)| {
                    self.note(c);
                    pdf::wrap(c, TABLE_SIZE, Font::Regular, w - 10.0)
                })
                .collect();
            let tall = cols.iter().map(Vec::len).max().unwrap_or(1);
            for i in 0..tall {
                lines.push(cols.iter().map(|c| c.get(i).cloned().unwrap_or_default()).collect());
            }
        }
        for h in headers {
            self.note(h);
        }
        self.doc.table(headers, &lines, widths);
    }
}

fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().map(str::trim).unwrap_or_default()
}

/// "Fractions practice sheet!" → "fractions-practice-sheet"; "document" when nothing is left.
pub fn slug(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out: String = out.trim_end_matches('-').chars().take(80).collect();
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() { "document".into() } else { out }
}

/// Print an accepted `documents` draft. Anything else is refused: another kind of draft has
/// nothing to print, and a pending one has not been approved.
pub fn pdf(d: &Draft) -> CoreResult<Printed> {
    if d.target_type.as_deref() != Some("documents") {
        return Err(CoreError::invalid("id", "Only document drafts print"));
    }
    if !matches!(d.status.as_str(), "accepted" | "edited") {
        return Err(CoreError::invalid("id", "Accept this draft first; only accepted documents print"));
    }
    let data = &d.payload["data"];
    let title = match s(data, "title") {
        "" => "Document",
        t => t,
    };
    let mut p = Page::new(title);
    match s(data, "kind") {
        "worksheet" => worksheet(&mut p, title, data),
        "vocabulary" => vocabulary(&mut p, title, data),
        _ => plain(&mut p, title, data),
    }
    let unprintable = pdf::unprintable(&p.seen);
    Ok(Printed { file_name: format!("{}.pdf", slug(title)), bytes: p.doc.finish(), unprintable })
}

/// Name and date lines, the title, the instructions, the worked example in a one-cell table, then
/// each section's problems, numbered on through the sheet, with two ruled lines for work.
fn worksheet(p: &mut Page, title: &str, data: &Value) {
    p.doc.text("Name ______________________________        Date ________________", 11.0, Font::Regular);
    p.doc.space(6.0);
    p.heading(title, 18.0);
    let instructions = s(data, "instructions");
    if !instructions.is_empty() {
        p.text(instructions, 11.0);
    }
    let ex = &data["example"];
    let (problem, solution) = (s(ex, "problem"), s(ex, "solution"));
    if !problem.is_empty() {
        p.doc.space(8.0);
        let mut rows = vec![vec![problem.to_string()]];
        if !solution.is_empty() {
            rows.push(vec![solution.to_string()]);
        }
        p.table(&["Worked example"], &rows, &[CONTENT_W], false);
    }
    let mut n = 0;
    for sec in data["sections"].as_array().into_iter().flatten() {
        let heading = s(sec, "heading");
        if !heading.is_empty() {
            p.heading(heading, 13.0);
        }
        for item in sec["items"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            n += 1;
            p.doc.ensure(60.0);
            p.text(&format!("{n}. {}", item.trim()), 11.0);
            for _ in 0..2 {
                p.doc.space(14.0);
                p.doc.rule();
            }
            p.doc.space(4.0);
        }
    }
}

/// Cards to cut out: one row per word (its meaning and example sentence beside it).
fn vocabulary(p: &mut Page, title: &str, data: &Value) {
    p.heading(title, 18.0);
    let rows: Vec<Vec<String>> = data["cards"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| vec![s(c, "term").to_string(), s(c, "meaning").to_string(), s(c, "example").to_string()])
        .collect();
    if rows.is_empty() {
        let body = s(data, "body");
        if !body.is_empty() {
            p.text(body, 11.0);
        }
        return;
    }
    p.table(&["Word", "Meaning", "Example"], &rows, &[120.0, 190.0, CONTENT_W - 310.0], true);
}

/// The title, the body, then each section's heading and text (answer sheets, texts, letters).
fn plain(p: &mut Page, title: &str, data: &Value) {
    p.heading(title, 18.0);
    let body = s(data, "body");
    if !body.is_empty() {
        p.text(body, 11.0);
    }
    for sec in data["sections"].as_array().into_iter().flatten() {
        let heading = s(sec, "heading");
        if !heading.is_empty() {
            p.heading(heading, 13.0);
        }
        let text = s(sec, "body");
        if !text.is_empty() {
            p.text(text, 11.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn draft(target: &str, status: &str, data: Value) -> Draft {
        Draft {
            id: "d1".into(),
            source: "ai".into(),
            feature_key: "worksheet".into(),
            plugin_id: None,
            target_type: Some(target.into()),
            target_id: None,
            payload_json: String::new(),
            payload: json!({ "op": "create", "data": data }),
            status: status.into(),
            provider_id: None,
            model: None,
            prompt_version: None,
            created_at: "2026-11-13T00:00:00Z".into(),
            decided_at: None,
            decided_by: None,
            mcp_app_id: None,
            mcp_app_name: None,
        }
    }

    fn sheet() -> Value {
        json!({
            "kind": "worksheet",
            "title": "Fractions practice sheet",
            "body": "Show your work.",
            "instructions": "Show your work.",
            "example": { "problem": "1/5 + 2/5", "solution": "Same bottoms: add the tops. 3/5" },
            "sections": [
                { "heading": "Warm up", "items": ["Find 1/2 + 1/4.", "Find 2/3 - 1/3."] },
                { "heading": "Word problems", "items": ["You eat 1/8 of a pie, then 2/8 more. How much? \u{221A}"] },
            ],
        })
    }

    #[test]
    fn only_accepted_documents_print() {
        for status in ["pending", "discarded"] {
            let e = pdf(&draft("documents", status, sheet())).unwrap_err();
            assert!(matches!(&e, CoreError::Invalid { message, .. } if message.contains("Accept this draft first")));
        }
        let e = pdf(&draft("assignments", "accepted", json!({ "title": "x" }))).unwrap_err();
        assert!(matches!(e, CoreError::Invalid { .. }));

        let out = pdf(&draft("documents", "accepted", sheet())).unwrap();
        assert!(out.bytes.starts_with(b"%PDF"));
        assert_eq!(out.file_name, "fractions-practice-sheet.pdf");
        assert_eq!(out.unprintable, ['\u{221A}'], "the square root sign can't print");
        assert!(pdf(&draft("documents", "edited", sheet())).is_ok());
    }

    #[test]
    fn every_kind_prints() {
        let cards = json!({ "kind": "vocabulary", "title": "Words for cells", "body": "cell — a part", "cards": [
            { "term": "cell", "meaning": "The smallest living part of you. ".repeat(6), "example": "You have many." },
            { "term": "nucleus", "meaning": "The center.", "example": "" },
        ] });
        let out = pdf(&draft("documents", "accepted", cards)).unwrap();
        assert!(out.bytes.starts_with(b"%PDF") && out.unprintable.is_empty());
        assert_eq!(out.file_name, "words-for-cells.pdf");
        let text = json!({ "kind": "answer_sheet", "title": "Answers: π day!", "body": "1. 3/4\n2. 1/2",
                           "sections": [{ "heading": "Questions", "body": "Why?" }] });
        let out = pdf(&draft("documents", "accepted", text)).unwrap();
        assert_eq!(out.unprintable, ['π']);
        assert_eq!(out.file_name, "answers-day.pdf");
        // A long worksheet runs onto more pages.
        let items: Vec<String> = (0..40).map(|i| format!("Find {i} + {i}.")).collect();
        let long = json!({ "kind": "worksheet", "title": "Long", "sections": [{ "heading": "All", "items": items }] });
        assert!(pdf(&draft("documents", "accepted", long)).unwrap().bytes.len() > 1000);
    }

    #[test]
    fn slugs() {
        assert_eq!(slug("Fractions practice sheet"), "fractions-practice-sheet");
        assert_eq!(slug("  ¡Hola! 3/4 --- x  "), "hola-3-4-x");
        assert_eq!(slug("π"), "document");
    }
}
