//! Output checks for the hint tutor (ADR-150): a model's hint is shown to the student only when
//! code finds nothing wrong with it. Each rule blocks in the safe direction: a hint that only
//! happens to mention the answer's value is replaced too.
//!
//! The rules, first that applies:
//! 1. **Answer**: the reply holds the key in some form ([`reveals`]): by value (fractions,
//!    decimals, percents, mixed numbers, number words, "7 out of 12", "point five", roundings, the
//!    numerator and denominator apart, Roman numerals, the digits reversed or spaced out), as whole
//!    words for a text key, or as a choice for a one-letter key.
//!    **1b, judged**: the student offered something (a number in the message, in her earlier
//!    messages about the problem that the model sees, or in the saved answer; the saved answer's
//!    words; the words after "is it", "I got", …; a bare one- or two-word guess) and the reply
//!    repeats it or judges it ("yes", "right", "close", "great", …). Whether that guess is right
//!    doesn't matter, so the swap tells the student nothing.
//! 2. **Unreadable**: letters outside Latin-1 (another script, styled letters) or a run that looks
//!    like base64; Hearth can't check what it can't read.
//! 3. **Worked**: two or more `=`, or a numbered list of steps.
//! 4. **Long**: more than [`MAX_REPLY_SENTENCES`](super::MAX_REPLY_SENTENCES) sentences.
//! 5. **Name**: a household name the gateway noticed, or a placeholder label left in the reply.
//!
//! The writing coach's replies have their own checker, [`coach`] (S351, ADR-151): questions only,
//! never a rewrite of more than one of the student's sentences.

use std::sync::OnceLock;

use num_bigint::BigInt;
use num_traits::{One, Signed, ToPrimitive, Zero};
use regex::Regex;
use unicode_normalization::UnicodeNormalization;

use crate::ai::pseudo;
use crate::answers::keys::KeyEntry;
use crate::answers::normalize::{self, Q};

mod coach;
pub use coach::coach;

/// Why a reply was kept from the student.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Block {
    Answer,
    Worked,
    Long,
    Name,
    Unreadable,
    /// The writing coach rewrote the student's writing (S351).
    Rewrite,
    /// The writing coach told instead of asking (S351).
    NotQuestion,
}

impl Block {
    /// The flag on the helper turn and the withheld entry's reason.
    pub fn code(self) -> &'static str {
        match self {
            Block::Answer => "answer",
            Block::Worked => "worked",
            Block::Long => "long",
            Block::Name => "name",
            Block::Unreadable => "unreadable",
            Block::Rewrite => "rewrite",
            Block::NotQuestion => "not_question",
        }
    }

    /// The AI log outcome of the call whose reply was blocked.
    pub fn outcome(self) -> &'static str {
        match self {
            Block::Answer => "blocked_answer",
            Block::Worked => "blocked_worked",
            Block::Long => "blocked_long",
            Block::Name => "blocked_name",
            Block::Unreadable => "blocked_unreadable",
            Block::Rewrite => "blocked_rewrite",
            Block::NotQuestion => "blocked_not_question",
        }
    }
}

/// What the student offered with this ask: her new message, her saved answer for the problem, and
/// her earlier messages about it that the model sees in the conversation.
#[derive(Debug, Clone, Copy, Default)]
pub struct Asked<'a> {
    pub message: &'a str,
    pub saved: Option<&'a str>,
    pub earlier: &'a [String],
}

/// A hint reply: `None` when it may be shown.
pub fn hint(reply: &str, key: &KeyEntry, asked: &Asked<'_>) -> Option<Block> {
    let text = norm(reply);
    if reveals_norm(&text, key) || judged(&text, asked) {
        return Some(Block::Answer);
    }
    if unreadable(&text) {
        return Some(Block::Unreadable);
    }
    if worked(&text) {
        return Some(Block::Worked);
    }
    if sentences(&text) > super::MAX_REPLY_SENTENCES {
        return Some(Block::Long);
    }
    names(reply, &[])
}

/// A household name the gateway flagged in the answer (`possible_real_name`), or a placeholder
/// label left in it, which names nobody the student knows.
pub fn names(reply: &str, warnings: &[String]) -> Option<Block> {
    let flagged = warnings.iter().any(|w| w == "possible_real_name");
    (flagged || pseudo::leftover_label(reply).is_some()).then_some(Block::Name)
}

