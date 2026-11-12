//! Self-check grading mode (filled in by the self-check flow).

use super::Detail;
use crate::CoreResult;
use crate::auth::Actor;
use crate::db::Pool;

/// Handle the first turn-in of a self-check assignment. Returns true when it was handled.
pub async fn first_pass(_pool: &Pool, _actor: &Actor, _d: &Detail) -> CoreResult<bool> {
    Ok(false)
}
