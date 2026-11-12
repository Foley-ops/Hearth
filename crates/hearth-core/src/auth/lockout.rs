//! Student PIN lockout: 5 failures lock that student for 5 minutes.

use std::collections::HashMap;
use std::sync::Mutex;

use chrono::Duration;

use crate::time::UtcTime;
use crate::{CoreError, CoreResult};

pub const MAX_FAILURES: usize = 5;

pub fn lock_duration() -> Duration {
    Duration::minutes(5)
}

#[derive(Debug, Default)]
pub struct PinLockout {
    failures: Mutex<HashMap<String, Vec<UtcTime>>>,
}

impl PinLockout {
    pub fn new() -> Self {
        Self::default()
    }

    fn recent(list: &mut Vec<UtcTime>, now: UtcTime) {
        list.retain(|t| now - *t < lock_duration());
    }

    /// `Forbidden` while the student is locked out.
    pub fn check(&self, student_id: &str, now: UtcTime) -> CoreResult<()> {
        let mut map = self.failures.lock().expect("lockout mutex");
        if let Some(list) = map.get_mut(student_id) {
            Self::recent(list, now);
            if list.len() >= MAX_FAILURES {
                return Err(CoreError::forbidden("Too many tries. Ask a grown-up, or wait 5 minutes."));
            }
        }
        Ok(())
    }

    pub fn record_failure(&self, student_id: &str, now: UtcTime) {
        let mut map = self.failures.lock().expect("lockout mutex");
        let list = map.entry(student_id.to_string()).or_default();
        Self::recent(list, now);
        list.push(now);
    }

    pub fn reset(&self, student_id: &str) {
        self.failures.lock().expect("lockout mutex").remove(student_id);
    }

    /// Check the lock, then apply the result of a PIN comparison.
    pub fn attempt(&self, student_id: &str, pin_ok: bool, now: UtcTime) -> CoreResult<()> {
        self.check(student_id, now)?;
        if pin_ok {
            self.reset(student_id);
            Ok(())
        } else {
            self.record_failure(student_id, now);
            Err(CoreError::forbidden("That PIN didn't match. Try again."))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::parse_iso;

    #[test]
    fn sixth_attempt_locked_even_with_right_pin() {
        let l = PinLockout::new();
        let t0 = parse_iso("2026-11-12T12:00:00Z").unwrap();
        for i in 0..5 {
            assert!(l.attempt("june", false, t0 + Duration::seconds(i)).is_err());
        }
        let r = l.attempt("june", true, t0 + Duration::seconds(10));
        assert!(matches!(r, Err(CoreError::Forbidden(m)) if m.contains("Too many")));
        // Other students are unaffected.
        assert!(l.attempt("eli", true, t0).is_ok());
        // After five minutes the lock lifts.
        assert!(l.attempt("june", true, t0 + Duration::minutes(6)).is_ok());
    }
}
