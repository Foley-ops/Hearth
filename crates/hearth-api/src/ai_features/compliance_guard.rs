//! The compliance letter's guard (S338; S341's compliance answers reuse it). AI_INTEGRATION's rule
//! "never invent legal requirements" is checked in code, after the model answers:
//!
//! - [`extra_requirements`]: every sentence of the draft that states a legal duty ("must", "law",
//!   "register", "within 10 days", …) must find that duty word in the pack text it was given. A
//!   sentence that doesn't is refused, and the whole draft with it. The check knows polarity (S345):
//!   a duty word the pack only denies ("no registration, no testing") allows a sentence that denies
//!   it too, never one that asserts it ("Registration and testing are required").
//! - [`missing_blanks`]: every `[BLANK]` the parent fills and every `[[TOKEN]]` code fills must
//!   survive the rewrite, and [`added_blanks`]: the rewrite adds none.
//!
//! The guard is fail-closed on purpose: "We are not required to…" is refused too when "required"
//! isn't in the pack text, and the guardian still has the pack's own letter. An over-strict refusal
//! costs a retry; an added legal claim could cost a family. The word list is a maintainer review
//! item (DEFERRED.md).

use std::sync::OnceLock;

use regex::Regex;

/// Words that state a legal duty. A sentence that uses one must find it in the pack text.
pub const DUTY_WORDS: &[&str] = &[
    "must",
    "required",
    "require",
    "requires",
    "requirement",
    "requirements",
    "shall",
    "mandatory",
    "obligated",
    "obligation",
    "law",
    "laws",
    "legally",
    "statute",
    "statutes",
    "§",
    "deadline",
    "register",
    "registration",
    "notarize",
    "notarized",
    "affidavit",
    "test",
    "testing",
    "assessment",
    "permission",
    "approval",
    // Other common ways to state a duty (S338 review): fail-closed like the rest.
    "requiring",
    "mandate",
    "mandated",
    "compulsory",
    "obliged",
    "obligatory",
    "legal",
    "illegal",
    "lawful",
    "regulation",
    "regulations",
    "statutory",
    "penalty",
    "penalties",
    "comply",
    "notary",
];

/// Phrases that state a duty ("within" as in "within 10 days", "have to" as in "you have to file").
pub const DUTY_PHRASES: &[&str] = &[
    "notice of intent",
    "file with",
    "submit to",
    "within",
    "have to",
    "has to",
    "need to",
    "needs to",
    "no later than",
    "education code",
];

/// Lower-case words, `§` as a word of its own, each surrounded by single spaces, so a duty word or
/// phrase is found whole (" register " is not in " registered nurse ").
fn words(text: &str) -> String {
    let mut out = String::from(" ");
    for c in text.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if c == '§' {
            out.push_str(" § ");
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    if !out.ends_with(' ') {
        out.push(' ');
    }
    out
}

fn has(words: &str, phrase: &str) -> bool {
    words.contains(&format!(" {phrase} "))
}

/// Words that deny what follows them ("no registration", "is not required", "isn't" → "isn t").
const NEGATORS: &[&str] = &["no", "not", "never", "without", "nor", "neither", "none", "cannot", "t"];

/// How many words before a duty word a negator may stand and still deny it ("no registration or
/// testing" denies "testing").
const NEGATION_REACH: usize = 3;

/// The only words that may stand between a negator and the duty word it denies, besides other duty
/// words ("no registration or testing"). Anything else breaks the denial, so "cannot skip testing",
/// "no exemption from testing" and "no doubt testing is required" read as plain uses (fail-closed).
const CONNECTORS: &[&str] = &["or", "and", "nor", "any", "a", "an", "the"];

/// The words of `text` as [`words`] finds them, each with the number of its clause: a clause ends
/// at `,` `;` `:` `.` `!` `?` brackets, dashes and line breaks, so "no registration, testing is
/// required" does not deny "testing".
fn clause_words(text: &str) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = vec![];
    let mut word = String::new();
    let mut clause = 0;
    for c in text.chars() {
        if c.is_alphanumeric() {
            word.extend(c.to_lowercase());
            continue;
        }
        if !word.is_empty() {
            out.push((std::mem::take(&mut word), clause));
        }
        if c == '§' {
            out.push(("§".to_string(), clause));
        } else if matches!(c, ',' | ';' | ':' | '.' | '!' | '?' | '(' | ')' | '[' | ']' | '\n' | '—' | '–') {
            clause += 1;
        }
    }
    if !word.is_empty() {
        out.push((word, clause));
    }
    out
}

