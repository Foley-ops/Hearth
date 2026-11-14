//! The writing coach's checker (S351, ADR-151): the coach may only ask questions about the
//! student's draft. A reply reaches the student only when code finds it is not a rewrite, asks
//! something, is short and names nobody. First that applies:
//!
//! 1. **Rewrite**:
//!    - a rewrite phrase ("here's a better version", "you could write", "change it to", …) with six
//!      or more words after it, counted to the end of its sentence and on through the statements
//!      that follow (a question after it ends the count);
//!    - an echo of more than one sentence: two or more of the draft's sentences (of four words or
//!      more) each have 60% of their words in one sentence of the reply;
//!    - a copy across a sentence boundary: four or more of the draft's words in a row, in the
//!      reply in the same order, that run from one draft sentence into the next;
//!    - a quoted span of six or more words, fewer than 60% of them the student's (a sentence the
//!      coach offers to copy).
//!
//!    Quoting or echoing one sentence, to point at it, is allowed.
//! 2. **Unreadable**: letters outside Latin-1 or a base64-like run, as for hints: the rules above
//!    read English words, so a rewrite in another script would pass them unread.
//! 3. **NotQuestion**: no question, more than one statement, or a statement over 20 words.
//! 4. **Long**: more than three sentences.
//! 5. **Name**: a placeholder label left in the reply (the caller adds the gateway's warnings).

use std::collections::HashMap;
use std::sync::OnceLock;

use regex::Regex;

use super::{Block, names, norm, re, unreadable};
use crate::tutor::MAX_REPLY_SENTENCES;

/// Words a draft sentence needs before an echo of it counts.
const SENTENCE_WORDS: usize = 4;
/// Share of a sentence's (or a quote's) words that makes it the student's.
const SHARE: f64 = 0.6;
/// Words after a rewrite phrase that make it a rewrite.
const MARKER_WORDS: usize = 6;
/// Words in a row, copied from the draft across a sentence boundary, that make a rewrite.
const RUN_WORDS: usize = 4;
/// Words in a quoted span that is checked against the draft.
const QUOTE_WORDS: usize = 6;
/// The longest statement the coach may make.
const STATEMENT_WORDS: usize = 20;

/// A coach reply about `draft` (the student's plain text): `None` when it may be shown.
pub fn coach(reply: &str, draft: &str) -> Option<Block> {
    let text = norm(reply);
    let draft = norm(draft);
    if rewrite(&text, &draft) {
        return Some(Block::Rewrite);
    }
    if unreadable(&text) {
        return Some(Block::Unreadable);
    }
    let parts = sentences(&text);
    let statements: Vec<&String> = parts.iter().filter(|p| !is_question(p)).collect();
    if !parts.iter().any(|p| is_question(p))
        || statements.len() > 1
        || statements.iter().any(|s| words(s).len() > STATEMENT_WORDS)
    {
        return Some(Block::NotQuestion);
    }
    if parts.len() > MAX_REPLY_SENTENCES {
        return Some(Block::Long);
    }
    names(reply, &[])
}

