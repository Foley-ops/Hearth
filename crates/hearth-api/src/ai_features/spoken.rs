//! Times as people say them (voice logging, S348): the model only copies the words said about how
//! long something took; code turns them into minutes and checks they were really said, so a model
//! never produces a number that is logged (non-negotiable 15, ADR-148).
//!
//! ```
//! use hearth_api::ai_features::spoken::{minutes, said_in};
//! assert_eq!(minutes("thirty minutes"), Some(30));
//! assert_eq!(minutes("an hour and a half"), Some(90));
//! assert_eq!(minutes("a couple of hours"), None); // vague: the guardian adds it by hand
//! assert!(said_in("Thirty minutes", "We did thirty minutes of fractions."));
//! assert!(!said_in("forty minutes", "We did thirty minutes of fractions."));
//! ```

/// The longest activity a voice log may log: 8 hours.
pub const MAX_MINUTES: i64 = 480;

/// Lower case, hyphens and other punctuation as spaces (a decimal point between digits is kept),
/// digits split from letters ("45min" → "45 min"), whitespace collapsed.
fn words(s: &str) -> Vec<String> {
    let chars: Vec<char> = s.to_lowercase().chars().collect();
    let mut out = String::new();
    for (i, c) in chars.iter().enumerate() {
        let digit_around = |j: Option<usize>| j.and_then(|j| chars.get(j)).is_some_and(|c| c.is_ascii_digit());
        if c.is_alphanumeric() {
            if let Some(prev) = out.chars().last()
                && prev != ' '
                && (prev.is_ascii_digit() != c.is_ascii_digit())
                && prev != '.'
            {
                out.push(' ');
            }
            out.push(*c);
        } else if *c == '.' && digit_around(i.checked_sub(1)) && digit_around(Some(i + 1)) {
            out.push('.');
        } else {
            out.push(' ');
        }
    }
    out.split_whitespace().map(String::from).collect()
}

fn small_number(w: &str) -> Option<f64> {
    const ONES: [&str; 20] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    ONES.iter().position(|x| *x == w).map(|n| n as f64)
}