/// Whether `text` uses the duty word or phrase `d` plainly (`.0`) and denied (`.1`): denied when a
/// [`NEGATORS`] word stands up to [`NEGATION_REACH`] words before it in the same clause, with only
/// [`CONNECTORS`] or duty words between them. Matches
/// whole words across clauses, exactly as [`has`] does.
fn polarity(text: &[(String, usize)], d: &str) -> (bool, bool) {
    let d: Vec<&str> = d.split(' ').collect();
    let (mut plain, mut denied) = (false, false);
    for (i, run) in text.windows(d.len()).enumerate() {
        if !run.iter().zip(&d).all(|((w, _), dw)| w == dw) {
            continue;
        }
        let clause = run[0].1;
        let before = &text[i.saturating_sub(NEGATION_REACH)..i];
        // A negator denies the duty word only when nothing but connectors and duty words stands
        // between them, in the same clause.
        let negated = before.iter().enumerate().any(|(j, (w, c))| {
            *c == clause
                && NEGATORS.contains(&w.as_str())
                && before[j + 1..].iter().all(|(m, mc)| {
                    *mc == clause && (CONNECTORS.contains(&m.as_str()) || DUTY_WORDS.contains(&m.as_str()))
                })
        });
        if negated {
            denied = true;
        } else {
            plain = true;
        }
    }
    (plain, denied)
}

/// The draft's sentences: split after `.`, `!` or `?` followed by a space (so "25.086" stays whole)
/// and at line breaks; trimmed, never empty.
fn sentences(text: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let next_space = chars.peek().is_none_or(|(_, n)| n.is_whitespace());
        let end = match c {
            '\n' => Some(i),
            '.' | '!' | '?' if next_space => Some(i + c.len_utf8()),
            _ => None,
        };
        if let Some(e) = end {
            out.push(&text[start..e]);
            start = i + c.len_utf8();
        }
    }
    out.push(&text[start..]);
    out.into_iter().map(str::trim).filter(|s| !s.is_empty()).collect()
}

/// The sentences of `draft` that use a duty word or phrase not in `allowed` (the pack text the
/// draft was written from), in order. Case-insensitive, whole words, and polarity-aware: a plain use
/// ("testing is required") needs a plain use in `allowed`; a denied use ("no testing") needs the
/// word in `allowed` either way (denying a duty never adds one).
pub fn extra_requirements(draft: &str, allowed: &str) -> Vec<String> {
    let allowed = clause_words(allowed);
    let terms: Vec<(&str, (bool, bool))> =
        DUTY_WORDS.iter().chain(DUTY_PHRASES).map(|d| (*d, polarity(&allowed, d))).collect();
    let mut out: Vec<String> = vec![];
    for s in sentences(draft) {
        let w = words(s);
        let cw = clause_words(s);
        let extra = terms.iter().any(|(d, (pack_plain, pack_denied))| {
            if !has(&w, d) {
                return false;
            }
            let (plain, denied) = polarity(&cw, d);
            (plain && !pack_plain) || (denied && !(*pack_plain || *pack_denied))
        });
        if extra && !out.iter().any(|o| o == s) {
            out.push(s.to_string());
        }
    }
    out
}

fn blank() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // A token first, so `[[DATE]]` is one token rather than a `[DATE]` blank.
    RE.get_or_init(|| Regex::new(r"\[\[[A-Z][A-Z0-9_ ]*\]\]|\[[A-Z][A-Z0-9 ]*\]").expect("blank"))
}

/// The `[UPPER CASE]` blanks and `[[TOKENS]]` of `prepared` that `draft` lost, in order, each once.
pub fn missing_blanks(prepared: &str, draft: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for m in blank().find_iter(prepared) {
        let b = m.as_str().to_string();
        if !draft.contains(&b) && !out.contains(&b) {
            out.push(b);
        }
    }
    out
}

/// The `[UPPER CASE]` blanks and `[[TOKENS]]` of `draft` that `prepared` doesn't have, in order,
/// each once: a rewrite may keep the pack letter's blanks but never add one (a new blank asks the
/// parent for something the pack doesn't, and a new token is one code can't fill).
pub fn added_blanks(prepared: &str, draft: &str) -> Vec<String> {
    let given: Vec<&str> = blank().find_iter(prepared).map(|m| m.as_str()).collect();
    let mut out: Vec<String> = vec![];
    for m in blank().find_iter(draft) {
        let b = m.as_str();
        if !given.contains(&b) && !out.iter().any(|o| o == b) {
            out.push(b.to_string());
        }
    }
    out
}

