//! pack.* commands: content-pack plugins (guardian).

use base64::Engine;
use hearth_core::{CoreError, CoreResult, plugins};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

async fn list(ctx: Ctx, _: Value) -> CoreResult<Value> {
    ctx.actor()?.require_guardian()?;
    ok(plugins::list(ctx.pool()).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstallReq {
    data_base64: String,
}

async fn install(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: InstallReq = parse(v)?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(r.data_base64.trim())
        .map_err(|_| CoreError::invalid("file", "The file could not be read"))?;
    ok(plugins::install(ctx.pool(), &ctx.app.blobs, &actor, &bytes).await?)
}

#[derive(Deserialize)]
struct EnabledReq {
    id: String,
    enabled: bool,
}

async fn set_enabled(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: EnabledReq = parse(v)?;
    ok(plugins::set_enabled(ctx.pool(), &ctx.app.blobs, &actor, &r.id, r.enabled).await?)
}

#[derive(Deserialize)]
struct IdReq {
    id: String,
}

async fn uninstall(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    plugins::uninstall(ctx.pool(), &actor, &parse::<IdReq>(v)?.id).await?;
    ok(json!({ "ok": true }))
}

pub fn register(r: &mut Registry) {
    r.add("pack.list", MinRole::Guardian, list);
    r.add("pack.install", MinRole::Guardian, install);
    r.add("pack.setEnabled", MinRole::Guardian, set_enabled);
    r.add("pack.uninstall", MinRole::Guardian, uninstall);
}
