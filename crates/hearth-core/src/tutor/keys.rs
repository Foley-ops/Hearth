//! The key screen for every student-visible model text that isn't a hint (ADR-152): word help's
//! meaning and example, each practice-quiz question's text, choices, answer and why, and each
//! writing-coach reply (ADR-151). With `context.rs`, the only place in the tutor that reads the
//! answer key.
//!
//! - [`open_keys`] holds the guardian's keys for the problems of the student's open work (to do, in
//!   progress, turned in and returned): a turned-in assignment can still come back for fixes, so its
//!   key must not leak either. They stay in memory: [`OpenKeys`] is never serialized and never goes
//!   into a prompt.
//! - [`reveals_any`] is the hint checker's rule 1 ([`check::reveals`]) against each key, with no
//!   message to judge. A hit costs the student a safe line or a dropped question; a miss would cost
//!   an answer, so the screen errs that way (a key of "3" drops every quiz answer of 3).
//!
//! Hint replies are not screened against every open key: the hint tutor checks its one problem's
//! key (ADR-150). Coach replies are screened here after the call, in code; the coach's prompt never
//! gets a key (D2, ADR-149).

use std::collections::BTreeSet;

use super::check;
use crate::CoreResult;
use crate::answers::keys::{self, KeyEntry};
use crate::db::Pool;

/// Assignment statuses whose keys are screened.
pub const OPEN_STATUSES: &[&str] = &["todo", "in_progress", "submitted", "returned"];

/// The keys of a student's open problems. Deliberately not `Serialize`: it never leaves the server.
#[derive(Debug, Clone, Default)]
pub struct OpenKeys(Vec<KeyEntry>);

impl OpenKeys {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The book's problem numbers of the keyed problems ("4.3.2"), for the quiz's "never use the
    /// book's numbering" check.
    pub fn labels(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|k| k.problem_label.as_str())
    }
}

/// The guardian's keys for every problem of the student's open assignments, found through the
/// assignment's part of a book (`structure_node → textbook`), one lookup per problem label.
pub async fn open_keys(pool: &Pool, student_id: &str) -> CoreResult<OpenKeys> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT a.status, n.textbook_id, i.label FROM assignment a
           JOIN assignment_item i ON i.assignment_id = a.id
           JOIN structure_node n ON n.id = a.structure_node_id
         WHERE a.student_id=? ORDER BY a.id, i.position",
    )
    .bind(student_id)
    .fetch_all(pool)
    .await?;
    let mut seen = BTreeSet::new();
    let mut out = vec![];
    for (status, textbook, label) in rows {
        if !OPEN_STATUSES.contains(&status.as_str()) || !seen.insert((textbook.clone(), label.clone())) {
            continue;
        }
        if let Some(k) = keys::lookup(pool, &textbook, &label).await?
            && !k.answer.trim().is_empty()
        {
            out.push(k);
        }
    }
    Ok(OpenKeys(out))
}

/// Does `text` hold any of the keys in a form the hint checker's rule 1 reads (by value,
/// fractions, decimals, percents, number words, as whole words for a text key, …)?
pub fn reveals_any(text: &str, keys: &OpenKeys) -> bool {
    !text.trim().is_empty() && keys.0.iter().any(|k| check::reveals(text, k))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(list: &[&str]) -> OpenKeys {
        OpenKeys(
            list.iter()
                .enumerate()
                .map(|(i, a)| KeyEntry {
                    problem_label: format!("4.3.{}", i + 1),
                    answer: a.to_string(),
                    require_lowest_terms: false,
                })
                .collect(),
        )
    }

    #[test]
    fn reveals_any_key_in_any_form() {
        let k = keys(&["3/4", "47"]);
        for leak in ["It is 3/4.", "three quarters of it", "0.75 of the cake", "75%", "about 47 apples", "forty-seven"]
        {
            assert!(reveals_any(leak, &k), "{leak}");
        }
        for fine in ["A part of a whole, like one slice of a pizza.", "I ate a fraction of the cake.", ""] {
            assert!(!reveals_any(fine, &k), "{fine}");
        }
        assert!(!reveals_any("It is 3/4.", &OpenKeys::default()), "no keys, nothing to screen");
        assert_eq!(k.labels().collect::<Vec<_>>(), ["4.3.1", "4.3.2"]);
    }
}
