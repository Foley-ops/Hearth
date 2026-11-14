//! Pseudonymization (AI_INTEGRATION §2): before anything goes to a model, names become "Student A"
//! or "Parent A", dates of birth become ages, and free text is scanned for the household's known
//! names, logins, email addresses and the guardian's private terms (an address, a town).
//!
//! | Found | Sent as | Restored in the answer |
//! |---|---|---|
//! | a student's name, or its first name | `Student A` | yes, as the first name |
//! | a guardian's or co-teacher's name, or its first name | `Parent A`, `Teacher A` | yes |
//! | a login | that person's label | yes |
//! | other words of a name (surnames, nicknames), and words two people share | `[name]` | no |
//! | the household's name | `Household H` | yes |
//! | other distinctive words of the household's name | `[name]` | no |
//! | an email address | `[email]` | no |
//! | a private term (setting `ai:private_terms:<household>`) | `[private]` | no |
//! | a student's date of birth, in any common format | `[date of birth]`; a birth-date field becomes `age` | no |
//!
//! **Matching** works on characters, not regex word boundaries: text is put in Unicode NFC with
//! typographic apostrophes and dashes folded, compared case-insensitively, and a match needs a
//! non-letter (or a lower-to-upper case change) on each side. Digits and `_` separate words
//! (`Eli_Carter_essay`, `eli2016`), a plural `s`/`es` is taken along (`the Carters`), and in scripts
//! written without spaces (Chinese, Japanese, Korean, Thai…) a name matches inside a word. Names
//! of two letters or fewer match only as written or in capitals.
//!
//! **Restoring** puts back only the labels this request actually used, so a model's own "Student A"
//! in a worked example is left alone.
//!
//! **The leak scanner** checks the masked text independently: with the labels removed it looks
//! again for every term, and for full names, logins and the household's name written without any
//! separators ("elicarter2016"; a login only when its letters are split, as in "eli.carter"). The
//! gateway blocks the request on any hit.
//!
//! Letters are kept per household (`ai:aliases:<household>`), append-only, so a student keeps the
//! same letter after a sibling is deleted and cached answers still mean the same child. It runs for
//! every provider, local included. When the text already uses one set of labels ("Student A"),
//! another set is used ("Learner A", then "Pupil A").

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use chrono::{Datelike, NaiveDate};
use regex::Regex;
use serde_json::{Map, Value};
use unicode_normalization::UnicodeNormalization;

use super::types::{ChatRequest, OutputFormat, Part};
use crate::db::Pool;
use crate::{CoreResult, settings};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RosterStudent {
    pub id: String,
    pub name: String,
    pub birthdate: Option<NaiveDate>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RosterAdult {
    pub id: String,
    pub guardian: bool,
    pub name: String,
    pub login: Option<String>,
}

/// The household's identifying strings.
#[derive(Debug, Clone, Default)]
pub struct Roster {
    pub household_name: String,
    pub students: Vec<RosterStudent>,
    pub adults: Vec<RosterAdult>,
    pub private_terms: Vec<String>,
    /// Person id → letter, append-only.
    pub aliases: BTreeMap<String, String>,
    pub today: NaiveDate,
}

fn aliases_key(household_id: &str) -> String {
    format!("ai:aliases:{household_id}")
}

/// The private terms setting key (addresses, towns, a church: whatever the guardian adds).
pub fn private_terms_key(household_id: &str) -> String {
    format!("ai:private_terms:{household_id}")
}

/// A, B, … Z, AA, AB, …
fn letter(n: usize) -> String {
    let mut n = n + 1;
    let mut s = Vec::new();
    while n > 0 {
        n -= 1;
        s.push(b'A' + (n % 26) as u8);
        n /= 26;
    }
    s.reverse();
    String::from_utf8(s).expect("ascii")
}

/// Letters are assigned one load at a time, so two calls at once never give one letter twice.
static ALIAS_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

impl Roster {
    /// Load the household's people, giving anyone new the next unused letter (saved).
    pub async fn load(pool: &Pool, household_id: &str, today: NaiveDate) -> CoreResult<Roster> {
        let household_name: String =
            sqlx::query_scalar("SELECT name FROM household WHERE id=?").bind(household_id).fetch_one(pool).await?;
        let students: Vec<(String, String, String)> =
            sqlx::query_as("SELECT id, display_name, birthdate FROM student WHERE household_id=? ORDER BY rowid")
                .bind(household_id)
                .fetch_all(pool)
                .await?;
        let adults: Vec<(String, String, String, Option<String>)> = sqlx::query_as(
            "SELECT id, role, display_name, login FROM app_user WHERE household_id=? AND role IN ('guardian','coteacher') ORDER BY rowid",
        )
        .bind(household_id)
        .fetch_all(pool)
        .await?;
        let private_terms: Vec<String> =
            settings::get::<Vec<String>>(pool, &private_terms_key(household_id)).await?.unwrap_or_default();
        let mut roster = Roster {
            household_name,
            students: students
                .into_iter()
                .map(|(id, name, b)| RosterStudent { id, name, birthdate: parse_date(&b) })
                .collect(),
            adults: adults
                .into_iter()
                .map(|(id, role, name, login)| RosterAdult { id, guardian: role == "guardian", name, login })
                .collect(),
            private_terms: private_terms.into_iter().filter(|t| t.trim().chars().count() >= 2).collect(),
            aliases: BTreeMap::new(),
            today,
        };
        let _g = ALIAS_LOCK.lock().await;
        let mut aliases: BTreeMap<String, String> =
            settings::get(pool, &aliases_key(household_id)).await?.unwrap_or_default();
        // Letters run separately for students and adults; a new person gets the next one never used.
        let mut changed = false;
        let ids: Vec<(String, bool)> = roster
            .students
            .iter()
            .map(|s| (s.id.clone(), true))
            .chain(roster.adults.iter().map(|a| (a.id.clone(), false)))
            .collect();
        for (id, student) in ids {
            if aliases.contains_key(&id) {
                continue;
            }
            let tag = if student { "s:" } else { "a:" };
            let used = aliases.values().filter(|v| v.starts_with(tag)).count();
            aliases.insert(id, format!("{tag}{}", letter(used)));
            changed = true;
        }
        if changed {
            settings::set(pool, &aliases_key(household_id), &aliases).await?;
        }
        roster.aliases = aliases;
        Ok(roster)
    }

    fn letter_of(&self, id: &str) -> Option<&str> {
        self.aliases.get(id).map(|v| &v[2..])
    }
}

/// What the leak scanner found (never the text itself).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeakKind {
    Name,
    Login,
    Birthdate,
    Email,
    PrivateTerm,
}

