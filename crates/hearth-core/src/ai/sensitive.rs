//! Sensitive-terms check (ADR-179): does a guardian's own typed or spoken request to an AI feature
//! look like it holds grades or behavior (D2) or health and learning details (D3)?
//!
//! Warn-only. A match never blocks a request, masks words, raises a request's data class or changes
//! where it is sent: the UI says so under the field, and the draft records the class
//! (`sensitive_d2` / `sensitive_d3` in its `meta.warnings`). The list is data,
//! `packs/ai/sensitive_terms.json`, a DRAFT a maintainer must review
//! (docs/review/SENSITIVE_TERMS_REVIEW.md). Nothing here logs, stores or returns the text: a
//! [`Hit`] names only a class and a category.
//!
//! ```
//! use hearth_core::ai::DataClass;
//! use hearth_core::ai::sensitive::{classes, scan};
//! assert_eq!(classes("He has ADHD"), vec![DataClass::D3]);
//! assert_eq!(classes("His grades are slipping"), vec![DataClass::D2]);
//! assert!(scan("5th grade fractions").is_empty());
//! ```

use std::collections::{BTreeSet, HashMap};
use std::sync::LazyLock;

use regex::Regex;
use serde::Deserialize;
use unicode_normalization::UnicodeNormalization;

use super::DataClass;
use crate::{CoreError, CoreResult};

pub const FORMAT: &str = "hearth-sensitive-terms/1";
pub const BUILTIN: &str = include_str!("../../../../packs/ai/sensitive_terms.json");

/// The longest text checked (characters): the longest typed request (a voice log's words).
pub const MAX_CHARS: usize = 4000;

/// One matched category. Never the words that matched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit<'a> {
    pub class: DataClass,
    /// The category's id in the list ("grades", "mental_health").
    pub category: &'a str,
    /// Its label ("Mental health").
    pub label: &'a str,
}

/// The draft warning code for a matched class: `sensitive_d2` or `sensitive_d3`.
pub fn warning_code(class: DataClass) -> Option<&'static str> {
    match class {
        DataClass::D2 => Some("sensitive_d2"),
        DataClass::D3 => Some("sensitive_d3"),
        _ => None,
    }
}

/// The shipped list, parsed and checked once. A broken list is a build defect the tests catch.
pub fn builtin() -> &'static TermList {
    static LIST: LazyLock<TermList> =
        LazyLock::new(|| parse(BUILTIN).expect("packs/ai/sensitive_terms.json is checked by its tests"));
    &LIST
}

/// The categories the shipped list finds in `text`, in list order, each once.
pub fn scan(text: &str) -> Vec<Hit<'static>> {
    builtin().scan(text)
}

/// The classes the shipped list finds in `text`, lowest first, each once.
pub fn classes(text: &str) -> Vec<DataClass> {
    let set: BTreeSet<DataClass> = scan(text).into_iter().map(|h| h.class).collect();
    set.into_iter().collect()
}