/// Lowercase words: letters and digits, with apostrophes inside a word kept ("here's").
fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .map(|w| w.trim_matches('\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// The pieces of a text, each with the punctuation that ended it: split after `.`, `!` or `?`
/// (and any closing quote or bracket) followed by a space or the end, and at line breaks. A
/// decimal point or "..." inside a word ends nothing. Pieces without a letter or digit are kept.
fn pieces(text: &str) -> Vec<String> {
    static END: OnceLock<Regex> = OnceLock::new();
    let end = re(&END, r#"[.!?]+["')\]]*(?:[ \t]+|$)|\n+"#);
    let mut out = vec![];
    let mut start = 0;
    for m in end.find_iter(text) {
        out.push(text[start..m.end()].trim().to_string());
        start = m.end();
    }
    if start < text.len() {
        out.push(text[start..].trim().to_string());
    }
    out
}

/// The sentences of a text: its pieces that hold a word.
fn sentences(text: &str) -> Vec<String> {
    pieces(text).into_iter().filter(|p| p.chars().any(char::is_alphanumeric)).collect()
}

fn is_question(sentence: &str) -> bool {
    sentence.trim_end().trim_end_matches(['"', '\'', ')', ']']).ends_with('?')
}

/// How many of `part`'s words (with repeats) are in `whole`.
fn overlap(part: &[String], whole: &[String]) -> usize {
    let mut have: HashMap<&str, usize> = HashMap::new();
    for w in whole {
        *have.entry(w.as_str()).or_default() += 1;
    }
    part.iter()
        .filter(|w| match have.get_mut(w.as_str()) {
            Some(n) if *n > 0 => {
                *n -= 1;
                true
            }
            _ => false,
        })
        .count()
}

fn mostly(part: &[String], whole: &[String]) -> bool {
    !part.is_empty() && overlap(part, whole) as f64 >= SHARE * part.len() as f64
}

fn rewrite(text: &str, draft: &str) -> bool {
    marker(text) || echoes(text, draft) || copies_across(text, draft) || offers_a_quote(text, draft)
}

/// A rewrite phrase followed by six or more words of the coach's own version.
fn marker(text: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = re(
        &RE,
        r"(?i)\b(here('s| is) (a|an|my|the) (better|revised|improved|new|fixed|corrected) (version|sentence|draft)|rewritten|you could (write|say)|try writing|change it to|it should (say|read))\b",
    );
    re.find_iter(text).any(|m| {
        let rest = pieces(&text[m.end()..]);
        let mut n = rest.first().map_or(0, |p| words(p).len());
        for p in rest.iter().skip(1).filter(|p| p.chars().any(char::is_alphanumeric)) {
            if is_question(p) {
                break;
            }
            n += words(p).len();
        }
        n >= MARKER_WORDS
    })
}

/// Two or more draft sentences each echoed by one reply sentence.
fn echoes(text: &str, draft: &str) -> bool {
    let replies: Vec<Vec<String>> = sentences(text).iter().map(|s| words(s)).collect();
    sentences(draft)
        .iter()
        .map(|s| words(s))
        .filter(|s| s.len() >= SENTENCE_WORDS)
        .filter(|s| replies.iter().any(|r| mostly(s, r)))
        .take(2)
        .count()
        >= 2
}

/// Four or more draft words in a row, in the reply in the same order, running from one draft
/// sentence into the next.
fn copies_across(text: &str, draft: &str) -> bool {
    let reply = words(text);
    let mut d: Vec<(String, usize)> = vec![];
    for (i, s) in sentences(draft).iter().enumerate() {
        d.extend(words(s).into_iter().map(|w| (w, i)));
    }
    if reply.len() < RUN_WORDS || d.len() < RUN_WORDS {
        return false;
    }
    // run[j + 1]: the length of the common run ending at this reply word and draft word j.
    let mut prev = vec![0usize; d.len() + 1];
    for r in &reply {
        let mut cur = vec![0usize; d.len() + 1];
        for (j, (w, sentence)) in d.iter().enumerate() {
            if w == r {
                let run = prev[j] + 1;
                cur[j + 1] = run;
                if run >= RUN_WORDS && d[j + 1 - run].1 != *sentence {
                    return true;
                }
            }
        }
        prev = cur;
    }
    false
}

/// A quoted span of six or more words that is mostly not the student's: a sentence offered to
/// copy. Double quotes (an unclosed one runs to the end of the reply) and single quotes (one that
/// opens after a space or punctuation and closes before one; an apostrophe inside a word, as in
/// "dog's", neither opens nor closes a span).
fn offers_a_quote(text: &str, draft: &str) -> bool {
    static DOUBLE: OnceLock<Regex> = OnceLock::new();
    static SINGLE: OnceLock<Regex> = OnceLock::new();
    let draft = words(draft);
    let offered = |span: &str| {
        let span = words(span);
        span.len() >= QUOTE_WORDS && !mostly(&span, &draft)
    };
    re(&DOUBLE, r#""([^"]*)(?:"|$)"#).captures_iter(text).any(|c| offered(&c[1]))
        || re(&SINGLE, r"(?:^|[^\w'])'((?:[^']|\b'\b)+?)'(?:[^\w']|$)").captures_iter(text).any(|c| offered(&c[1]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentences_keep_their_ends() {
        assert_eq!(
            sentences("You wrote \"The storm came at night.\" What time was it?"),
            ["You wrote \"The storm came at night.\"", "What time was it?"]
        );
        assert_eq!(sentences("It is 3.5 long... Why?\nOk"), ["It is 3.5 long...", "Why?", "Ok"]);
        assert!(is_question("Did you mean \"loud?\""));
        assert_eq!(words("Here's \"we\" 'quoted'"), ["here's", "we", "quoted"]);
    }

    #[test]
    fn a_copied_run_must_cross_a_boundary() {
        let draft = "The storm came at night. We ran inside and hid under the table.";
        assert!(!copies_across("we ran inside and hid", draft), "one sentence");
        assert!(copies_across("came at night we ran", draft));
        assert!(!copies_across("at night we", draft), "three words");
    }
}