/// Unicode letters and digits, on both sides of the @.
const EMAIL: &str = r"[\p{L}\p{N}._%+\-]+@[\p{L}\p{N}\-]+(?:\.[\p{L}\p{N}\-]+)+";

/// Words in a household's name that say nothing about which household it is.
const STOP: &[&str] = &[
    "the",
    "and",
    "of",
    "for",
    "our",
    "a",
    "an",
    "family",
    "families",
    "school",
    "schools",
    "academy",
    "homeschool",
    "home",
    "house",
    "household",
    "learning",
    "center",
    "centre",
    "co",
    "op",
    "coop",
    "co-op",
    "christian",
    "classical",
    "prep",
    "preparatory",
    "institute",
    "kids",
    "children",
];

/// Leading titles that are not a first name.
const HONORIFICS: &[&str] = &["mr", "mrs", "ms", "miss", "mx", "dr", "prof", "rev", "sir", "madam", "dame", "fr"];

/// The label sets, in order of preference: (student, guardian, co-teacher, household).
const LABEL_SETS: [(&str, &str, &str, &str); 3] = [
    ("Student", "Parent", "Teacher", "Household"),
    ("Learner", "Guardian", "Tutor", "Home"),
    ("Pupil", "Caregiver", "Mentor", "Family"),
];

/// A placeholder label left in a model's answer ("Student B" when only Student A was sent): the
/// first one found. Restoring puts back only the labels a request used, so any label still in an
/// answer names nobody the guardian knows; AI features warn ("Check names") and student-facing
/// text refuses it.
pub fn leftover_label(text: &str) -> Option<String> {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| {
        let words: Vec<&str> = LABEL_SETS.iter().flat_map(|s| [s.0, s.1, s.2, s.3]).collect();
        Regex::new(&format!(r"\b(?:{}) [A-Z]{{1,2}}\b", words.join("|"))).expect("labels")
    });
    re.find(text).map(|m| m.as_str().to_string())
}

/// NFC, with typographic apostrophes and dashes folded to ASCII.
pub(in crate::ai) fn normalize(s: &str) -> String {
    s.nfc()
        .map(|c| match c {
            '\u{2019}' | '\u{2018}' | '\u{02BC}' | '\u{0060}' | '\u{00B4}' => '\'',
            '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2212}' => '-',
            other => other,
        })
        .collect()
}

fn is_mark(c: char) -> bool {
    unicode_normalization::char::is_combining_mark(c)
}

/// A letter for word boundaries: digits and `_` separate words.
fn is_letter(c: char) -> bool {
    c.is_alphabetic() || is_mark(c)
}

/// Scripts written without spaces between words.
fn spaceless(c: char) -> bool {
    matches!(c as u32,
        0x0E00..=0x0EFF   // Thai, Lao
        | 0x1000..=0x109F // Myanmar
        | 0x1100..=0x11FF // Hangul Jamo
        | 0x1780..=0x17FF // Khmer
        | 0x3040..=0x30FF // Hiragana, Katakana
        | 0x3130..=0x318F // Hangul compatibility Jamo
        | 0x3400..=0x4DBF // CJK extension A
        | 0x4E00..=0x9FFF // CJK
        | 0xAC00..=0xD7AF // Hangul syllables
        | 0xF900..=0xFAFF // CJK compatibility
        | 0xFF66..=0xFF9F // half-width Katakana
        | 0x20000..=0x2FFFF)
}