fn tens(w: &str) -> Option<f64> {
    const TENS: [&str; 8] = ["twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
    TENS.iter().position(|x| *x == w).map(|n| (n as f64 + 2.0) * 10.0)
}

fn is_hours(w: &str) -> bool {
    matches!(w, "hour" | "hours" | "hr" | "hrs" | "h")
}

fn is_minutes(w: &str) -> bool {
    matches!(w, "minute" | "minutes" | "min" | "mins" | "m")
}

/// Words that make an amount vague: Hearth never guesses what "a couple of hours" was.
fn is_vague(w: &str) -> bool {
    matches!(w, "couple" | "few" | "several" | "some" | "while" | "bit" | "bunch" | "lots" | "many")
}

/// A quantity starting at `w[i]`: digits ("1.5"), number words ("twenty five"), "a"/"an" (one),
/// "half", "a half", "quarter", "a quarter". Returns it and where it ends.
fn quantity(w: &[String], i: usize) -> Option<(f64, usize)> {
    let at = |j: usize| w.get(j).map(String::as_str);
    match at(i)? {
        "half" => Some((0.5, i + 1)),
        "quarter" => Some((0.25, i + 1)),
        "a" | "an" if at(i + 1) == Some("half") => Some((0.5, i + 2)),
        "a" | "an" if at(i + 1) == Some("quarter") => Some((0.25, i + 2)),
        "a" | "an" => Some((1.0, i + 1)),
        d if d.chars().next().is_some_and(|c| c.is_ascii_digit()) => d.parse::<f64>().ok().map(|n| (n, i + 1)),
        t => {
            if let Some(n) = tens(t) {
                match at(i + 1).and_then(small_number).filter(|u| (1.0..10.0).contains(u)) {
                    Some(u) => Some((n + u, i + 2)),
                    None => Some((n, i + 1)),
                }
            } else {
                small_number(t).map(|n| (n, i + 1))
            }
        }
    }
}

/// How many minutes a phrase says ("30 minutes", "thirty minutes", "half an hour", "an hour",
/// "an hour and a half", "1.5 hours", "2 hrs", "45 min", "twenty-five minutes", "one and a half
/// hours", "an hour and fifteen minutes", "three quarters of an hour"), 1 to 480. A vague amount
/// ("a couple of hours"), a number with no unit, or anything longer than 8 hours is `None`.
pub fn minutes(phrase: &str) -> Option<i64> {
    let w = words(phrase);
    if w.iter().any(|x| is_vague(x)) {
        return None;
    }
    let at = |j: usize| w.get(j).map(String::as_str);
    let mut total = 0.0;
    let mut found = false;
    let mut i = 0;
    while i < w.len() {
        let Some((mut q, mut j)) = quantity(&w, i) else {
            // "about", "and", "for": words around an amount.
            i += 1;
            continue;
        };
        // "one and a half hours"
        if at(j) == Some("and") && at(j + 1) == Some("a") && at(j + 2) == Some("half") {
            q += 0.5;
            j += 3;
        }
        // "three quarters of an hour"
        if matches!(at(j), Some("quarter" | "quarters")) {
            q *= 0.25;
            j += 1;
        }
        // "half an hour", "a quarter of an hour"
        while matches!(at(j), Some("of" | "an" | "a")) {
            j += 1;
        }
        match at(j) {
            Some(u) if is_hours(u) => {
                total += q * 60.0;
                found = true;
                j += 1;
                // "an hour and a half", "an hour and a quarter"
                if at(j) == Some("and") && matches!(at(j + 1), Some("a" | "an")) {
                    match at(j + 2) {
                        Some("half") => {
                            total += 30.0;
                            j += 3;
                        }
                        Some("quarter") => {
                            total += 15.0;
                            j += 3;
                        }
                        _ => {}
                    }
                }
            }
            Some(u) if is_minutes(u) => {
                total += q;
                found = true;
                j += 1;
            }
            // A number with no unit says nothing about time.
            _ => {}
        }
        i = j.max(i + 1);
    }
    let m = total.round() as i64;
    (found && (1..=MAX_MINUTES).contains(&m)).then_some(m)
}

/// Whether `phrase` appears in what was said, as whole words (case, punctuation, hyphens and
/// whitespace ignored). A phrase the model copied that isn't there counts as not said.
pub fn said_in(phrase: &str, transcript: &str) -> bool {
    let p = words(phrase).join(" ");
    if p.is_empty() {
        return false;
    }
    format!(" {} ", words(transcript).join(" ")).contains(&format!(" {p} "))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// V3's table: digits, words, hyphens, halves and quarters, "an hour and a half", decimals;
    /// vague amounts, bare numbers and more than 8 hours are None.
    #[test]
    fn minutes_from_what_was_said() {
        let cases: &[(&str, Option<i64>)] = &[
            ("30 minutes", Some(30)),
            ("thirty minutes", Some(30)),
            ("Thirty minutes.", Some(30)),
            ("twenty-five minutes", Some(25)),
            ("twenty five mins", Some(25)),
            ("45 min", Some(45)),
            ("45min", Some(45)),
            ("half an hour", Some(30)),
            ("a half hour", Some(30)),
            ("a quarter of an hour", Some(15)),
            ("three quarters of an hour", Some(45)),
            ("an hour", Some(60)),
            ("one hour", Some(60)),
            ("an hour and a half", Some(90)),
            ("one and a half hours", Some(90)),
            ("1.5 hours", Some(90)),
            ("2 hrs", Some(120)),
            ("2h", Some(120)),
            ("an hour and fifteen minutes", Some(75)),
            ("1 hour 30 minutes", Some(90)),
            ("about forty minutes", Some(40)),
            ("eight hours", Some(480)),
            ("a couple of hours", None),
            ("a few minutes", None),
            ("a while", None),
            ("ten hours", None),
            ("30", None),
            ("thirty", None),
            ("zero minutes", None),
            ("", None),
            ("forever", None),
        ];
        for (phrase, want) in cases {
            assert_eq!(minutes(phrase), *want, "{phrase:?}");
        }
    }

    #[test]
    fn said_in_matches_whole_words_only() {
        let t = "We did thirty minutes of fractions and an hour nature walk with June.";
        assert!(said_in("thirty minutes", t));
        assert!(said_in("Thirty  Minutes", t));
        assert!(said_in("an hour", t));
        assert!(!said_in("forty minutes", t));
        assert!(!said_in("hour nat", t), "whole words only");
        assert!(!said_in("", t));
        assert!(said_in("twenty five", "It took twenty-five minutes"));
    }
}
