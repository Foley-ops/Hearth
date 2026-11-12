//! Candidate dates from page text, found with each source's configured patterns. Every candidate
//! carries the sentence it came from, so a maintainer can check it against the official page.

use chrono::NaiveDate;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::sources::Source;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Candidate {
    /// `opens` or `closes`.
    pub kind: String,
    pub date: NaiveDate,
    /// Local wall-clock time "HH:MM" when the page states one.
    pub time: Option<String>,
    /// Time zone label as written ("CT").
    pub zone: Option<String>,
    pub pattern: String,
    pub source_url: String,
    /// The sentence the date was read from.
    pub evidence: String,
}

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

/// Visible text of an HTML page: tags dropped, common entities decoded, whitespace collapsed.
pub fn html_text(html: &str) -> String {
    let no_script = Regex::new(r"(?is)<(script|style)[^>]*>.*?</(script|style)>").unwrap().replace_all(html, " ");
    let no_comments = Regex::new(r"(?s)<!--.*?-->").unwrap().replace_all(&no_script, " ");
    // Block-level elements end a line so sentences never run across headings or paragraphs.
    let blocks = Regex::new(r"(?i)</(p|h[1-6]|li|div|title|tr|section|header|footer|nav|main)>|<br\s*/?>")
        .unwrap()
        .replace_all(&no_comments, "\n");
    let text = Regex::new(r"<[^>]+>").unwrap().replace_all(&blocks, " ");
    let text = text
        .replace("&nbsp;", " ")
        .replace("&ndash;", "–")
        .replace("&mdash;", "—")
        .replace("&amp;", "&")
        .replace("&#39;", "'")
        .replace("&rsquo;", "’")
        .replace("&quot;", "\"");
    let spaced = Regex::new(r"[ \t\r\f]+").unwrap().replace_all(&text, " ");
    Regex::new(r"\s*\n\s*").unwrap().replace_all(&spaced, "\n").trim().to_string()
}

fn date_re() -> Regex {
    Regex::new(r"(?i)\b(January|February|March|April|May|June|July|August|September|October|November|December) (\d{1,2}),? (\d{4})").unwrap()
}

fn parse_date(month: &str, day: &str, year: &str) -> Option<NaiveDate> {
    let m = MONTHS.iter().position(|x| x.eq_ignore_ascii_case(month))? as u32 + 1;
    NaiveDate::from_ymd_opt(year.parse().ok()?, m, day.parse().ok()?)
}

/// "9 a.m. CT" / "11:59 p.m. CT" right after a date → ("09:00", Some("CT")).
fn time_after(text: &str) -> (Option<String>, Option<String>) {
    let re =
        Regex::new(r"(?i)^[^.]{0,20}?\b(\d{1,2})(?::(\d{2}))?\s*(a\.?m\.?|p\.?m\.?)\s*(CT|CST|CDT|ET|MT|PT|Central)?")
            .unwrap();
    let Some(c) = re.captures(text) else { return (None, None) };
    let mut h: u32 = c[1].parse().unwrap_or(0);
    let m: u32 = c.get(2).map_or(0, |x| x.as_str().parse().unwrap_or(0));
    let pm = c[3].to_ascii_lowercase().starts_with('p');
    if pm && h < 12 {
        h += 12;
    }
    if !pm && h == 12 {
        h = 0;
    }
    (Some(format!("{h:02}:{m:02}")), c.get(4).map(|z| z.as_str().to_string()))
}

/// The sentence of `text` that contains byte offset `at`.
fn sentence(text: &str, at: usize) -> (usize, &str) {
    let start = text[..at].rfind(['.', '!', '?', '\n']).map_or(0, |i| i + 1);
    // Skip periods inside "a.m." / "p.m." when looking for the end; a line break also ends it.
    let end_re = Regex::new(r"(?i)(?:\b[ap]\.m\.)|[.!?](\s|$)|\n").unwrap();
    let mut end = text.len();
    for m in end_re.find_iter(&text[at..]) {
        if !m.as_str().to_ascii_lowercase().contains(".m.") {
            end = at + m.start() + usize::from(!m.as_str().starts_with('\n'));
            break;
        }
    }
    let raw = &text[start..end];
    let lead = raw.len() - raw.trim_start().len();
    (start + lead, raw.trim())
}

