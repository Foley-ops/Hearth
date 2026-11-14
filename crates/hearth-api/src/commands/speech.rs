//! speech.* commands: speech engines on this Hearth (AI_INTEGRATION §4.3, ADR-146), shown in
//! Settings → AI → Providers. Guardians only. Registered with `r.add`, never `add_mcp`: connected AI
//! apps never reach them. Getting a model is a guardian action; a hosted server refuses it (its
//! models are the operator's).

use hearth_core::CoreResult;
use hearth_core::ai::speech::models;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

/// `{}` → `SpeechStatus`: the engine, installed models, the catalog and downloads in progress.
async fn status(ctx: Ctx, _v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    actor.require_guardian()?;
    ok(ctx.app.ai.speech().status(ctx.pool(), &actor.household_id).await)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ConfigureReq {
    /// The model file to use, or null for "the first one installed".
    stt_model: Option<String>,
}

/// `{sttModel: string|null}` → status. The model must be installed; audited.
async fn configure(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: ConfigureReq = parse(v)?;
    let engines = ctx.app.ai.speech();
    engines.configure(ctx.pool(), &actor, r.stt_model).await?;
    ok(engines.status(ctx.pool(), &actor.household_id).await)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DownloadReq {
    id: String,
}

/// `{id}` → `{started: true}`: download a catalog model in the background (`speech.status` shows
/// the progress). Only catalog ids: a URL is never typed.
async fn download(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: DownloadReq = parse(v)?;
    models::download(ctx.app.ai.speech(), ctx.pool().clone(), &actor, &r.id).await?;
    ok(json!({ "started": true }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportReq {
    path: String,
}

/// `{path}` → the installed model: copy a whisper.cpp model file from this computer.
async fn import(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: ImportReq = parse(v)?;
    ok(models::import_file(&ctx.app.ai.speech(), ctx.pool(), &actor, &r.path).await?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoveReq {
    file: String,
}

/// `{file}` → `{ok: true}`.
async fn remove(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: RemoveReq = parse(v)?;
    models::remove(&ctx.app.ai.speech(), ctx.pool(), &actor, &r.file).await?;
    ok(json!({ "ok": true }))
}

pub fn register(r: &mut Registry) {
    r.add("speech.status", MinRole::Guardian, status);
    r.add("speech.configure", MinRole::Guardian, configure);
    r.add("speech.model.download", MinRole::Guardian, download);
    r.add("speech.model.import", MinRole::Guardian, import);
    r.add("speech.model.remove", MinRole::Guardian, remove);
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use hearth_core::CoreError;
    use serde_json::json;

    use crate::testkit::Kit;

    fn fake_ggml() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/speech/fake-ggml.bin")
    }

    #[tokio::test]
    async fn speech_status_and_configure() {
        let k = Kit::new().await;
        let s = k.guardian("speech.status", json!({})).await.unwrap();
        assert_eq!(s["stt"]["engine"], "whisper.cpp");
        assert_eq!(
            (s["stt"]["ready"].as_bool(), s["canDownload"].as_bool(), s["canImport"].as_bool()),
            (Some(false), Some(true), Some(true))
        );
        assert!(
            s["catalog"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["id"] == "whisper-base.en" && c["host"] == "huggingface.co")
        );
        assert!(matches!(k.as_student(&k.eli, "speech.status", json!({})).await, Err(CoreError::Forbidden(_))));
        // A model that isn't installed can't be chosen; null always can.
        let e = k.guardian("speech.configure", json!({ "sttModel": "ggml-base.en.bin" })).await.unwrap_err();
        assert!(matches!(e, CoreError::Invalid { ref field, .. } if field == "sttModel"), "{e:?}");
        assert!(k.guardian("speech.configure", json!({ "sttModel": null })).await.is_ok());
        assert!(k.guardian("speech.configure", json!({ "sttModel": null, "url": "x" })).await.is_err());
        // An import, then choosing it.
        let m = k.guardian("speech.model.import", json!({ "path": fake_ggml().to_string_lossy() })).await.unwrap();
        assert_eq!(m["file"], "fake-ggml.bin");
        let s = k.guardian("speech.configure", json!({ "sttModel": "fake-ggml.bin" })).await.unwrap();
        assert_eq!(s["stt"]["chosen"], "fake-ggml.bin");
        assert_eq!(s["stt"]["models"][0]["bytes"], 64);
    }

    #[tokio::test]
    async fn speech_model_commands_are_audited() {
        let k = Kit::new().await;
        k.guardian("speech.model.import", json!({ "path": fake_ggml().to_string_lossy() })).await.unwrap();
        k.guardian("speech.configure", json!({ "sttModel": "fake-ggml.bin" })).await.unwrap();
        k.guardian("speech.model.remove", json!({ "file": "fake-ggml.bin" })).await.unwrap();
        // Every test app downloads nothing: its source is NoNetwork.
        assert_eq!(
            k.guardian("speech.model.download", json!({ "id": "whisper-tiny.en" })).await.unwrap()["started"],
            true
        );
        let mut error = None;
        for _ in 0..200 {
            let s = k.guardian("speech.status", json!({})).await.unwrap();
            error = s["downloading"][0]["error"].as_str().map(String::from);
            if error.is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(error.as_deref(), Some("Downloads are off here"));
        let actions: Vec<String> =
            sqlx::query_scalar("SELECT action FROM audit_log WHERE action LIKE 'speech.%' ORDER BY rowid")
                .fetch_all(&k.app.pool)
                .await
                .unwrap();
        assert_eq!(actions, ["speech.model.import", "speech.configure", "speech.model.remove"]);
        let e = k.guardian("speech.model.download", json!({ "id": "https://example.com/x.bin" })).await.unwrap_err();
        assert!(matches!(e, CoreError::Invalid { .. }));
    }

    #[tokio::test]
    async fn hosted_speech_is_the_operators() {
        let k = Kit::with_config(|c| c.server.hosted = true).await;
        let s = k.guardian("speech.status", json!({})).await.unwrap();
        assert_eq!((s["canDownload"].as_bool(), s["canImport"].as_bool()), (Some(false), Some(false)));
        for (cmd, payload) in [
            ("speech.model.download", json!({ "id": "whisper-base.en" })),
            ("speech.model.import", json!({ "path": fake_ggml().to_string_lossy() })),
            ("speech.model.remove", json!({ "file": "fake-ggml.bin" })),
        ] {
            assert!(matches!(k.guardian(cmd, payload).await, Err(CoreError::Forbidden(_))), "{cmd}");
        }
    }
}