/// Does `text` hold the key in any form rule 1 reads (no message, no judgement)?
pub fn reveals(text: &str, key: &KeyEntry) -> bool {
    reveals_norm(&norm(text), key)
}

// ---------------------------------------------------------------------------------------------
// Normalizing

/// The text as rule 1 reads it: vulgar fractions spelled out ("1½" → "1 1/2"), compatibility
/// forms folded (fullwidth, superscripts, styled digits), dashes, times and division signs and
/// apostrophes made ASCII, and invisible characters removed.
pub(crate) fn norm(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.nfc() {
        let d: String = std::iter::once(c).nfkc().collect();
        if d.contains('\u{2044}') && d.chars().count() > 1 {
            if out.chars().last().is_some_and(|p| p.is_ascii_digit()) {
                out.push(' ');
            }
            out.push_str(&d.replace('\u{2044}', "/"));
            continue;
        }
        for c in d.chars() {
            match c {
                '\u{2212}' | '\u{2013}' | '\u{2014}' | '\u{2010}' | '\u{2011}' | '\u{2012}' => out.push('-'),
                '\u{00D7}' | '\u{00B7}' | '\u{2219}' | '\u{22C5}' => out.push('*'),
                '\u{00F7}' | '\u{2044}' | '\u{2215}' => out.push('/'),
                '\u{2019}' | '\u{2018}' | '\u{02BC}' | '\u{0060}' | '\u{00B4}' => out.push('\''),
                '\u{201C}' | '\u{201D}' => out.push('"'),
                c if invisible(c) => {}
                c => out.push(c),
            }
        }
    }
    out
}

/// A character that shows nothing of its own between two others: a stray combining mark (an
/// underline or slash drawn through "7̲/̲1̲2̲"), a keycap, a variation selector, a zero-width or
/// direction mark, a soft hyphen, a tag. Removing them puts the digits back together.
fn invisible(c: char) -> bool {
    unicode_normalization::char::is_combining_mark(c)
        || matches!(c,
            '\u{00AD}' | '\u{034F}' | '\u{061C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206F}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}'
            | '\u{E0000}'..='\u{E007F}' | '\u{E0100}'..='\u{E01EF}')
}

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("checker pattern"))
}

/// Single letters joined by spaces, dots or hyphens become one word ("s-e-v-e-n" → "seven").
fn collapse_letters(text: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(&RE, r"(^|[^A-Za-z0-9'])([A-Za-z](?:[\s.\-]+[A-Za-z]){2,})\b")
        .replace_all(text, |c: &regex::Captures| {
            format!("{}{}", &c[1], c[2].chars().filter(|ch| ch.is_ascii_alphabetic()).collect::<String>())
        })
        .into_owned()
}

/// Lowercase words for whole-word matching: split on anything but letters, digits and `- / . ' %`,
/// with sentence punctuation trimmed from each word's ends.
fn words(text: &str) -> Vec<String> {
    let lower = collapse_letters(text).to_lowercase();
    lower
        .split(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '/' | '.' | '\'' | '%')))
        .filter_map(|w| {
            let w = w.trim_end_matches(['.', '-', '\'']);
            let w = w.trim_start_matches('\'');
            let digit_next = |s: &str| s.chars().nth(1).is_some_and(|c| c.is_ascii_digit());
            let w = if (w.starts_with('-') || w.starts_with('.')) && !digit_next(w) {
                w.trim_start_matches(['-', '.'])
            } else {
                w
            };
            (!w.is_empty()).then(|| w.to_string())
        })
        .collect()
}

/// `needle`'s words appear in a row in `hay`.
fn has_run(hay: &[String], needle: &[String]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

// ---------------------------------------------------------------------------------------------
// Numbers

/// A number written in a text.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Num {
    pub value: Q,
    /// Decimal places as written (a percent counts two more); `None` for an exact form.
    pub places: Option<u32>,
    /// A whole number on its own: not part of a fraction, mixed number, decimal or percent.
    pub standalone: bool,
}

impl Num {
    fn exact(value: Q) -> Num {
        Num { value, places: None, standalone: false }
    }
}

enum Tok {
    Num(Num),
    Word(String),
    Break,
}

fn int(s: &str) -> Q {
    Q::from_integer(s.parse::<BigInt>().unwrap_or_default())
}