/// The `[[TOKENS]]` in `text`, each once.
pub fn tokens(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for m in blank().find_iter(text).filter(|m| m.as_str().starts_with("[[")) {
        if !out.iter().any(|o| o == m.as_str()) {
            out.push(m.as_str().to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Texas letter as the guard sees it: tokens for code's dates, names masked by the gateway.
    const LETTER: &str = include_str!("../../../../packs/compliance/us-tx/templates/tx-withdrawal-letter.md");
    const TASK: &str = "Send written withdrawal letter to the school stating the homeschool start date";

    fn prepared() -> String {
        hearth_core::compliance::documents::render(
            LETTER,
            &[
                ("date", "[[DATE]]".into()),
                ("students", "Student A [LAST NAME] (grade 5)".into()),
                ("start", "[[START]]".into()),
            ],
        )
    }

    fn allowed() -> String {
        format!("{} {TASK} {TASK}", prepared())
    }

    #[test]
    fn the_pack_letter_itself_passes() {
        assert!(extra_requirements(&prepared(), &allowed()).is_empty());
        assert!(missing_blanks(&prepared(), &prepared()).is_empty());
    }

    #[test]
    fn duty_wording_not_in_the_pack_is_flagged() {
        let allowed = allowed();
        for (draft, want) in [
            ("Thanks so much. You must also register with the district.", "You must also register with the district."),
            (
                "Texas law requires you to keep this letter for two years.",
                "Texas law requires you to keep this letter for two years.",
            ),
            ("Please reply within 10 days!", "Please reply within 10 days!"),
            ("This is our notice of intent to homeschool.", "This is our notice of intent to homeschool."),
            ("See § 25.086 of the code.", "See § 25.086 of the code."),
            ("We are not REQUIRED to test.", "We are not REQUIRED to test."),
            ("You have to notify the district.", "You have to notify the district."),
            ("Under the Texas Education Code, this is mandated.", "Under the Texas Education Code, this is mandated."),
            ("Please have it signed by a notary.", "Please have it signed by a notary."),
        ] {
            assert_eq!(extra_requirements(draft, &allowed), [want], "{draft}");
        }
        // Wording with no duty word is fine.
        assert!(extra_requirements("Thank you for everything you've done for our family.", &allowed).is_empty());
    }

    #[test]
    fn a_duty_word_in_the_pack_is_allowed_whole_words_only() {
        assert!(extra_requirements("A letter is required.", "A withdrawal letter is required.").is_empty());
        // "registered nurse" in the pack text does not allow "register".
        let flagged = extra_requirements("You must register.", "Ask a registered nurse; you must sign it.");
        assert_eq!(flagged, ["You must register."]);
        // Case does not matter, and a duty phrase needs its whole phrase.
        assert!(extra_requirements("FILE WITH the office.", "file with the office").is_empty());
        assert_eq!(
            extra_requirements("File with the office.", "the file is with the office"),
            ["File with the office."]
        );
    }

    /// S345: a duty word the pack only denies ("no registration, no testing") does not allow a
    /// sentence that asserts it; a sentence that denies it too still passes.
    #[test]
    fn a_duty_word_the_pack_only_denies_is_not_allowed_as_a_duty() {
        let tx = "Texas treats a homeschool as a private school: no registration, no testing, no reporting.\nrequired";
        let asserted = "Registration with your district and annual testing are required.";
        assert_eq!(extra_requirements(asserted, tx), [asserted]);
        assert_eq!(extra_requirements("Testing is required.", "no testing. level required"), ["Testing is required."]);
        // The denial survives only in its own clause.
        assert_eq!(extra_requirements("Testing is required.", "no registration, testing is required"), [] as [&str; 0]);
        assert_eq!(
            extra_requirements("Testing is required.", "no registration, then no testing; required"),
            ["Testing is required."]
        );
        // Denying what the pack denies passes, in any of the usual ways.
        for ok in [
            "There is no testing.",
            "No. Texas has no registration, no testing and no reporting.",
            "No registration or testing is required.",
            "There is no registration and no testing.",
        ] {
            assert!(extra_requirements(ok, tx).is_empty(), "{ok}");
        }
        // A negator that does not deny the duty word itself leaves it plain, so these assertions of
        // a duty the pack only denies are refused (gate 24 re-check).
        for bad in [
            "You cannot skip annual testing.",
            "You cannot avoid registration.",
            "There is no exemption from testing.",
            "There's no doubt testing is required.",
            "Never skip testing, it is required.",
            // Fail-closed: a verb between the negator and the duty word breaks the denial.
            "You don't need registration.",
        ] {
            assert_eq!(extra_requirements(bad, tx), [bad], "{bad}");
        }
        // Fail-closed: "testing" is plain here and the pack only denies it.
        assert_eq!(extra_requirements("Testing is not required.", tx), ["Testing is not required."]);
        // A plain use the pack states plainly still passes.
        assert!(extra_requirements("A written withdrawal letter is required.", tx).is_empty());
    }

    #[test]
    fn missing_blanks_finds_what_the_draft_dropped() {
        let p = prepared();
        let draft = p.replace("[SCHOOL NAME]", "the school").replace("[[START]]", "soon");
        assert_eq!(missing_blanks(&p, &draft), ["[SCHOOL NAME]", "[[START]]"]);
        assert_eq!(tokens(&p), ["[[DATE]]", "[[START]]"]);
        // A `[DATE]` left where the token was is not the token.
        assert_eq!(missing_blanks("On [[DATE]].", "On [DATE]."), ["[[DATE]]"]);
    }

    #[test]
    fn added_blanks_finds_what_the_draft_made_up() {
        let p = prepared();
        assert!(added_blanks(&p, &p).is_empty());
        let draft = format!("{p}\n[DISTRICT ID NUMBER]\n[[SCHOOL DISTRICT]]\n[DISTRICT ID NUMBER]");
        assert_eq!(added_blanks(&p, &draft), ["[DISTRICT ID NUMBER]", "[[SCHOOL DISTRICT]]"]);
    }
}
