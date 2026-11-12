//! export.* and import.* commands. Files travel base64-encoded (`dataBase64`).

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hearth_core::{CoreError, CoreResult, export, household};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

async fn has_household(ctx: &Ctx) -> CoreResult<bool> {
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM household").fetch_one(ctx.pool()).await?;
    Ok(n > 0)
}

async fn file_name(ctx: &Ctx, kind: &str) -> CoreResult<String> {
    let hh = household::get(ctx.pool(), &ctx.actor()?.household_id).await?;
    Ok(format!("hearth-{kind}-{}.zip", hearth_core::time::today(hh.tz())))
}

async fn export_json(ctx: Ctx, _: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let bytes = export::export_zip(ctx.pool(), &ctx.app.blobs, &actor).await?;
    ok(
        json!({ "fileName": file_name(&ctx, "export").await?, "mime": "application/zip", "dataBase64": STANDARD.encode(bytes) }),
    )
}

async fn export_csv(ctx: Ctx, _: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let bytes = export::csv::csv_zip(ctx.pool(), &actor).await?;
    ok(
        json!({ "fileName": file_name(&ctx, "csv").await?, "mime": "application/zip", "dataBase64": STANDARD.encode(bytes) }),
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileReq {
    data_base64: String,
}

fn decode(r: &FileReq) -> CoreResult<Vec<u8>> {
    STANDARD.decode(r.data_base64.trim()).map_err(|_| CoreError::invalid("file", "The file could not be read"))
}

/// On a fresh install anyone at the first-run screen may restore; once a household exists only its guardian.
async fn guard(ctx: &Ctx) -> CoreResult<()> {
    if has_household(ctx).await? {
        ctx.actor()?.require_guardian()?;
    }
    Ok(())
}

async fn import_preview(ctx: Ctx, v: Value) -> CoreResult<Value> {
    guard(&ctx).await?;
    let bytes = decode(&parse::<FileReq>(v)?)?;
    ok(export::preview(ctx.pool(), &bytes).await?)
}

async fn import_apply(ctx: Ctx, v: Value) -> CoreResult<Value> {
    guard(&ctx).await?;
    let bytes = decode(&parse::<FileReq>(v)?)?;
    let inserted = export::apply(ctx.pool(), &ctx.app.blobs, &bytes).await?;
    ok(json!({ "ok": true, "inserted": inserted }))
}

pub fn register(r: &mut Registry) {
    r.add("export.json", MinRole::Guardian, export_json);
    r.add("export.csv", MinRole::Guardian, export_csv);
    r.add("import.preview", MinRole::Public, import_preview);
    r.add("import.apply", MinRole::Public, import_apply);
}
