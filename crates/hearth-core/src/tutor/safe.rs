//! Hearth's own words for a helper turn (ADR-150): the safe hints shown in place of a blocked
//! reply, and the line shown when no model could answer. None holds a digit, a number word or a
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