fn eq_ci(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

/// What a term becomes.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Repl {
    /// A label to restore to `restore`.
    Label {
        label: String,
        restore: String,
    },
    Plain(&'static str),
}

#[derive(Debug, Clone)]
struct Term {
    chars: Vec<char>,
    repl: Repl,
    kind: LeakKind,
    /// Two letters or fewer: only as written or in capitals.
    exact: bool,
}

impl Term {
    fn new(text: &str, repl: Repl, kind: LeakKind) -> Option<Term> {
        let chars: Vec<char> = normalize(text.trim()).chars().collect();
        let letters = chars.iter().filter(|c| is_letter(**c)).count();
        if letters == 0 {
            return None;
        }
        let exact = chars.len() <= 2 && !chars.iter().any(|c| spaceless(*c));
        Some(Term { chars, repl, kind, exact })
    }

    /// The end of a match at `i` (including a plural `s`/`es`), or None.
    fn match_at(&self, t: &[char], i: usize) -> Option<usize> {
        let n = self.chars.len();
        if i + n > t.len() {
            return None;
        }
        let seg = &t[i..i + n];
        let same = if self.exact {
            seg == self.chars.as_slice()
                || seg.iter().zip(&self.chars).all(|(a, b)| a.to_uppercase().eq(b.to_uppercase()) && !a.is_lowercase())
        } else {
            seg.iter().zip(&self.chars).all(|(a, b)| eq_ci(*a, *b))
        };
        if !same {
            return None;
        }
        let first = self.chars[0];
        let last = self.chars[n - 1];
        // Start: a separator before it, a spaceless script, or a lower-to-upper case change.
        if i > 0 {
            let prev = t[i - 1];
            let ok =
                !is_letter(prev) || spaceless(first) || spaceless(prev) || (prev.is_lowercase() && t[i].is_uppercase());
            if !ok {
                return None;
            }
        }
        let boundary_after = |e: usize| -> bool {
            e >= t.len()
                || !is_letter(t[e])
                || spaceless(last)
                || spaceless(t[e])
                || (t[e - 1].is_lowercase() && t[e].is_uppercase())
        };
        let end = i + n;
        if boundary_after(end) {
            return Some(end);
        }
        // A plural: "Carters", "Joneses".
        if is_letter(last) && !spaceless(last) {
            for suffix in [&['e', 's'][..], &['s'][..]] {
                let e = end + suffix.len();
                if e <= t.len() && t[end..e].iter().zip(suffix).all(|(a, b)| eq_ci(*a, *b)) && boundary_after(e) {
                    return Some(e);
                }
            }
        }
        None
    }
}

/// Every term, longest first, with a quick filter on first characters.
struct Matcher {
    terms: Vec<Term>,
    firsts: BTreeSet<char>,
}

impl Matcher {
    fn new(mut terms: Vec<Term>) -> Matcher {
        terms.sort_by_key(|t| std::cmp::Reverse(t.chars.len()));
        let firsts = terms.iter().flat_map(|t| t.chars[0].to_lowercase()).collect();
        Matcher { terms, firsts }
    }

    fn at(&self, t: &[char], i: usize) -> Option<(&Term, usize)> {
        if !t[i].to_lowercase().any(|c| self.firsts.contains(&c)) {
            return None;
        }
        self.terms.iter().find_map(|term| term.match_at(t, i).map(|e| (term, e)))
    }
}

fn parse_date(s: &str) -> Option<NaiveDate> {
    let s = s.trim();
    ["%Y-%m-%d", "%Y/%m/%d", "%m/%d/%Y", "%m-%d-%Y", "%d.%m.%Y", "%B %d, %Y", "%b %d, %Y", "%d %B %Y"]
        .iter()
        .find_map(|f| NaiveDate::parse_from_str(s, f).ok())
}

/// A case-insensitive pattern for one date in the common written forms.
fn date_pattern(d: NaiveDate) -> String {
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
    let (y, m, day) = (d.year(), d.month(), d.day());
    let full = MONTHS[(m - 1) as usize];
    let abbr = &full[..3];
    let month_name = if m == 9 { format!("(?:{full}|sept\\.?|{abbr}\\.?)") } else { format!("(?:{full}|{abbr}\\.?)") };
    let mm = format!("0?{m}");
    let dd = format!("0?{day}");
    let yy = format!("(?:{y}|{:02})", y % 100);
    let sep = r"[\-/. ]";
    let ord = r"(?:st|nd|rd|th)?";
    let forms = [
        format!("{y}{sep}{mm}{sep}{dd}"),
        format!("{mm}{sep}{dd}{sep}{yy}"),
        format!("{dd}{sep}{mm}{sep}{yy}"),
        format!(r"{month_name}\s+{dd}{ord},?\s+{yy}"),
        format!(r"{dd}{ord}\s+(?:of\s+)?{month_name},?\s+{yy}"),
    ];
    format!(r"\b(?:{})\b", forms.join("|"))
}

fn age(b: NaiveDate, today: NaiveDate) -> u32 {
    let mut y = today.year() - b.year();
    if (today.month(), today.day()) < (b.month(), b.day()) {
        y -= 1;
    }
    y.max(0) as u32
}

/// A name's words without wrappers, punctuation or leading titles; a nickname in quotes or
/// brackets is one of the words.
fn name_words(name: &str) -> Vec<String> {
    let norm = normalize(name);
    let mut out = vec![];
    for raw in norm.split(|c: char| c.is_whitespace() || c == ',') {
        let w: String = raw.trim_matches(|c: char| !is_letter(c) && c != '\'' && c != '-').to_string();
        let w = w.trim_matches(|c: char| c == '\'' || c == '-').to_string();
        if w.chars().any(is_letter) {
            out.push(w);
        }
    }
    out
}

fn first_name(words: &[String]) -> Option<String> {
    words.iter().find(|w| !HONORIFICS.contains(&w.trim_end_matches('.').to_lowercase().as_str())).cloned()
}

/// Masks one request's text and restores the answer.
pub struct Pseudonymizer {
    matcher: Matcher,
    email: Regex,
    births: Option<Regex>,
    /// Labels this request used, and what each restores to.
    used: Mutex<BTreeMap<String, String>>,
    /// Every label this pseudonymizer can emit (for holding back streamed text).
    labels: Vec<String>,
    student_labels: BTreeMap<String, String>,
    ages: BTreeMap<String, u32>,
    today: NaiveDate,
    /// Full names, logins and the household's name, letters only, lower case.
    joined: Vec<(String, LeakKind)>,
}

impl Pseudonymizer {
    /// `source_text` is everything to be sent, so labels already in it are not reused.
    pub fn new(r: &Roster, source_text: &str) -> Self {
        let source = normalize(source_text);
        let taken = |set: &(&str, &str, &str, &str)| {
            let re = Regex::new(&format!(r"(?i)\b(?:{}|{}|{}|{})\s+[a-z]{{1,2}}\b", set.0, set.1, set.2, set.3))
                .expect("labels");
            re.is_match(&source)
        };
        let set = LABEL_SETS.iter().find(|s| !taken(s)).copied().unwrap_or(LABEL_SETS[2]);
        let (sp, gp, tp, hp) = set;

        // Words used by more than one person (in any position) restore to nobody.
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for n in r.students.iter().map(|s| &s.name).chain(r.adults.iter().map(|a| &a.name)) {
            let mut seen = BTreeSet::new();
            for w in name_words(n) {
                if seen.insert(w.to_lowercase()) {
                    *counts.entry(w.to_lowercase()).or_default() += 1;
                }
            }
        }
        let shared = |w: &str| counts.get(&w.to_lowercase()).copied().unwrap_or(0) > 1;

        let mut terms: Vec<Term> = vec![];
        let mut labels = vec![];
        let mut joined = vec![];
        let mut student_labels = BTreeMap::new();
        let mut ages = BTreeMap::new();
        let mut person = |id: &str, name: &str, prefix: &str, login: Option<&str>| {
            let Some(l) = r.letter_of(id) else { return };
            let label = format!("{prefix} {l}");
            let words = name_words(name);
            let first = first_name(&words).unwrap_or_else(|| name.trim().to_string());
            let as_label = Repl::Label { label: label.clone(), restore: first.clone() };
            labels.push(label.clone());
            terms.extend(Term::new(name, as_label.clone(), LeakKind::Name));
            for w in &words {
                let is_first = w.eq_ignore_ascii_case(&first);
                let honorific = HONORIFICS.contains(&w.trim_end_matches('.').to_lowercase().as_str());
                if honorific || w.chars().filter(|c| is_letter(*c)).count() < 2 && !w.chars().any(spaceless) {
                    continue;
                }
                let repl = if is_first && !shared(w) { as_label.clone() } else { Repl::Plain("[name]") };
                terms.extend(Term::new(w, repl, LeakKind::Name));
            }
            if let Some(lg) = login.filter(|l| l.chars().count() >= 2) {
                terms.extend(Term::new(lg, as_label.clone(), LeakKind::Login));
                // Only a login whose letters are split ("eli.carter") gets a joined entry: a
                // single run of letters ("mary", "demo", "mary2016") is already matched as a word
                // by the term above, and as a bare substring it would hit "summary", "demographics".
                let norm = normalize(lg);
                let runs = norm.split(|c: char| !is_letter(c)).filter(|s| !s.is_empty()).count();
                let letters: String = norm.chars().filter(|c| is_letter(*c)).flat_map(char::to_lowercase).collect();
                if runs > 1 && letters.chars().count() >= 4 {
                    joined.push((letters, LeakKind::Login));
                }
            }
            let letters: String =
                normalize(name).chars().filter(|c| is_letter(*c)).flat_map(char::to_lowercase).collect();
            if letters.chars().count() >= 6 && words.len() > 1 {
                joined.push((letters, LeakKind::Name));
            }
        };
        for s in &r.students {
            person(&s.id, &s.name, sp, None);
            if let Some(l) = r.letter_of(&s.id) {
                student_labels.insert(s.id.clone(), format!("{sp} {l}"));
            }
            if let Some(b) = s.birthdate {
                ages.insert(s.id.clone(), age(b, r.today));
            }
        }
        for a in &r.adults {
            person(&a.id, &a.name, if a.guardian { gp } else { tp }, a.login.as_deref());
        }
        let household = r.household_name.trim();
        if household.chars().count() >= 3 {
            let label = format!("{hp} H");
            labels.push(label.clone());
            terms.extend(Term::new(household, Repl::Label { label, restore: household.to_string() }, LeakKind::Name));
            for w in name_words(household) {
                let lw = w.to_lowercase();
                if w.chars().count() >= 3 && !STOP.contains(&lw.as_str()) {
                    terms.extend(Term::new(&w, Repl::Plain("[name]"), LeakKind::Name));
                }
            }
            let letters: String =
                normalize(household).chars().filter(|c| is_letter(*c)).flat_map(char::to_lowercase).collect();
            if letters.chars().count() >= 6 {
                joined.push((letters, LeakKind::Name));
            }
        }
        for p in &r.private_terms {
            terms.extend(Term::new(p, Repl::Plain("[private]"), LeakKind::PrivateTerm));
        }
        let births: Vec<String> = r.students.iter().filter_map(|s| s.birthdate).map(date_pattern).collect();
        let births = (!births.is_empty()).then(|| Regex::new(&format!("(?i){}", births.join("|"))).expect("dates"));
        labels.sort_by_key(|l| std::cmp::Reverse(l.len()));
        Pseudonymizer {
            matcher: Matcher::new(terms),
            email: Regex::new(EMAIL).expect("email"),
            births,
            used: Mutex::new(BTreeMap::new()),
            labels,
            student_labels,
            ages,
            today: r.today,
            joined,
        }
    }

    /// The label for a student ("Student A").
    pub fn label(&self, student_id: &str) -> Option<String> {
        self.student_labels.get(student_id).cloned()
    }

    /// A student's age today.
    pub fn age(&self, student_id: &str) -> Option<u32> {
        self.ages.get(student_id).copied()
    }

    pub fn mask_text(&self, s: &str) -> String {
        let mut text = normalize(s);
        text = self.email.replace_all(&text, "[email]").into_owned();
        if let Some(re) = &self.births {
            text = re.replace_all(&text, "[date of birth]").into_owned();
        }
        let t: Vec<char> = text.chars().collect();
        let mut out = String::with_capacity(text.len());
        let mut i = 0;
        while i < t.len() {
            if let Some((term, end)) = self.matcher.at(&t, i) {
                match &term.repl {
                    Repl::Label { label, restore } => {
                        out.push_str(label);
                        self.used.lock().expect("used").insert(label.clone(), restore.clone());
                    }
                    Repl::Plain(p) => out.push_str(p),
                }
                // Keep a plural ending ("Student As" would be odd: the label stands alone).
                if end > i + term.chars.len() && matches!(term.repl, Repl::Plain(_)) {
                    out.extend(&t[i + term.chars.len()..end]);
                }
                i = end;
            } else {
                out.push(t[i]);
                i += 1;
            }
        }
        out
    }

    fn mask_key(&self, k: &str, taken: &Map<String, Value>) -> String {
        let base = self.mask_text(k);
        if !taken.contains_key(&base) {
            return base;
        }
        (2..).map(|n| format!("{base} ({n})")).find(|c| !taken.contains_key(c)).expect("a free key")
    }

    /// Every string and key in a JSON value; a field whose name mentions a birth date or "dob"
    /// becomes `age` (or `[date of birth]` when it is not a date).
    pub fn mask_value(&self, v: &mut Value) {
        static BIRTH_KEY: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
        let birth_key = BIRTH_KEY.get_or_init(|| Regex::new(r"(?i)birth|\bdob\b|_dob|dob_").expect("birth"));
        match v {
            Value::String(s) => *s = self.mask_text(s),
            Value::Array(a) => a.iter_mut().for_each(|x| self.mask_value(x)),
            Value::Object(m) => {
                let mut out = Map::new();
                for (k, mut x) in std::mem::take(m) {
                    if birth_key.is_match(&k) {
                        match x.as_str().and_then(parse_date) {
                            Some(d) => {
                                let key = self.mask_key("age", &out);
                                out.insert(key, Value::from(age(d, self.today)));
                            }
                            None => {
                                let key = self.mask_key(&k, &out);
                                out.insert(key, Value::String("[date of birth]".into()));
                            }
                        }
                        continue;
                    }
                    let key = self.mask_key(&k, &out);
                    self.mask_value(&mut x);
                    out.insert(key, x);
                }
                *m = out;
            }
            _ => {}
        }
    }

    /// The system prompt, every text part, tool specs, tool calls and results, and the output schema.
    pub fn mask_request(&self, r: &mut ChatRequest) {
        if let Some(s) = &r.system {
            r.system = Some(self.mask_text(s));
        }
        for m in &mut r.messages {
            for p in &mut m.parts {
                match p {
                    Part::Text(t) => *t = self.mask_text(t),
                    Part::Image { .. } => {}
                    Part::ToolUse { input, .. } => self.mask_value(input),
                    Part::ToolResult { content, .. } => *content = self.mask_text(content),
                }
            }
        }
        for t in &mut r.tools {
            t.description = self.mask_text(&t.description);
            self.mask_value(&mut t.parameters);
        }
        if let OutputFormat::JsonSchema { schema, .. } = &mut r.output {
            self.mask_value(schema);
        }
    }

    fn used(&self) -> BTreeMap<String, String> {
        self.used.lock().expect("used").clone()
    }

    /// Put back the labels this request used (and only those).
    pub fn unmask_text(&self, s: &str) -> String {
        let used = self.used();
        if used.is_empty() {
            return s.to_string();
        }
        let mut labels: Vec<&String> = used.keys().collect();
        labels.sort_by_key(|l| std::cmp::Reverse(l.len()));
        let re =
            Regex::new(&format!(r"\b(?:{})\b", labels.iter().map(|l| regex::escape(l)).collect::<Vec<_>>().join("|")))
                .expect("labels");
        re.replace_all(s, |c: &regex::Captures| used.get(&c[0]).cloned().unwrap_or_default()).into_owned()
    }

    pub fn unmask_value(&self, v: &mut Value) {
        match v {
            Value::String(s) => *s = self.unmask_text(s),
            Value::Array(a) => a.iter_mut().for_each(|x| self.unmask_value(x)),
            Value::Object(m) => {
                let mut out = Map::new();
                for (k, mut x) in std::mem::take(m) {
                    self.unmask_value(&mut x);
                    out.insert(self.unmask_text(&k), x);
                }
                *m = out;
            }
            _ => {}
        }
    }

    /// Restores a streamed answer piece by piece.
    pub fn restorer(&self) -> Restorer<'_> {
        Restorer { p: self, raw: String::new() }
    }

    /// Look for anything identifying left in masked text, independently of how it was masked.
    pub fn scan(&self, masked: &str) -> Option<LeakKind> {
        let mut text = normalize(masked);
        for l in &self.labels {
            text = text.replace(l.as_str(), " ");
        }
        for p in ["[name]", "[email]", "[private]", "[date of birth]"] {
            text = text.replace(p, " ");
        }
        if self.email.is_match(&text) {
            return Some(LeakKind::Email);
        }
        if self.births.as_ref().is_some_and(|re| re.is_match(&text)) {
            return Some(LeakKind::Birthdate);
        }
        let t: Vec<char> = text.chars().collect();
        for i in 0..t.len() {
            if let Some((term, _)) = self.matcher.at(&t, i) {
                return Some(term.kind);
            }
        }
        let letters: String = text.chars().filter(|c| is_letter(*c)).flat_map(char::to_lowercase).collect();
        self.joined.iter().find(|(j, _)| letters.contains(j.as_str())).map(|(_, k)| *k)
    }

    /// A trailing part of `s` that could still become, or extend, a label.
    fn held_back(&self, s: &str) -> usize {
        let mut held = 0;
        for l in &self.labels {
            // "Stu", "Student ", "Student" at the very end.
            for n in (1..l.len()).rev() {
                if l.is_char_boundary(n) && s.ends_with(&l[..n]) {
                    held = held.max(n);
                    break;
                }
            }
            // A whole label followed only by word characters ("Student At…") may still be a
            // different word: hold it until a separator arrives.
            if let Some(p) = s.rfind(l.as_str()) {
                let rest = &s[p + l.len()..];
                if rest.chars().all(char::is_alphanumeric) {
                    held = held.max(s.len() - p);
                }
            }
        }
        held
    }
}