// ---- the file

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileList {
    format: String,
    id: String,
    version: String,
    language: String,
    reviewed: bool,
    note: String,
    #[serde(rename = "howItMatches")]
    _how_it_matches: String,
    #[serde(default)]
    ignore: Vec<String>,
    categories: Vec<FileCategory>,
    examples: Examples,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileCategory {
    id: String,
    class: DataClass,
    label: String,
    terms: Vec<String>,
    #[serde(default)]
    patterns: Vec<FilePattern>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FilePattern {
    regex: String,
    why: String,
}

/// Sentences the list must get right; its tests check every one.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Examples {
    pub warn: Vec<WarnExample>,
    pub quiet: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WarnExample {
    pub text: String,
    pub classes: Vec<DataClass>,
}

// ---- the checked list

/// A term: words in order; each position is one or more alternatives.
type Term = Vec<Vec<String>>;

struct Category {
    id: String,
    label: String,
    class: DataClass,
    terms: Vec<Term>,
    patterns: Vec<Regex>,
}

/// A parsed, checked list.
pub struct TermList {
    pub id: String,
    pub version: String,
    pub language: String,
    /// False until a maintainer has reviewed the list.
    pub reviewed: bool,
    pub note: String,
    pub examples: Examples,
    ignore: Vec<Term>,
    categories: Vec<Category>,
    /// First word → (category, term) indexes, so a scan reads only terms that can start there.
    first: HashMap<String, Vec<(usize, usize)>>,
}

/// A term's expansions above this are a mistake (and slow to check for duplicates).
const MAX_EXPANSIONS: usize = 5000;

fn bad(msg: impl Into<String>) -> CoreError {
    CoreError::invalid("sensitiveTerms", msg)
}

/// Parse and check a list: known format, D2/D3 classes only, unique ids, terms written the way
/// they are matched (lower case, single spaces, no punctuation but apostrophes and `|`), no term
/// listed twice (after expanding alternatives), patterns that compile and never match empty text.
pub fn parse(json: &str) -> CoreResult<TermList> {
    let f: FileList = serde_json::from_str(json).map_err(|e| bad(format!("Not a sensitive-terms list: {e}")))?;
    if f.format != FORMAT {
        return Err(bad(format!("Unknown format {}", f.format)));
    }
    if f.id.trim().is_empty() || f.version.trim().is_empty() || f.language.trim().is_empty() {
        return Err(bad("id, version and language are required"));
    }
    if f.note.trim().is_empty() {
        return Err(bad("A note on the list's review status is required"));
    }
    let ignore = f.ignore.iter().map(|t| term(t)).collect::<CoreResult<Vec<_>>>()?;
    let mut seen_ids = BTreeSet::new();
    let mut seen_terms: BTreeSet<String> = BTreeSet::new();
    let mut categories = vec![];
    for c in f.categories {
        if !seen_ids.insert(c.id.clone()) || c.id.trim().is_empty() {
            return Err(bad(format!("Category id '{}' is empty or used twice", c.id)));
        }
        if !matches!(c.class, DataClass::D2 | DataClass::D3) {
            return Err(bad(format!("{}: only D2 and D3 are checked", c.id)));
        }
        if c.label.trim().is_empty() {
            return Err(bad(format!("{}: needs a label", c.id)));
        }
        if c.terms.is_empty() && c.patterns.is_empty() {
            return Err(bad(format!("{}: has no terms or patterns", c.id)));
        }
        let mut terms = vec![];
        for t in &c.terms {
            let parsed = term(t)?;
            for e in expand(&parsed, t)? {
                if !seen_terms.insert(e.clone()) {
                    return Err(bad(format!("'{e}' is listed twice")));
                }
            }
            terms.push(parsed);
        }
        let mut patterns = vec![];
        for p in &c.patterns {
            if p.why.trim().is_empty() {
                return Err(bad(format!("{}: pattern {} needs a 'why'", c.id, p.regex)));
            }
            let re = Regex::new(&p.regex).map_err(|e| bad(format!("{}: pattern {}: {e}", c.id, p.regex)))?;
            if re.is_match("") || re.is_match(" ") {
                return Err(bad(format!("{}: pattern {} matches empty text", c.id, p.regex)));
            }
            patterns.push(re);
        }
        categories.push(Category { id: c.id, label: c.label, class: c.class, terms, patterns });
    }
    if categories.is_empty() {
        return Err(bad("The list has no categories"));
    }
    let mut first: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
    for (ci, c) in categories.iter().enumerate() {
        for (ti, t) in c.terms.iter().enumerate() {
            for w in &t[0] {
                first.entry(w.clone()).or_default().push((ci, ti));
            }
        }
    }
    Ok(TermList {
        id: f.id,
        version: f.version,
        language: f.language,
        reviewed: f.reviewed,
        note: f.note,
        examples: f.examples,
        ignore,
        categories,
        first,
    })
}

/// A term as written → its positions. It must already be in matching form.
fn term(raw: &str) -> CoreResult<Term> {
    let positions: Vec<Vec<String>> =
        raw.split(' ').map(|p| p.split('|').map(str::to_string).collect::<Vec<_>>()).collect();
    for alt in positions.iter().flatten() {
        if alt.is_empty() || words(alt) != [alt.clone()] {
            return Err(bad(format!(
                "Term '{raw}' must be lower-case words separated by single spaces ('a|b' for either word)"
            )));
        }
    }
    Ok(positions)
}

/// Every word sequence a term stands for, joined by spaces.
fn expand(t: &Term, raw: &str) -> CoreResult<Vec<String>> {
    let mut out = vec![String::new()];
    for pos in t {
        if out.len() * pos.len() > MAX_EXPANSIONS {
            return Err(bad(format!("Term '{raw}' stands for too many phrases; split it")));
        }
        out = out
            .iter()
            .flat_map(|prefix| {
                pos.iter().map(move |w| if prefix.is_empty() { w.clone() } else { format!("{prefix} {w}") })
            })
            .collect();
    }
    Ok(out)
}

// ---- matching

/// NFKC (full-width letters, ligatures), typographic apostrophes folded to `'`, then lower case.
fn normalize(s: &str) -> String {
    s.nfkc()
        .map(|c| match c {
            '\u{2019}' | '\u{2018}' | '\u{02BC}' | '\u{0060}' | '\u{00B4}' | '\u{FF07}' => '\'',
            other => other,
        })
        .collect::<String>()
        .to_lowercase()
}

fn wordish(c: char) -> bool {
    c.is_alphanumeric() || unicode_normalization::char::is_combining_mark(c)
}

/// Text → words: runs of letters and digits, apostrophes kept inside a word, `%` a word of its
/// own; everything else (spaces, dashes, punctuation) separates words.
fn words(text: &str) -> Vec<String> {
    let s = normalize(text);
    let chars: Vec<char> = s.chars().collect();
    let mut out = vec![];
    let mut cur = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let inner_apostrophe = c == '\'' && !cur.is_empty() && chars.get(i + 1).copied().is_some_and(wordish);
        if wordish(c) || inner_apostrophe {
            cur.push(c);
            continue;
        }
        if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        if c == '%' {
            out.push("%".into());
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn matches_at(words: &[String], at: usize, t: &Term, blocked: &[bool]) -> bool {
    at + t.len() <= words.len()
        && t.iter().enumerate().all(|(k, alts)| !blocked[at + k] && alts.iter().any(|a| *a == words[at + k]))
}

impl TermList {
    /// The categories found in `text`, in list order, each once. Text past [`MAX_CHARS`] is not
    /// read.
    pub fn scan(&self, text: &str) -> Vec<Hit<'_>> {
        let text: String = text.chars().take(MAX_CHARS).collect();
        let ws = words(&text);
        if ws.is_empty() {
            return vec![];
        }
        // Words inside an "ignore" phrase ("great depression") match nothing.
        let none = vec![false; ws.len()];
        let mut blocked = none.clone();
        for t in &self.ignore {
            for at in 0..ws.len() {
                if matches_at(&ws, at, t, &none) {
                    blocked[at..at + t.len()].iter_mut().for_each(|b| *b = true);
                }
            }
        }
        let mut found = vec![false; self.categories.len()];
        for (at, w) in ws.iter().enumerate() {
            if blocked[at] {
                continue;
            }
            for &(ci, ti) in self.first.get(w).into_iter().flatten() {
                if !found[ci] && matches_at(&ws, at, &self.categories[ci].terms[ti], &blocked) {
                    found[ci] = true;
                }
            }
        }
        if self.categories.iter().zip(&found).any(|(c, f)| !f && !c.patterns.is_empty()) {
            // Ignored words become a placeholder no pattern matches.
            let joined =
                ws.iter().zip(&blocked).map(|(w, b)| if *b { "\u{1}" } else { w.as_str() }).collect::<Vec<_>>();
            let joined = joined.join(" ");
            for (ci, c) in self.categories.iter().enumerate() {
                if !found[ci] && c.patterns.iter().any(|re| re.is_match(&joined)) {
                    found[ci] = true;
                }
            }
        }
        self.categories
            .iter()
            .zip(found)
            .filter(|(_, f)| *f)
            .map(|(c, _)| Hit { class: c.class, category: &c.id, label: &c.label })
            .collect()
    }

    /// The category ids, in list order.
    pub fn category_ids(&self) -> Vec<&str> {
        self.categories.iter().map(|c| c.id.as_str()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cls(text: &str) -> Vec<&'static str> {
        classes(text).into_iter().map(DataClass::as_str).collect()
    }

    #[test]
    fn the_shipped_list_parses_and_is_marked_unreviewed() {
        let l = builtin();
        assert_eq!(l.id, "en-core");
        assert_eq!(l.language, "en");
        assert!(!l.reviewed, "a maintainer has not reviewed the list yet: flip this test when one has");
        assert!(l.note.contains("maintainer must review"), "{}", l.note);
        assert_eq!(
            l.category_ids(),
            [
                "grades",
                "behavior",
                "learning_difference",
                "iep_504",
                "disability",
                "health",
                "medication",
                "therapy",
                "mental_health"
            ]
        );
    }

    /// Every example in the list itself: the ones that must warn (with exactly their classes) and
    /// the ones that must stay quiet.
    #[test]
    fn the_lists_own_examples_hold() {
        let l = builtin();
        assert!(l.examples.warn.len() >= 10 && l.examples.quiet.len() >= 10);
        for e in &l.examples.warn {
            let got: BTreeSet<DataClass> = l.scan(&e.text).into_iter().map(|h| h.class).collect();
            let want: BTreeSet<DataClass> = e.classes.iter().copied().collect();
            assert_eq!(got, want, "{:?}", e.text);
        }
        for q in &l.examples.quiet {
            assert_eq!(l.scan(q), vec![], "{q:?} should not warn");
        }
    }

    #[test]
    fn the_owners_positives_warn() {
        for t in ["his grades are slipping", "He failed the test", "she got a D", "got an F on the quiz"] {
            assert_eq!(cls(t), ["D2"], "{t}");
        }
        for t in ["ADHD", "dyslexia", "her IEP", "IEP meeting", "anxiety", "he is on medication", "a 504"] {
            assert_eq!(cls(t), ["D3"], "{t}");
        }
    }

    /// Longer ways of saying a grade, a dotted acronym, a plural: each once came back empty.
    #[test]
    fn longer_phrasings_acronyms_and_plurals_warn() {
        for t in [
            "a D in math",
            "he has a D in math",
            "She has a D in math",
            "an F in reading",
            "She has an F in algebra",
            "She failed the math test",
            "He failed his spelling quiz",
            "she failed her history exam",
            "He failed the spelling test again",
            "He failed his math test",
            "He cheated on his math test",
            "He got a 40 on the test",
            "she scored 52 on her quiz",
            "he scored a 65",
        ] {
            assert_eq!(cls(t), ["D2"], "{t}");
        }
        for t in [
            "He has an I.E.P.",
            "I.E.P.",
            "He has A.D.H.D.",
            "A.D.H.D.",
            "O.C.D.",
            "P.T.S.D.",
            "dyslexics",
            "autistics",
            "ADHDers",
            "diabetics",
            "epileptics",
            "asthmatics",
            "stutterers",
        ] {
            assert_eq!(cls(t), ["D3"], "{t}");
        }
    }

    #[test]
    fn history_music_and_handwriting_topics_stay_quiet() {
        for t in [
            "The Seizure of Fort Sumter",
            "Bolshevik seizure of power",
            "The Nazi seizure of power",
            "Seizure of property in the Civil War",
            "Chernobyl meltdown",
            "meltdown at Chernobyl",
            "Three Mile Island meltdown",
            "Write a D in cursive",
            "Play an F on the recorder",
            "Trace an F in the sand",
            "She scored 2 goals in soccer",
            "scored 3 runs in the game",
        ] {
            assert_eq!(scan(t), vec![], "{t:?}");
        }
        // The ignore phrases cover only their own words.
        assert_eq!(cls("Chernobyl meltdown, then his own meltdown at lunch"), ["D2"]);
        assert_eq!(cls("Seizure of power unit; she had a seizure Monday"), ["D3"]);
        assert_eq!(scan("the 2008 market meltdown"), vec![]);
        // Known misses and false alarms, as SENSITIVE_TERMS_REVIEW.md records them.
        assert_eq!(scan("a seizure of the kind he had last year"), vec![]);
        assert_eq!(cls("the seizure at Harpers Ferry"), ["D3"]);
        for t in [
            "the 1929 meltdown",
            "is there a D in Wednesday",
            "hold an F in bar 3",
            "She scored a 10 in gymnastics",
            "why is my code failing the unit test",
        ] {
            assert_eq!(cls(t), ["D2"], "{t}");
        }
    }

    #[test]
    fn homeschool_words_stay_quiet() {
        for t in [
            "5th grade fractions",
            "grade level",
            "test prep",
            "Fifth-grade science",
            "math placement test",
            "grades 3-5 history",
            "graded essays",
            "We got a new atlas",
            "got an apple",
            "a b c d e f g song",
            "Great Depression",
            "the great depression for 8th grade",
            "",
            "   ",
        ] {
            assert_eq!(scan(t), vec![], "{t:?}");
        }
    }

    #[test]
    fn normalization_case_and_word_boundaries() {
        // Case, full-width letters, curly apostrophes, dashes.
        assert_eq!(cls("ＡＤＨＤ"), ["D3"]);
        assert_eq!(cls("Asperger’s"), ["D3"]);
        assert_eq!(cls("self-harm"), ["D3"]);
        assert_eq!(cls("SELF HARM"), ["D3"]);
        assert_eq!(cls("Doctor’s appointment"), ["D3"]);
        // Whole words only: "adhd" inside another word, "iep" inside "pieps", "ocd" in "focd".
        assert_eq!(scan("readhdx"), vec![]);
        assert_eq!(scan("pieps"), vec![]);
        assert_eq!(scan("therapyx"), vec![]);
        // A phrase needs its words in order and next to each other.
        assert_eq!(scan("grades of his"), vec![]);
        assert_eq!(scan("his new grades"), vec![]);
        // Punctuation separates words.
        assert_eq!(cls("(ADHD)"), ["D3"]);
        assert_eq!(cls("got a D."), ["D2"]);
        assert_eq!(cls("scored 45%"), ["D2"]);
        assert_eq!(cls("scored 45 percent"), ["D2"]);
    }

    #[test]
    fn ignore_phrases_take_words_out_only_where_they_appear() {
        assert_eq!(scan("Great Depression unit"), vec![]);
        assert_eq!(cls("Great Depression unit, and his depression is back"), ["D3"]);
        assert_eq!(scan("Vitamin D in the diet"), vec![]);
        assert_eq!(cls("got a D in the class"), ["D2"]);
    }

    #[test]
    fn hits_name_a_class_and_category_never_the_words() {
        let hits = scan("His grades dropped after the ADHD diagnosis; he takes Ritalin");
        let cats: Vec<&str> = hits.iter().map(|h| h.category).collect();
        assert_eq!(cats, ["grades", "learning_difference", "health", "medication"]);
        let shown = format!("{hits:?}");
        for w in ["ADHD", "adhd", "Ritalin", "ritalin", "dropped", "diagnosis"] {
            assert!(!shown.contains(w), "{w} in {shown}");
        }
        assert_eq!(classes("x"), vec![]);
        assert_eq!(warning_code(DataClass::D2), Some("sensitive_d2"));
        assert_eq!(warning_code(DataClass::D3), Some("sensitive_d3"));
        assert_eq!(warning_code(DataClass::D1), None);
    }

    #[test]
    fn only_the_first_4000_characters_are_read() {
        let long = format!("{} ADHD", "a ".repeat(MAX_CHARS));
        assert_eq!(scan(&long), vec![]);
        let short = format!("{} ADHD", "a ".repeat(100));
        assert_eq!(cls(&short), ["D3"]);
    }

    fn list(categories: &str) -> String {
        format!(
            r#"{{"format":"{FORMAT}","id":"t","version":"1","language":"en","reviewed":false,"note":"n",
            "howItMatches":"h","categories":{categories},"examples":{{"warn":[],"quiet":[]}}}}"#
        )
    }

    #[test]
    fn a_bad_list_is_refused() {
        let ok = list(r#"[{"id":"a","class":"D3","label":"A","terms":["adhd"]}]"#);
        assert!(parse(&ok).is_ok());
        for (cats, want) in [
            (r#"[{"id":"a","class":"D1","label":"A","terms":["x"]}]"#, "only D2 and D3"),
            (r#"[{"id":"a","class":"D3","label":"A","terms":["ADHD"]}]"#, "lower-case"),
            (r#"[{"id":"a","class":"D3","label":"A","terms":["two  spaces"]}]"#, "lower-case"),
            (r#"[{"id":"a","class":"D3","label":"A","terms":["x,y"]}]"#, "lower-case"),
            (r#"[{"id":"a","class":"D3","label":"A","terms":["a||b"]}]"#, "lower-case"),
            (r#"[{"id":"a","class":"D3","label":"A","terms":["his|her x","her x"]}]"#, "listed twice"),
            (
                r#"[{"id":"a","class":"D3","label":"A","terms":["x"]},{"id":"b","class":"D2","label":"B","terms":["x"]}]"#,
                "listed twice",
            ),
            (
                r#"[{"id":"a","class":"D3","label":"A","terms":["x"]},{"id":"a","class":"D2","label":"B","terms":["y"]}]"#,
                "used twice",
            ),
            (r#"[{"id":"a","class":"D3","label":"A","terms":[]}]"#, "no terms"),
            (r#"[{"id":"a","class":"D3","label":"A","terms":[],"patterns":[{"regex":"(","why":"w"}]}]"#, "pattern"),
            (r#"[{"id":"a","class":"D3","label":"A","terms":[],"patterns":[{"regex":"x*","why":"w"}]}]"#, "empty text"),
            (r#"[{"id":"a","class":"D3","label":"A","terms":[],"patterns":[{"regex":"x","why":""}]}]"#, "why"),
            (r#"[{"id":"a","class":"D3","label":"A","terms":["x"],"extra":1}]"#, "unknown field"),
            ("[]", "no categories"),
        ] {
            let e = parse(&list(cats)).err().unwrap_or_else(|| panic!("{cats} parsed"));
            assert!(e.to_string().contains(want), "{cats}: {e}");
        }
        assert!(parse(&ok.replace(FORMAT, "other/1")).is_err());
    }
}
