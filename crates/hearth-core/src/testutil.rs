//! Test helpers shared by core unit tests.

use crate::auth::{Actor, Role};
use crate::db::Pool;
use crate::household::{self, Household};

/// A household in US-TX / America/Chicago plus a guardian actor for it.
pub async fn guardian(pool: &Pool) -> (Household, Actor) {
    let h = household::create(pool, "Demo Homeschool", "US-TX", "America/Chicago").await.unwrap();
    let a =
        Actor { user_id: "guardian-test".into(), role: Role::Guardian, household_id: h.id.clone(), student_id: None };
    (h, a)
}