/// Builds the restored text of a streamed answer. Each `push` returns the whole restored text so
/// far, holding back a trailing piece that may be (or extend) a label.
pub struct Restorer<'a> {
    p: &'a Pseudonymizer,
    raw: String,
}

impl Restorer<'_> {
    pub fn push(&mut self, delta: &str) -> String {
        self.raw.push_str(delta);
        let keep = self.raw.len() - self.p.held_back(&self.raw);
        self.p.unmask_text(&self.raw[..keep])
    }

    pub fn finish(self) -> String {
        self.p.unmask_text(&self.raw)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::json;

    use super::*;
    use crate::ai::mock::{MockProvider, MockReply};
    use crate::ai::provider::{Cleared, Provider};
    use crate::ai::types::*;
    use crate::ai::{DataClass, Locality};
    use crate::db::open_in_memory;

    #[test]
    fn leftover_labels_are_found() {
        assert_eq!(leftover_label("Well done, Student B!").as_deref(), Some("Student B"));
        assert_eq!(leftover_label("Ask Caregiver AB first").as_deref(), Some("Caregiver AB"));
        assert_eq!(leftover_label("Household H").as_deref(), Some("Household H"));
        assert_eq!(leftover_label("Eli did well; the student read 3 pages"), None);
        assert_eq!(leftover_label("Student ABC is not a label"), None);
        assert_eq!(leftover_label("Students A"), None);
    }

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn roster() -> Roster {
        Roster {
            household_name: "Demo Homeschool".into(),
            students: vec![
                RosterStudent { id: "s-eli".into(), name: "Eli Carter".into(), birthdate: Some(d("2016-03-14")) },
                RosterStudent { id: "s-june".into(), name: "June Carter".into(), birthdate: Some(d("2018-09-02")) },
            ],
            adults: vec![RosterAdult {
                id: "u-nick".into(),
                guardian: true,
                name: "Nick Carter".into(),
                login: Some("nick".into()),
            }],
            private_terms: vec!["12 Oak Lane".into()],
            aliases: [("s-eli", "s:A"), ("s-june", "s:B"), ("u-nick", "a:A")]
                .into_iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            today: d("2026-11-13"),
        }
    }

    fn with(mut r: Roster, f: impl FnOnce(&mut Roster)) -> Roster {
        f(&mut r);
        r
    }

    /// S294 check: no real name, login, email, address or date of birth reaches the provider.
    #[tokio::test]
    async fn no_real_name_reaches_the_mock_provider() {
        let r = roster();
        let mut req = ChatRequest {
            meta: RequestMeta { prompt_key: "p@1".into(), feature_key: "test_echo".into() },
            model: "m".into(),
            system: Some(
                "You help the Demo Homeschool family. Nick Carter (login nick, nick@example.com) asks.".into(),
            ),
            messages: vec![Message {
                role: Role::User,
                parts: vec![
                    Part::Text(
                        "Eli's essay is late; JUNE helped. Eli Carter was born 2016-03-14. We live at 12 Oak Lane."
                            .into(),
                    ),
                    Part::ToolResult { id: "t1".into(), content: "June Carter: 3 of 4".into(), is_error: false },
                ],
            }],
            tools: vec![ToolSpec {
                name: "lookup".into(),
                description: "Look up Eli's grades".into(),
                parameters: json!({ "type": "object", "properties": { "student": { "type": "string", "description": "e.g. June" } } }),
            }],
            output: OutputFormat::JsonSchema {
                name: "x".into(),
                schema: json!({ "type": "object", "description": "About Eli", "properties": { "student": { "const": "Eli Carter", "birthdate": "2016-03-14" } } }),
            },
            max_tokens: 64,
            timeout: Duration::from_secs(5),
        };
        let p = Pseudonymizer::new(&r, &serde_json::to_string(&req).unwrap());
        p.mask_request(&mut req);
        let m = MockProvider::new("mock", Locality::Cloud)
            .on("p@1", [MockReply::Text("Student A's essay; Student B helped. Parent A asked.".into())]);
        let out = m.chat(Cleared::new(req, DataClass::D2, Locality::Cloud), None).await.unwrap();
        let seen = m.seen_text();
        for leak in ["Eli", "June", "JUNE", "Carter", "Nick", "nick", "example.com", "Oak Lane", "2016-03-14", "Demo"] {
            assert!(!seen.contains(leak), "{leak} reached the provider: {seen}");
        }
        for kept in [
            "Student A",
            "Student B",
            "Parent A",
            "[email]",
            "[private]",
            "[date of birth]",
            "Household H",
            "\"age\":10",
        ] {
            assert!(seen.contains(kept), "{kept} missing: {seen}");
        }
        assert_eq!(p.scan(&seen), None, "the scanner finds nothing left");
        assert_eq!(p.unmask_text(&out.text), "Eli's essay; June helped. Nick asked.");
        assert_eq!(
            (p.label("s-eli").as_deref(), p.age("s-eli"), p.age("s-june")),
            (Some("Student A"), Some(10), Some(8))
        );
    }

    #[test]
    fn longest_name_first_and_surnames_dropped() {
        let p = Pseudonymizer::new(&roster(), "");
        assert_eq!(p.mask_text("June Carter and June and Carter"), "Student B and Student B and [name]");
    }

    // ---- privacy review (S295): each finding as a regression test

    #[test]
    fn scripts_without_spaces() {
        let r = with(roster(), |r| {
            r.students.push(RosterStudent { id: "s-wang".into(), name: "王小明".into(), birthdate: None });
            r.students.push(RosterStudent { id: "s-sakura".into(), name: "さくら".into(), birthdate: None });
            r.aliases.insert("s-wang".into(), "s:C".into());
            r.aliases.insert("s-sakura".into(), "s:D".into());
        });
        let p = Pseudonymizer::new(&r, "");
        assert_eq!(p.mask_text("王小明的作文写得很好"), "Student C的作文写得很好");
        assert_eq!(p.mask_text("さくらちゃんの宿題"), "Student Dちゃんの宿題");
        assert_eq!(p.scan("王小明的作文"), Some(LeakKind::Name));
    }

    #[test]
    fn punctuation_at_the_edges_and_nicknames() {
        let r = with(roster(), |r| {
            r.private_terms = vec!["123 Main St.".into(), "@carterclan".into(), "Grace Church (Austin)".into()];
            r.students[0].name = "Elizabeth \"Lizzie\" Carter".into();
        });
        let p = Pseudonymizer::new(&r, "");
        assert_eq!(p.mask_text("We live at 123 Main St. in Austin"), "We live at [private] in Austin");
        assert_eq!(p.mask_text("follow @carterclan"), "follow [private]");
        assert_eq!(p.mask_text("at Grace Church (Austin) on Sunday"), "at [private] on Sunday");
        assert_eq!(p.mask_text("Lizzie wrote this"), "[name] wrote this");
    }

    #[test]
    fn names_joined_to_digits_underscores_and_plurals() {
        let p = Pseudonymizer::new(&roster(), "");
        assert_eq!(p.mask_text("Attached: Eli_Carter_essay.docx"), "Attached: Student A_[name]_essay.docx");
        assert_eq!(p.mask_text("The Carters visited"), "The [name]s visited");
        assert_eq!(p.mask_text("user eli2016"), "user Student A2016");
        assert_eq!(p.mask_text("EliCarter"), "Student A[name]");
        // All lower case and joined: not masked, but the scanner catches it.
        assert_eq!(p.scan("elicarter2016"), Some(LeakKind::Name));
        assert_eq!(p.scan("eligible relies"), None, "a name inside another word is not a hit");
    }

    #[test]
    fn unicode_forms_and_apostrophes() {
        let r = with(roster(), |r| {
            r.students[0].name = "Zoë Li".into();
            r.adults[0].name = "Liam O'Brien".into();
        });
        let p = Pseudonymizer::new(&r, "");
        assert_eq!(p.mask_text("Zoe\u{0308} read a book"), "Student A read a book", "NFD input");
        assert_eq!(p.mask_text("Liam O\u{2019}Brien and the O\u{2019}Briens"), "Parent A and the [name]s");
    }

    #[test]
    fn short_names_and_logins() {
        let r = with(roster(), |r| {
            r.students[0].name = "Zoë Li".into();
            r.adults[0].name = "Bo Ng".into();
            r.adults[0].login = Some("dc".into());
        });
        let p = Pseudonymizer::new(&r, "");
        assert_eq!(
            p.mask_text("Ms. Li called; Mr. Ng too; approved by dc"),
            "Ms. [name] called; Mr. [name] too; approved by Parent A"
        );
        assert_eq!(p.mask_text("a lithium li-ion battery"), "a lithium li-ion battery", "short names only as written");
        assert_eq!(p.mask_text("LI"), "[name]");
    }

    #[test]
    fn household_name_words() {
        let r = with(roster(), |r| r.household_name = "Maplewood Academy".into());
        let p = Pseudonymizer::new(&r, "");
        assert_eq!(p.mask_text("Maplewood's fall term starts"), "[name]'s fall term starts");
        assert_eq!(p.mask_text("Maplewood Academy"), "Household H");
        assert_eq!(p.mask_text("the academy"), "the academy", "ordinary words are left alone");
    }

    #[test]
    fn dates_of_birth_in_many_forms() {
        let p = Pseudonymizer::new(&roster(), "");
        for s in [
            "born 14/03/2016",
            "3/14/16",
            "2016/03/14",
            "03-14-2016",
            "Mar 14, 2016",
            "March 14th, 2016",
            "14 March 2016",
            "march 14, 2016",
        ] {
            assert_eq!(p.mask_text(s).matches("[date of birth]").count(), 1, "{s}");
        }
        let mut v = json!({ "dateOfBirth": "03-14-2016", "child_dob": "nope" });
        p.mask_value(&mut v);
        assert_eq!(v, json!({ "age": 10, "child_dob": "[date of birth]" }));
    }

    #[test]
    fn international_email_addresses() {
        let p = Pseudonymizer::new(&roster(), "");
        assert_eq!(p.mask_text("write to josé@example.com or nick@exämple.com"), "write to [email] or [email]");
    }

    #[test]
    fn only_used_labels_are_restored() {
        let p = Pseudonymizer::new(&roster(), "");
        p.mask_text("How did Eli do?");
        assert_eq!(
            p.unmask_text("Student A did well. Example: Student B scored 80, Household H signed."),
            "Eli did well. Example: Student B scored 80, Household H signed."
        );
    }

    #[test]
    fn restorer_holds_partial_and_extendable_labels() {
        let p = Pseudonymizer::new(&roster(), "");
        p.mask_text("Eli");
        let mut r = p.restorer();
        let mut seen = vec![];
        for piece in ["Hel", "lo Stu", "dent", " A", "! Bye"] {
            seen.push(r.push(piece));
        }
        assert!(seen.iter().all(|s| !s.contains("Stu")), "{seen:?}");
        assert_eq!(seen.last().unwrap(), "Hello Eli! Bye");
        // "Student At" + "tendance": never shown as "Eli" first.
        let mut r = p.restorer();
        let a = r.push("Record ");
        let b = r.push("Student At");
        let c = r.push("tendance today");
        assert!(!a.contains("Eli") && !b.contains("Eli"), "{a:?} {b:?}");
        assert_eq!(c, "Record Student Attendance today");
    }

    #[test]
    fn label_sets_switch_case_insensitively() {
        let p = Pseudonymizer::new(&roster(), "compare with student a and Learner A from the co-op");
        assert_eq!(p.mask_text("Eli"), "Pupil A");
        assert_eq!(p.mask_text("Nick"), "Caregiver A");
        let q = Pseudonymizer::new(&roster(), "Compare with Student A from last year.");
        assert_eq!(q.mask_text("Eli"), "Learner A");
        assert_eq!(q.unmask_text("Learner A and Student A"), "Eli and Student A");
    }

    #[test]
    fn json_keys_never_collide_and_are_restored() {
        let p = Pseudonymizer::new(&roster(), "");
        let mut v = json!({ "scores": { "Eli": 90, "Eli Carter": 85, "Carter": 1, "Stone": 2 } });
        p.mask_value(&mut v);
        assert_eq!(v["scores"].as_object().unwrap().len(), 4, "{v}");
        let mut back = json!({ "Student A": { "note": "Student A improved" } });
        p.unmask_value(&mut back);
        assert_eq!(back, json!({ "Eli": { "note": "Eli improved" } }));
    }

    #[test]
    fn titles_are_not_first_names() {
        let r = with(roster(), |r| r.adults[0].name = "Mrs. Dana Carter".into());
        let p = Pseudonymizer::new(&r, "");
        assert_eq!(p.mask_text("Dana said"), "Parent A said");
        assert_eq!(p.unmask_text("Parent A should review this"), "Dana should review this");
    }

    #[test]
    fn a_login_that_is_a_label_word_does_not_block() {
        let r = with(roster(), |r| r.adults[0].login = Some("parent".into()));
        let p = Pseudonymizer::new(&r, "");
        let masked = p.mask_text("ask parent about Eli");
        assert_eq!(masked, "ask Parent A about Student A");
        assert_eq!(p.scan(&masked), None);
    }

    /// G24 (S344): a one-word login inside an ordinary word is not a leak.
    #[test]
    fn a_one_word_login_inside_another_word_does_not_block() {
        let r = with(roster(), |r| r.adults[0].login = Some("mary".into()));
        let p = Pseudonymizer::new(&r, "");
        let masked = p.mask_text("Answer as JSON with \"summary\" and \"changes\".");
        assert_eq!(p.scan(&masked), None);
        assert_eq!(p.scan(&p.mask_text("approved by mary")), None, "the word itself is masked");
        assert_eq!(p.scan("approved by mary"), Some(LeakKind::Login), "and still caught unmasked");

        let r = with(roster(), |r| r.adults[0].login = Some("demo".into()));
        let p = Pseudonymizer::new(&r, "");
        assert_eq!(p.scan("Explain the demographics of Texas."), None);

        let r = with(roster(), |r| r.adults[0].login = Some("dana.k".into()));
        let p = Pseudonymizer::new(&r, "");
        assert_eq!(p.scan("signed danak"), Some(LeakKind::Login), "a split login written joined");
    }

    #[test]
    fn a_word_two_people_use_restores_to_nobody() {
        let r = with(roster(), |r| {
            r.students[0].name = "Morgan Smith".into();
            r.adults[0].name = "Pat Morgan".into();
        });
        let p = Pseudonymizer::new(&r, "");
        assert_eq!(p.mask_text("Mr. Morgan graded the quiz"), "Mr. [name] graded the quiz");
    }

    #[test]
    fn scanner_finds_injected_name_kind_only() {
        let p = Pseudonymizer::new(&roster(), "");
        assert_eq!(p.scan("ask eli about it"), Some(LeakKind::Name));
        assert_eq!(p.scan("write to a@b.org"), Some(LeakKind::Email));
        assert_eq!(p.scan("born 3/14/2016"), Some(LeakKind::Birthdate));
        assert_eq!(p.scan("near 12 oak lane"), Some(LeakKind::PrivateTerm));
        assert_eq!(p.scan("Student A did well"), None);
    }

    #[tokio::test]
    async fn aliases_stable_after_student_deleted() {
        let pool = open_in_memory().await.unwrap();
        let w = crate::scheduler::testkit::week(&pool).await;
        let h = w.actor.household_id.clone();
        let today = d("2026-11-13");
        let first = Roster::load(&pool, &h, today).await.unwrap();
        let p = Pseudonymizer::new(&first, "");
        let (eli, june) = (p.label(&w.eli).unwrap(), p.label(&w.june).unwrap());
        assert_ne!(eli, june);
        // Remove Eli: June keeps her letter, and a new student gets a letter never used.
        sqlx::query("PRAGMA foreign_keys=OFF").execute(&pool).await.unwrap();
        sqlx::query("DELETE FROM student WHERE id=?").bind(&w.eli).execute(&pool).await.unwrap();
        let id = crate::ids::new_id();
        sqlx::query("INSERT INTO student (id, household_id, display_name, birthdate, color, created_at, updated_at) VALUES (?,?,?,?,?,?,?)")
            .bind(&id)
            .bind(&h)
            .bind("Ruth")
            .bind("2020-01-01")
            .bind("teal")
            .bind("2026-11-13T00:00:00Z")
            .bind("2026-11-13T00:00:00Z")
            .execute(&pool)
            .await
            .unwrap();
        let again = Roster::load(&pool, &h, today).await.unwrap();
        let p2 = Pseudonymizer::new(&again, "");
        assert_eq!(p2.label(&w.june).unwrap(), june);
        let ruth = p2.label(&id).unwrap();
        assert!(ruth != eli && ruth != june, "{ruth}");
    }

    #[tokio::test]
    async fn concurrent_loads_never_share_a_letter() {
        let pool = open_in_memory().await.unwrap();
        let w = crate::scheduler::testkit::week(&pool).await;
        let h = w.actor.household_id.clone();
        let today = d("2026-11-13");
        let (a, b) = tokio::join!(Roster::load(&pool, &h, today), Roster::load(&pool, &h, today));
        assert_eq!(a.unwrap().aliases, b.unwrap().aliases);
    }
}