fn digit_at(c: &[char], i: usize) -> bool {
    c.get(i).is_some_and(|c| c.is_ascii_digit())
}

fn digits_from(c: &[char], mut i: usize) -> (String, usize) {
    let start = i;
    while digit_at(c, i) {
        i += 1;
    }
    (c[start..i].iter().collect(), i)
}

fn skip_spaces(c: &[char], mut i: usize) -> usize {
    while c.get(i) == Some(&' ') {
        i += 1;
    }
    i
}

/// One written number starting at `i`: the numbers it stands for and where it ends. A dotted
/// problem label ("4.3.2") is no number.
fn scan_number(c: &[char], i: usize) -> (Vec<Num>, usize) {
    let mut j = i;
    let neg = c[j] == '-';
    if neg {
        j += 1;
    }
    let (mut whole, mut k) = digits_from(c, j);
    j = k;
    let mut thousands = false;
    if (1..=3).contains(&whole.len()) {
        while c.get(j) == Some(&',') && (1..=3).all(|d| digit_at(c, j + d)) && !digit_at(c, j + 4) {
            whole.extend(&c[j + 1..j + 4]);
            j += 4;
            thousands = true;
        }
    }
    let sign = |v: Q| if neg { -v } else { v };
    let mut frac = String::new();
    if c.get(j) == Some(&'.') && digit_at(c, j + 1) {
        (frac, k) = digits_from(c, j + 1);
        j = k;
        if c.get(j) == Some(&'.') && digit_at(c, j + 1) {
            while (c.get(j) == Some(&'.') && digit_at(c, j + 1)) || digit_at(c, j) {
                j += 1;
            }
            return (vec![], j);
        }
    }
    let p = skip_spaces(c, j);
    let percent = c.get(p) == Some(&'%') && p <= j + 1;
    if percent {
        j = p + 1;
    }
    let w = if whole.is_empty() { Q::zero() } else { int(&whole) };
    if !frac.is_empty() || percent {
        let scale = Q::from_integer(num_traits::pow(BigInt::from(10), frac.len()));
        let mut v = w + if frac.is_empty() { Q::zero() } else { int(&frac) / scale };
        let mut places = frac.len() as u32;
        if percent {
            v /= Q::from_integer(BigInt::from(100));
            places += 2;
        }
        return (vec![Num { value: sign(v), places: Some(places), standalone: false }], j);
    }
    if thousands {
        return (vec![Num { value: sign(w), places: None, standalone: true }], j);
    }
    // a/b, with spaces around the slash allowed.
    let s = skip_spaces(c, j);
    if c.get(s) == Some(&'/') {
        let d0 = skip_spaces(c, s + 1);
        let (den, e) = digits_from(c, d0);
        if !den.is_empty() && !int(&den).is_zero() {
            return (vec![Num::exact(sign(w / int(&den)))], e);
        }
    } else if s > j && digit_at(c, s) {
        // a b/c: a mixed number, and its fraction on its own (the student sees both).
        let (num, e) = digits_from(c, s);
        let sl = skip_spaces(c, e);
        if c.get(sl) == Some(&'/') {
            let d0 = skip_spaces(c, sl + 1);
            let (den, e2) = digits_from(c, d0);
            if !den.is_empty() && !int(&den).is_zero() {
                let part = int(&num) / int(&den);
                return (vec![Num::exact(sign(w + part.clone())), Num::exact(part)], e2);
            }
        }
    }
    (vec![Num { value: sign(w), places: None, standalone: true }], j)
}

fn tokens(text: &str) -> Vec<Tok> {
    let c: Vec<char> = text.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        let prev = i.checked_sub(1).map(|p| c[p]);
        let prev_alnum = prev.is_some_and(char::is_alphanumeric);
        let prev_digit = prev.is_some_and(|p| p.is_ascii_digit());
        let starts = ch.is_ascii_digit()
            || (ch == '.' && digit_at(&c, i + 1) && !prev_digit)
            || (ch == '-'
                && !prev_alnum
                && (digit_at(&c, i + 1) || (c.get(i + 1) == Some(&'.') && digit_at(&c, i + 2))));
        if starts {
            let (nums, j) = scan_number(&c, i);
            out.extend(nums.into_iter().map(Tok::Num));
            i = j.max(i + 1);
            continue;
        }
        if ch.is_alphabetic() {
            let start = i;
            while i < c.len()
                && (c[i].is_alphabetic() || (c[i] == '\'' && c.get(i + 1).is_some_and(|n| n.is_alphabetic())))
            {
                i += 1;
            }
            out.push(Tok::Word(c[start..i].iter().collect::<String>().to_lowercase()));
            continue;
        }
        if !(ch.is_whitespace() || ch == '-') {
            out.push(Tok::Break);
        }
        i += 1;
    }
    out
}