/// Run every pattern of `source` over the page; each match yields one candidate.
// Each source brings its own patterns, so they are compiled per source.
#[allow(clippy::regex_creation_in_loops)]
pub fn candidates(source: &Source, html: &str) -> Vec<Candidate> {
    let text = html_text(html);
    let dates = date_re();
    let closing = Regex::new(r"(?i)deadline|close|extend").unwrap();
    let mut out: Vec<Candidate> = Vec::new();
    for p in &source.extract.patterns {
        let Ok(re) = Regex::new(&p.regex) else { continue };
        for m in re.find_iter(&text) {
            let closes = p.name != "window" || closing.is_match(m.as_str());
            // The date the pattern matched (absolute offset in `text`), then its sentence.
            let Some(first) = dates.find_iter(m.as_str()).last() else { continue };
            let (s_start, sent) = sentence(&text, m.start() + first.start());
            // For an extension ("extended from X to Y") the new date is the last one in the sentence.
            let extended = sent.to_ascii_lowercase().contains("extend");
            let pick = if closes && extended { dates.find_iter(sent).last() } else { None };
            let (at, len) = match pick {
                Some(d) => (s_start + d.start(), d.len()),
                None => (m.start() + first.start(), first.len()),
            };
            let Some(c) = dates.captures(&text[at..at + len]) else { continue };
            let Some(date) = parse_date(&c[1], &c[2], &c[3]) else { continue };
            let (time, zone) = time_after(&text[at + len..]);
            let kind = if closes { "closes" } else { "opens" };
            let cand = Candidate {
                kind: kind.into(),
                date,
                time,
                zone,
                pattern: p.name.clone(),
                source_url: source.url.clone(),
                evidence: sent.to_string(),
            };
            if !out.iter().any(|x| x.kind == cand.kind && x.date == cand.date) {
                out.push(cand);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::load_dir;
    use std::path::Path;

    fn page(name: &str) -> String {
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/html").join(name)).unwrap()
    }

    fn primary() -> Source {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../feeds/sources");
        load_dir(&dir).unwrap().into_iter().find(|p| p.program == "us-tx/tefa").unwrap().sources[0].clone()
    }

    #[test]
    fn no_dates_means_no_candidates() {
        assert!(candidates(&primary(), &page("tefa-no-dates.html")).is_empty());
    }

    #[test]
    fn announcement_gives_open_and_close_with_times() {
        let c = candidates(&primary(), &page("tefa-announced.html"));
        assert_eq!(c.len(), 2, "{c:#?}");
        let open = c.iter().find(|x| x.kind == "opens").unwrap();
        assert_eq!(open.date, NaiveDate::from_ymd_opt(2027, 2, 3).unwrap());
        assert_eq!((open.time.as_deref(), open.zone.as_deref()), (Some("09:00"), Some("CT")));
        assert!(
            open.evidence.starts_with("Applications for the 2027–28 school year open February 3, 2027"),
            "{}",
            open.evidence
        );
        let close = c.iter().find(|x| x.kind == "closes").unwrap();
        assert_eq!(close.date, NaiveDate::from_ymd_opt(2027, 3, 30).unwrap());
        assert_eq!(close.time.as_deref(), Some("23:59"));
    }

    #[test]
    fn extension_takes_the_new_date() {
        let c = candidates(&primary(), &page("tefa-extended.html"));
        let close = c.iter().find(|x| x.kind == "closes").unwrap();
        assert_eq!(close.date, NaiveDate::from_ymd_opt(2027, 4, 13).unwrap());
        assert!(close.evidence.contains("extended from March 30, 2027 to April 13, 2027"));
        assert_eq!(close.time.as_deref(), Some("23:59"));
    }

    #[test]
    fn text_from_html() {
        assert_eq!(html_text("<p>A&nbsp;<b>b</b></p><script>x()</script><!-- c --> d"), "A b\nd");
    }
}
