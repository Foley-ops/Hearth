//! codeplugin.* commands: WASM plugins with guardian-approved capabilities.

use base64::Engine;
use hearth_codeplugins as cp;
use hearth_core::{CoreError, CoreResult};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileReq {
    data_base64: String,
    #[serde(default)]
    approved: Vec<String>,
}

fn bytes(b64: &str) -> CoreResult<Vec<u8>> {
    base64::engine::general_purpose::STANDARD
        .decode(b64.as_bytes())
        .map_err(|_| CoreError::invalid("file", "The file could not be read"))
}

async fn inspect(_ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: FileReq = parse(v)?;
    ok(cp::inspect(&bytes(&r.data_base64)?)?)
}

async fn install(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: FileReq = parse(v)?;
    let view = cp::install(ctx.pool(), &ctx.blobs()?, &actor, &bytes(&r.data_base64)?, &r.approved).await?;
    let detail = json!({ "plugin": view.id, "version": view.version, "granted": r.approved });
    hearth_core::privacy::record(ctx.pool(), &actor, "plugin_capabilities", &view.version, Some(&view.id), detail)
        .await?;
    ok(view)
}

async fn list(ctx: Ctx, _: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(cp::list(ctx.pool(), &actor).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EnableReq {
    id: String,
    enabled: bool,
}

async fn set_enabled(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: EnableReq = parse(v)?;
    ok(cp::set_enabled(ctx.pool(), &actor, &r.id, r.enabled).await?)
}

#[derive(Deserialize)]
struct IdReq {
    id: String,
}

async fn uninstall(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: IdReq = parse(v)?;
    cp::uninstall(ctx.pool(), &actor, &r.id).await?;
    ok(json!({ "ok": true }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RunReq {
    plugin_id: String,
    report_id: String,
}

async fn run_report(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: RunReq = parse(v)?;
    let opts = cp::RunOptions::default();
    ok(cp::run_report(ctx.pool(), &ctx.blobs()?, &actor, &r.plugin_id, &r.report_id, &opts).await?)
}

pub fn register(r: &mut Registry) {
    r.add("codeplugin.inspect", MinRole::Guardian, inspect);
    r.add("codeplugin.install", MinRole::Guardian, install);
    r.add("codeplugin.list", MinRole::Adult, list);
    r.add("codeplugin.setEnabled", MinRole::Guardian, set_enabled);
    r.add("codeplugin.uninstall", MinRole::Guardian, uninstall);
    r.add("codeplugin.runReport", MinRole::Adult, run_report);
}
