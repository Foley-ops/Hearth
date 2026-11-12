//! Kiosk mode: a separate window locked to one student's portal. Leaving needs a guardian password.
//!
//! The lock itself is a small state machine with no Tauri types, so it is tested directly.

use std::time::{Duration, Instant};

/// Wrong passwords allowed before a cooldown.
pub const MAX_FAILURES: u32 = 5;
pub const COOLDOWN: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Showing the student's portal. Closing is refused.
    Locked,
    /// Someone asked to leave; the password prompt is showing.
    Unlocking,
    /// A guardian password was accepted; the window may close.
    Released,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloseDecision {
    /// Keep the window open and show the guardian-password prompt.
    Prevent,
    Allow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeaveError {
    /// Not unlocking (no prompt is showing) or already released.
    NotAsked,
    WrongPassword {
        remaining: u32,
    },
    CoolingDown {
        seconds: u64,
    },
}

#[derive(Debug, Clone)]
pub struct KioskLock {
    pub student_id: String,
    phase: Phase,
    failures: u32,
    cooldown_until: Option<Instant>,
}

/// Commands a locked window may never run: nothing that changes who is signed in.
const BLOCKED: [&str; 5] = ["auth.logout", "auth.login", "auth.loginStudentPin", "auth.setupGuardian", "server."];

impl KioskLock {
    pub fn new(student_id: impl Into<String>) -> Self {
        Self { student_id: student_id.into(), phase: Phase::Locked, failures: 0, cooldown_until: None }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// The window's close button (or Alt+F4) was pressed.
    pub fn request_close(&mut self) -> CloseDecision {
        match self.phase {
            Phase::Released => CloseDecision::Allow,
            _ => {
                self.phase = Phase::Unlocking;
                CloseDecision::Prevent
            }
        }
    }

    /// The prompt was dismissed: back to the portal.
    pub fn cancel(&mut self) {
        if self.phase == Phase::Unlocking {
            self.phase = Phase::Locked;
        }
    }

    /// A password was checked against the household's guardians.
    pub fn submit(&mut self, password_ok: bool, now: Instant) -> Result<(), LeaveError> {
        if self.phase != Phase::Unlocking {
            return Err(LeaveError::NotAsked);
        }
        if let Some(until) = self.cooldown_until {
            if now < until {
                return Err(LeaveError::CoolingDown { seconds: (until - now).as_secs().max(1) });
            }
            self.cooldown_until = None;
            self.failures = 0;
        }
        if password_ok {
            self.phase = Phase::Released;
            self.failures = 0;
            return Ok(());
        }
        self.failures += 1;
        if self.failures >= MAX_FAILURES {
            self.cooldown_until = Some(now + COOLDOWN);
            return Err(LeaveError::CoolingDown { seconds: COOLDOWN.as_secs() });
        }
        Err(LeaveError::WrongPassword { remaining: MAX_FAILURES - self.failures })
    }

    /// Only the student portal (and the app's own assets) may load in a locked window.
    pub fn allows_path(&self, path: &str) -> bool {
        self.phase == Phase::Released
            || path == "/"
            || path == "/index.html"
            || path.starts_with("/student")
            || path.starts_with("/assets/")
    }

    pub fn allows_command(&self, command: &str) -> bool {
        self.phase == Phase::Released
            || !BLOCKED.iter().any(|b| command == *b || (b.ends_with('.') && command.starts_with(b)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_is_refused_until_a_guardian_password_is_given() {
        let mut k = KioskLock::new("eli");
        assert_eq!(k.phase(), Phase::Locked);
        assert_eq!(k.submit(true, Instant::now()), Err(LeaveError::NotAsked));
        assert_eq!(k.request_close(), CloseDecision::Prevent);
        assert_eq!(k.phase(), Phase::Unlocking);
        k.cancel();
        assert_eq!(k.phase(), Phase::Locked);
        assert_eq!(k.request_close(), CloseDecision::Prevent);
        assert_eq!(k.submit(false, Instant::now()), Err(LeaveError::WrongPassword { remaining: 4 }));
        assert_eq!(k.phase(), Phase::Unlocking);
        assert_eq!(k.submit(true, Instant::now()), Ok(()));
        assert_eq!(k.phase(), Phase::Released);
        assert_eq!(k.request_close(), CloseDecision::Allow);
    }

    #[test]
    fn repeated_wrong_passwords_cool_down() {
        let mut k = KioskLock::new("eli");
        k.request_close();
        let t0 = Instant::now();
        for left in (1..MAX_FAILURES).rev() {
            assert_eq!(k.submit(false, t0), Err(LeaveError::WrongPassword { remaining: left }));
        }
        assert_eq!(k.submit(false, t0), Err(LeaveError::CoolingDown { seconds: 30 }));
        // Even the right password waits out the cooldown.
        assert!(matches!(k.submit(true, t0 + Duration::from_secs(10)), Err(LeaveError::CoolingDown { .. })));
        assert_eq!(k.phase(), Phase::Unlocking);
        assert_eq!(k.submit(true, t0 + COOLDOWN + Duration::from_secs(1)), Ok(()));
    }

    #[test]
    fn locked_window_stays_in_the_student_portal() {
        let mut k = KioskLock::new("eli");
        assert!(k.allows_path("/student/today"));
        assert!(k.allows_path("/student/work/a1"));
        assert!(!k.allows_path("/gradebook"));
        assert!(!k.allows_path("/settings/students"));
        assert!(!k.allows_path("/login"));
        assert!(k.allows_command("assignment.list"));
        assert!(!k.allows_command("auth.logout"));
        assert!(!k.allows_command("auth.loginStudentPin"));
        assert!(!k.allows_command("server.enableHousehold"));
        k.request_close();
        k.submit(true, Instant::now()).unwrap();
        assert!(k.allows_path("/gradebook"));
    }
}
