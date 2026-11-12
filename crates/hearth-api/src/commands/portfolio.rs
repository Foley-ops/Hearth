//! portfolio.* commands.

use hearth_core::portfolio::{self, Filter, StarInput};
use hearth_core::time::today;
use hearth_core::{CoreResult, household};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListReq {
    student_id: String,
    #[serde(flatten)]
    filter: Filter,
}

async fn list(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: ListReq = parse(v)?;
    ok(portfolio::list(ctx.pool(), &actor, &r.student_id, &r.filter).await?)
}

async fn household_today(ctx: &Ctx) -> CoreResult<chrono::NaiveDate> {
    Ok(today(household::get(ctx.pool(), &ctx.actor()?.household_id).await?.tz()))
}

async fn star(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let today = household_today(&ctx).await?;
    ok(portfolio::star(ctx.pool(), &actor, parse::<StarInput>(v)?, today).await?)
}

#[derive(Deserialize)]
struct IdReq {
    id: String,
}

async fn unstar(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    portfolio::unstar(ctx.pool(), &actor, &parse::<IdReq>(v)?.id).await?;
    ok(json!({ "ok": true }))
}

async fn nudges(ctx: Ctx, _: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let today = household_today(&ctx).await?;
    ok(portfolio::nudges(ctx.pool(), &actor, today).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PdfReq {
    student_id: String,
    #[serde(flatten)]
    options: portfolio::pdf::Options,
}

/// The portfolio PDF, base64-encoded for download (`{ fileName, mime, dataBase64 }`).
async fn build_pdf(ctx: Ctx, v: Value) -> CoreResult<Value> {
    use base64::Engine;
    let actor = ctx.actor()?.clone();
    let r: PdfReq = parse(v)?;
    let today = household_today(&ctx).await?;
    let bytes = portfolio::pdf::build(ctx.pool(), &ctx.app.blobs, &actor, &r.student_id, &r.options, today).await?;
    let student = hearth_core::students::get_in(ctx.pool(), &actor, &r.student_id).await?;
    ok(json!({
        "fileName": format!("{}-portfolio-{today}.pdf", student.display_name.to_lowercase().replace(' ', "-")),
        "mime": "application/pdf",
        "dataBase64": base64::engine::general_purpose::STANDARD.encode(bytes),
    }))
}

pub fn register(r: &mut Registry) {
    r.add("portfolio.buildPdf", MinRole::Adult, build_pdf);
    r.add("portfolio.list", MinRole::Member, list);
    r.add("portfolio.star", MinRole::Adult, star);
    r.add("portfolio.unstar", MinRole::Adult, unstar);
    r.add("portfolio.nudges", MinRole::Adult, nudges);
}