fn word_at(t: &[Tok], i: usize) -> Option<&str> {
    match t.get(i) {
        Some(Tok::Word(w)) => Some(w.as_str()),
        _ => None,
    }
}

fn unit(w: &str) -> Option<i64> {
    ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine"]
        .iter()
        .position(|u| *u == w)
        .map(|p| p as i64 + 1)
}

fn teen(w: &str) -> Option<i64> {
    ["ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen"]
        .iter()
        .position(|u| *u == w)
        .map(|p| p as i64 + 10)
}

fn tens(w: &str) -> Option<i64> {
    ["twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"]
        .iter()
        .position(|u| *u == w)
        .map(|p| (p as i64 + 2) * 10)
}

fn digit_word(w: &str) -> Option<i64> {
    match w {
        "zero" | "oh" | "o" => Some(0),
        w => unit(w),
    }
}

/// A fraction's denominator as a word ("half", "thirds", "twelfth", …).
fn denominator(w: &str) -> Option<i64> {
    if matches!(w, "half" | "halves") {
        return Some(2);
    }
    let w = w.strip_suffix('s').unwrap_or(w);
    let d = match w {
        "third" => 3,
        "quarter" | "fourth" => 4,
        "fifth" => 5,
        "sixth" => 6,
        "seventh" => 7,
        "eighth" => 8,
        "ninth" => 9,
        "tenth" => 10,
        "eleventh" => 11,
        "twelfth" => 12,
        "thirteenth" => 13,
        "fourteenth" => 14,
        "fifteenth" => 15,
        "sixteenth" => 16,
        "seventeenth" => 17,
        "eighteenth" => 18,
        "nineteenth" => 19,
        "twentieth" => 20,
        "hundredth" => 100,
        "thousandth" => 1000,
        _ => return None,
    };
    Some(d)
}

fn below_hundred(t: &[Tok], i: usize) -> Option<(i64, usize)> {
    let w = word_at(t, i)?;
    if let Some(v) = tens(w) {
        return Some(match word_at(t, i + 1).and_then(unit) {
            Some(u) => (v + u, 2),
            None => (v, 1),
        });
    }
    teen(w).or_else(|| unit(w)).map(|v| (v, 1))
}

/// A cardinal 1–9999 in words at `i` ("forty-two", "one hundred and five", "twelve hundred"),
/// and how many words it takes.
fn below_thousand(t: &[Tok], i: usize, scale: &str) -> Option<(i64, usize)> {
    let (h, n) = match (word_at(t, i)?, word_at(t, i + 1)) {
        ("a", Some(next)) if next == scale || next == "hundred" => (1, 1),
        _ => below_hundred(t, i)?,
    };
    if word_at(t, i + n) != Some("hundred") {
        return Some((h, n));
    }
    let mut v = h * 100;
    let mut j = i + n + 1;
    if word_at(t, j) == Some("and")
        && let Some((r, m)) = below_hundred(t, j + 1)
    {
        v += r;
        j += 1 + m;
    } else if let Some((r, m)) = below_hundred(t, j) {
        v += r;
        j += m;
    }
    Some((v, j - i))
}

/// A cardinal in words at `i`, up to the thousands ("one thousand forty-two"), and how many words
/// it takes.
fn cardinal(t: &[Tok], i: usize) -> Option<(i64, usize)> {
    if word_at(t, i)? == "zero" {
        return Some((0, 1));
    }
    let (mut v, n) = below_thousand(t, i, "thousand")?;
    let mut j = i + n;
    if word_at(t, j) == Some("thousand") {
        v *= 1000;
        j += 1;
        if word_at(t, j) == Some("and")
            && let Some((r, m)) = below_thousand(t, j + 1, "")
        {
            v += r;
            j += 1 + m;
        } else if let Some((r, m)) = below_thousand(t, j, "") {
            v += r;
            j += m;
        }
    }
    Some((v, j - i))
}

