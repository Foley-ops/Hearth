//! privacy.* commands: consent records and deleting the household.

use hearth_core::CoreResult;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::commands::auth::LOGOUT_KEY;
use crate::registry::{Ctx, MinRole, Registry, ok, parse};

async fn consents(ctx: Ctx, _: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(hearth_core::privacy::consents(ctx.pool(), &actor).await?)
}

#[derive(Deserialize)]
struct DeleteReq {
    /// The household's name, typed by the guardian.
    confirm: String,
}

/// Delete the whole household (every row and file) and sign out.
async fn delete_household(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: DeleteReq = parse(v)?;
    let hosted = ctx.app.config.server.hosted;
    let mut out = hearth_core::privacy::delete_household(ctx.pool(), &ctx.blobs()?, &actor, &r.confirm, hosted).await?;
    out[LOGOUT_KEY] = json!(true);
    ok(out)
}

pub fn register(r: &mut Registry) {
    r.add("privacy.consents", MinRole::Guardian, consents);
    r.add("privacy.deleteHousehold", MinRole::Guardian, delete_household);
}
