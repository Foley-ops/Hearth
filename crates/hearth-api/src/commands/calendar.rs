//! calendar.* commands: read-only ICS feed URLs (v0.1).

use hearth_core::CoreResult;
use hearth_core::calendar::ics::{self, Scope};
use serde_json::{Value, json};

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

fn feed(token: String) -> Value {
    json!({ "path": format!("/ics/{token}.ics"), "token": token })
}

async fn ics_url(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(feed(ics::ensure_token(ctx.pool(), &actor, &parse::<Scope>(v)?).await?))
}

async fn rotate(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(feed(ics::rotate(ctx.pool(), &actor, &parse::<Scope>(v)?).await?))
}

pub fn register(r: &mut Registry) {
    r.add("calendar.icsUrl", MinRole::Guardian, ics_url);
    r.add("calendar.rotateIcsToken", MinRole::Guardian, rotate);
}