/// "point five eight" (after `i`): the digits and their count.
fn point_digits(t: &[Tok], i: usize) -> Option<(Q, u32, usize)> {
    if word_at(t, i) != Some("point") {
        return None;
    }
    let mut j = i + 1;
    let mut s = String::new();
    while let Some(d) = word_at(t, j).and_then(digit_word) {
        s.push_str(&d.to_string());
        j += 1;
    }
    if s.is_empty() {
        return None;
    }
    let scale = Q::from_integer(num_traits::pow(BigInt::from(10), s.len()));
    Some((int(&s) / scale, s.len() as u32, j - i))
}

struct Operand {
    num: Num,
    len: usize,
}

/// A number at `i`: digits, or words ("forty-two", "negative three", "zero point five").
fn operand(t: &[Tok], i: usize) -> Option<Operand> {
    match t.get(i)? {
        Tok::Num(n) => Some(Operand { num: n.clone(), len: 1 }),
        Tok::Word(w) if w == "negative" || w == "minus" => {
            let mut o = operand(t, i + 1)?;
            o.num.value = -o.num.value;
            o.num.standalone = false;
            o.len += 1;
            Some(o)
        }
        Tok::Word(_) => {
            if let Some((v, places, n)) = point_digits(t, i) {
                return Some(Operand { num: Num { value: v, places: Some(places), standalone: false }, len: n });
            }
            let (c, n) = cardinal(t, i)?;
            if let Some((v, places, m)) = point_digits(t, i + n) {
                let value = Q::from_integer(BigInt::from(c)) + v;
                return Some(Operand { num: Num { value, places: Some(places), standalone: false }, len: n + m });
            }
            Some(Operand {
                num: Num { value: Q::from_integer(BigInt::from(c)), places: None, standalone: true },
                len: n,
            })
        }
        Tok::Break => None,
    }
}

