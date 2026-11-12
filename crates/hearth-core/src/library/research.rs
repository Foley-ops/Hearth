//! Research pack (S203).

use crate::CoreResult;
use crate::db::Pool;

pub async fn ensure_builtin(_pool: &Pool) -> CoreResult<()> {
    Ok(())
}
