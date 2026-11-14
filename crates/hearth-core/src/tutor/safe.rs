//! Hearth's own words for a helper turn (ADR-150, ADR-151): the safe hints and the coach's safe
//! questions shown in place of a blocked reply, and the line shown when no model could answer. None holds a digit, a number word or a
//! lone capital letter, and the hint chosen is always one the checker passes for that problem's
//! key, so a replacement can never give the answer away.

use super::check;
use crate::answers::keys::KeyEntry;

/// Hints in place of a blocked reply, taken in turn by the hint's number.
pub const HINTS: [&str; 6] = [
    "Let's slow down. What is the problem asking you to find?",
    "Write down what you know and what you need. Which step comes first?",
    "Look back at the worked example in this section. What did they do first?",
    "Try a smaller or simpler version of the problem. What happens there?",
    "Check your work step by step. Where could something have changed?",
    "Draw a picture or a table of what the problem tells you. What do you notice?",
];

/// When every hint would name the key (a text key that is an everyday word).
pub const FALLBACK: &str = "Try your best answer, then ask your parent.";

/// The last resort, if even the fallback names the key.
pub const LAST: &str = "Keep going, and ask your parent if you're stuck.";

/// The helper turn when the gateway refused or no model answered. The student never sees why;
/// the guardian sees it in the AI log.
pub const UNAVAILABLE: &str = "The helper can't answer right now. Try again in a bit, or ask your parent.";

/// The safe hint for hint number `n` (from 1): the first of [`HINTS`], starting at `n`'s, that the
/// checker passes for `key`; else [`FALLBACK`], else [`LAST`].
pub fn hint(n: i64, key: &KeyEntry) -> &'static str {
    let start = (n.max(1) as usize - 1) % HINTS.len();
    let passes = |t: &str| check::hint(t, key, &check::Asked::default()).is_none();
    (0..HINTS.len())
        .map(|i| HINTS[(start + i) % HINTS.len()])
        .chain([FALLBACK, LAST])
        .find(|t| passes(t))
        .unwrap_or(LAST)
}

/// The writing coach's questions in place of a blocked reply (S351), taken in turn by the ask's
/// number. Each asks one thing about the student's own writing and writes none of it.
pub const QUESTIONS: [&str; 6] = [
    "What is the most important thing you want your reader to know?",
    "Which part of your writing could use more detail, and what would you add?",
    "Read your draft out loud. Which part sounds the way you want it to?",
    "What happens first, next and last, and is that order clear to a reader?",
    "Which words could you change to help your reader picture it?",
    "How does your ending connect back to your beginning?",
];

/// When every question would echo the draft back (a draft made of these very words).
pub const QUESTION_FALLBACK: &str = "What would you like to work on next?";

/// The coach's safe question for ask number `n` (from 1): the first of [`QUESTIONS`], starting at
/// `n`'s, that the coach's checker passes for this draft; else [`QUESTION_FALLBACK`].
pub fn question(n: i64, draft: &str) -> &'static str {
    let start = (n.max(1) as usize - 1) % QUESTIONS.len();
    (0..QUESTIONS.len())
        .map(|i| QUESTIONS[(start + i) % QUESTIONS.len()])
        .find(|q| check::coach(q, draft).is_none())
        .unwrap_or(QUESTION_FALLBACK)
}