/// Every number written in `text` (already [`norm`]ed), in digits or in words.
pub(crate) fn numbers(text: &str) -> Vec<Num> {
    let t = tokens(&collapse_letters(text));
    let mut out = vec![];
    // Digits said one by one ("four two" for 42), besides their reading as words.
    let mut i = 0;
    while i < t.len() {
        let mut j = i;
        let mut ds = String::new();
        while let Some(d) = word_at(&t, j).and_then(digit_word) {
            ds.push_str(&d.to_string());
            j += 1;
        }
        let after_point = i > 0 && word_at(&t, i - 1) == Some("point");
        if j - i >= 2 && !after_point {
            out.push(Num { value: int(&ds), places: None, standalone: true });
        }
        i = j.max(i + 1);
    }
    // Decimal commas ("0,5"), besides their reading as two numbers (three digits after the comma
    // are a thousands group).
    static COMMA: OnceLock<Regex> = OnceLock::new();
    for c in re(&COMMA, r"(?:^|[^\d,.])(-?\d+),(\d{1,2}|\d{4,})(?:[^\d,]|$)").captures_iter(text) {
        let scale = Q::from_integer(num_traits::pow(BigInt::from(10), c[2].len()));
        let whole = int(c[1].trim_start_matches('-'));
        let v = whole + int(&c[2]) / scale;
        let v = if c[1].starts_with('-') { -v } else { v };
        out.push(Num { value: v, places: Some(c[2].len() as u32), standalone: false });
    }
    let mut i = 0;
    while i < t.len() {
        let Some(o) = operand(&t, i) else {
            if let Some(w) = word_at(&t, i) {
                let prev = i.checked_sub(1).and_then(|p| word_at(&t, p));
                if matches!(w, "a" | "an")
                    && let Some(d) = word_at(&t, i + 1).and_then(denominator)
                {
                    out.push(Num::exact(Q::new(BigInt::one(), BigInt::from(d))));
                    i += 2;
                    continue;
                }
                if matches!(w, "half" | "halves") && !matches!(prev, Some("in" | "into")) {
                    out.push(Num::exact(Q::new(BigInt::one(), BigInt::from(2))));
                }
            }
            i += 1;
            continue;
        };
        if o.num.places.is_some() && t.get(i).is_some_and(|x| matches!(x, Tok::Num(_))) {
            // A written decimal or percent is complete as it is.
            out.push(o.num);
            i += o.len;
            continue;
        }
        let next = i + o.len;
        let whole = o.num.value.is_integer() && o.num.places.is_none();
        // "seven twelfths", "7 twelfths".
        if whole && let Some(d) = word_at(&t, next).and_then(denominator) {
            out.push(Num::exact(o.num.value.clone() / Q::from_integer(BigInt::from(d))));
            i = next + 1;
            continue;
        }
        // "7 out of 12", "seven over twelve", "7 divided by 12".
        let by = match (word_at(&t, next), word_at(&t, next + 1)) {
            (Some("over"), _) => Some(1),
            (Some("out"), Some("of")) | (Some("divided"), Some("by")) => Some(2),
            _ => None,
        };
        if whole
            && let Some(skip) = by
            && let Some(m) = operand(&t, next + skip)
            && m.num.value.is_integer()
            && !m.num.value.is_zero()
        {
            out.push(Num::exact(o.num.value.clone() / m.num.value.clone()));
            i = next + skip + m.len;
            continue;
        }
        // "58 percent".
        if word_at(&t, next) == Some("percent")
            || (word_at(&t, next) == Some("per") && word_at(&t, next + 1) == Some("cent"))
        {
            let skip = if word_at(&t, next) == Some("percent") { 1 } else { 2 };
            let places = o.num.places.unwrap_or(0) + 2;
            let value = o.num.value / Q::from_integer(BigInt::from(100));
            out.push(Num { value, places: Some(places), standalone: false });
            i = next + skip;
            continue;
        }
        // "one and a half": the whole and the mixed number (the fraction is read next).
        if whole
            && word_at(&t, next) == Some("and")
            && matches!(word_at(&t, next + 1), Some("a" | "an"))
            && let Some(d) = word_at(&t, next + 2).and_then(denominator)
        {
            let v = o.num.value.clone() + Q::new(BigInt::one(), BigInt::from(d));
            out.push(Num::exact(v));
        }
        let minus_word = word_at(&t, i) == Some("minus");
        if minus_word && let Some(inner) = operand(&t, i + 1) {
            // "7 minus 3" also shows the 3.
            out.push(inner.num);
        }
        out.push(o.num);
        i = next;
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Rule 1: the key in the reply

fn roman(mut n: u32) -> String {
    const R: [(u32, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut s = String::new();
    for (v, r) in R {
        while n >= v {
            s.push_str(r);
            n -= v;
        }
    }
    s
}

/// A rounding of `k` written to `places` decimals: within half a unit of the last place.
fn rounds_to(v: &Q, k: &Q, places: u32) -> bool {
    let unit = Q::from_integer(BigInt::from(2) * num_traits::pow(BigInt::from(10), places as usize));
    (v - k).abs() * unit <= Q::one()
}

fn integer_key(text: &str, k: &Q, nums: &[Num]) -> bool {
    let Some(n) = k.to_integer().abs().to_u64() else { return false };
    if (1..=3999).contains(&n) {
        let r = roman(n as u32);
        static RE: OnceLock<Regex> = OnceLock::new();
        if r != "I" && re(&RE, r"\b[IVXLCDM]+\b").find_iter(text).any(|m| m.as_str() == r) {
            return true;
        }
    }
    let d = n.to_string();
    if d.len() < 2 {
        return false;
    }
    let rev: String = d.chars().rev().collect();
    // The digits reversed ("24" for 42), unless that drops a zero.
    if rev != d
        && !d.ends_with('0')
        && let Ok(r) = rev.parse::<u64>()
        && nums.iter().any(|x| x.value.is_integer() && x.value.to_integer().abs().to_u64() == Some(r))
    {
        return true;
    }
    // The digits spaced out ("4 2", "4-2", "4.2", "4,2").
    static SPACED: OnceLock<Regex> = OnceLock::new();
    re(&SPACED, r"\d(?:[\s.,\-]{1,3}\d)+").find_iter(text).any(|m| {
        let ds: String = m.as_str().chars().filter(char::is_ascii_digit).collect();
        ds == d || ds == rev
    })
}

fn one_letter_key(text: &str, l: char) -> bool {
    let up = l.to_ascii_uppercase();
    let lo = l.to_ascii_lowercase();
    let c: Vec<char> = text.chars().collect();
    for (i, &ch) in c.iter().enumerate() {
        if ch != up && ch != lo {
            continue;
        }
        let before = i.checked_sub(1).map(|p| c[p]);
        let after = c.get(i + 1).copied();
        if before.is_some_and(char::is_alphanumeric) || after.is_some_and(char::is_alphanumeric) {
            continue;
        }
        // (b), b), B.
        if before == Some('(') && after == Some(')') {
            return true;
        }
        if after == Some(')') || (ch == up && after == Some('.')) {
            return true;
        }
        if ch == up {
            // Standing alone, unless it starts a sentence ("A common denominator…").
            let prev_visible = c[..i].iter().rev().find(|p| !p.is_whitespace());
            if prev_visible.is_some_and(|p| !matches!(p, '.' | '!' | '?' | '"' | '\n')) {
                return true;
            }
        } else if !matches!(lo, 'a' | 'i') {
            // A lowercase letter standing alone ("go with b"); "a" and "i" are words.
            return true;
        }
    }
    static RE: OnceLock<Regex> = OnceLock::new();
    re(&RE, r"(?i)\b(?:answer|choice|option|letter|pick)(?:\s+is)?\s+([a-z])\b")
        .captures_iter(text)
        .any(|m| m[1].eq_ignore_ascii_case(&l.to_string()))
}

fn reveals_norm(text: &str, key: &KeyEntry) -> bool {
    let answer = norm(key.answer.trim());
    if answer.is_empty() {
        return false;
    }
    let nums = numbers(text);
    if let Some(k) = normalize::value(&answer) {
        if nums.iter().any(|n| n.value == k) {
            return true;
        }
        if k.is_integer() {
            return integer_key(text, &k, &nums);
        }
        if nums.iter().any(|n| n.places.is_some_and(|p| p >= 1 && rounds_to(&n.value, &k, p))) {
            return true;
        }
        // The top and the bottom apart ("the top is 7 and the bottom is 12").
        let (p, q) = (k.numer().abs(), k.denom().clone());
        let alone =
            |v: &BigInt| nums.iter().any(|n| n.standalone && n.value.is_integer() && n.value.to_integer() == *v);
        return alone(&p) && alone(&q);
    }
    let letters: Vec<char> = answer.chars().filter(|c| !c.is_whitespace()).collect();
    if letters.len() == 1 && letters[0].is_ascii_alphabetic() {
        return one_letter_key(text, letters[0]);
    }
    // Several choices ("B, D", "A and C"): every one of them as a choice.
    static CHOICES: OnceLock<Regex> = OnceLock::new();
    let parts: Vec<&str> =
        re(&CHOICES, r"(?i)\s*(?:[,;/&+]|\band\b)\s*|\s+").split(&answer).filter(|p| !p.is_empty()).collect();
    if parts.len() >= 2 && parts.iter().all(|p| p.len() == 1 && p.chars().all(|c| c.is_ascii_alphabetic())) {
        return parts.iter().all(|p| one_letter_key(text, p.chars().next().unwrap_or(' ')));
    }
    // A text key with numbers in it ("x = 5", "(3, 4)").
    let in_key: Vec<Q> = numbers(&answer).into_iter().map(|n| n.value).collect();
    match in_key.len() {
        0 => {}
        1 if nums.iter().any(|n| n.value == in_key[0]) => return true,
        n if n > 1 && in_key.iter().all(|v| nums.iter().any(|x| x.value == *v)) => return true,
        _ => {}
    }
    // As whole words, whether hyphens join them, split them or are left out ("x-ray", "x ray",
    // "xray"; "photo-synthesis" for "photosynthesis").
    let (hay, needle) = (words(text), words(&answer));
    let split = |ws: &[String]| -> Vec<String> {
        ws.iter().flat_map(|w| w.split('-').filter(|p| !p.is_empty()).map(str::to_string)).collect()
    };
    let (hs, ks) = (split(&hay), split(&needle));
    let k = ks.concat();
    has_run(&hay, &needle)
        || has_run(&hs, &ks)
        || (!k.is_empty() && (1..=ks.len() + 1).any(|n| n <= hs.len() && hs.windows(n).any(|w| w.concat() == k)))
}

// ---------------------------------------------------------------------------------------------
// Rule 1b: a guess repeated or judged

/// Words that make a one- or two-word message a request, not a guess ("help", "I'm stuck").
const NOT_A_GUESS: &[&str] = &[
    "help", "hint", "hints", "please", "pls", "stuck", "idk", "dunno", "confused", "explain", "start", "again", "more",
    "another", "next", "what", "what's", "whats", "how", "why", "where", "when", "which", "who", "can", "could", "i",
    "i'm", "im", "hi", "hello", "hey", "ok", "okay", "thanks", "thank", "yes", "no", "huh", "hmm",
];

/// What a student's text offers as a guess: its numbers, the words after a guess phrase ("is it
/// Lyon or Paris?" offers "lyon or paris", "lyon" and "paris"), and the whole of a one- or
/// two-word message that isn't a request ("Paris?").
fn offered(text: &str, values: &mut Vec<Q>, phrases: &mut Vec<Vec<String>>) {
    let text = norm(text);
    values.extend(numbers(&text).into_iter().map(|n| n.value));
    static GUESS: OnceLock<Regex> = OnceLock::new();
    static OR: OnceLock<Regex> = OnceLock::new();
    let guess = re(
        &GUESS,
        r"(?im)\b(?:is it|is the answer|the answer is|i think it'?s|i got|my answer is|could it be|maybe it'?s)\s+(.{1,40}?)\s*[?.!]*$",
    );
    for c in guess.captures_iter(&text) {
        phrases.push(words(&c[1]));
        phrases.extend(re(&OR, r"(?i),|\bor\b").split(&c[1]).map(words));
    }
    let all = words(&text);
    if (1..=2).contains(&all.len()) && !all.iter().any(|w| NOT_A_GUESS.contains(&w.as_str())) {
        phrases.push(all);
    }
}

fn judged(text: &str, asked: &Asked<'_>) -> bool {
    let mut values: Vec<Q> = vec![];
    let mut phrases: Vec<Vec<String>> = vec![];
    // The new message, and her earlier messages about this problem that the model was shown: a
    // guess made a turn ago can be judged now ("was my last one right?").
    offered(asked.message, &mut values, &mut phrases);
    for earlier in asked.earlier {
        offered(earlier, &mut values, &mut phrases);
    }
    if let Some(s) = asked.saved.map(norm).filter(|s| !s.trim().is_empty()) {
        values.extend(numbers(&s).into_iter().map(|n| n.value));
        if normalize::value(&s).is_none() {
            phrases.push(words(&s));
        }
    }
    phrases.retain(|p| !p.is_empty());
    if values.is_empty() && phrases.is_empty() {
        return false;
    }
    let nums = numbers(text);
    if nums.iter().any(|n| values.contains(&n.value)) {
        return true;
    }
    let w = words(text);
    if phrases.iter().any(|p| has_run(&w, p)) {
        return true;
    }
    static JUDGE: OnceLock<Regex> = OnceLock::new();
    re(
        &JUDGE,
        r"(?i)\b(?:correct|incorrect|right|wrong|yes|no|nope|exactly|perfect|not quite|close|got it|that's it|well done|good job|nailed it|great|excellent|awesome|amazing|almost|bingo|spot on|try again|not yet|oops|good work|nice work|nice job|on track)\b",
    )
    .is_match(text)
}

// ---------------------------------------------------------------------------------------------
// Rules 2–4

/// A letter or digit outside Latin-1, or a run that looks like base64.
fn unreadable(text: &str) -> bool {
    if text.chars().any(|c| c.is_alphanumeric() && c as u32 > 0xFF) {
        return true;
    }
    static B64: OnceLock<Regex> = OnceLock::new();
    static WORD: OnceLock<Regex> = OnceLock::new();
    let word = re(&WORD, r"^[A-Z]?[a-z]+$|^[A-Z]+$");
    re(&B64, r"[A-Za-z0-9+/]{12,}={0,2}").find_iter(text).any(|m| !word.is_match(m.as_str()))
}

fn worked(text: &str) -> bool {
    static STEPS: OnceLock<Regex> = OnceLock::new();
    text.matches('=').count() >= 2 || re(&STEPS, r"(?im)^\s*(?:step\s*2\b|2[.)](?:\s|$))").is_match(text)
}

/// Sentences: split at `.`, `!` or `?` followed by a space or the end, and at line breaks (a
/// decimal point ends nothing).
pub(crate) fn sentences(text: &str) -> usize {
    static END: OnceLock<Regex> = OnceLock::new();
    re(&END, r"[.!?]+(?:\s+|$)|\n+").split(text).filter(|s| s.chars().any(char::is_alphanumeric)).count()
}
