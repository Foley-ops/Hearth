//! today.* commands.

use hearth_core::CoreResult;
use serde_json::Value;

use crate::registry::{Ctx, MinRole, Registry, ok};

async fn summary(ctx: Ctx, _: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(hearth_core::today::summary(ctx.pool(), &actor, chrono::Utc::now()).await?)
}

pub fn register(r: &mut Registry) {
    r.add("today.summary", MinRole::Adult, summary);
}
