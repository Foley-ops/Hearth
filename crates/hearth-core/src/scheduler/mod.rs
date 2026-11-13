//! Scheduler: blocks, recurrence, exceptions, conflicts, shift-forward, rhythms, totals.

pub mod blocks;
pub mod conflicts;
pub mod expand;
pub mod ops;
pub mod rhythms;
pub mod shift;
pub mod totals;
pub mod tray;

/// The fixture week, for this crate's tests and (feature `testkit`) other crates' tests.
#[cfg(any(test, feature = "testkit"))]
pub mod testkit;
