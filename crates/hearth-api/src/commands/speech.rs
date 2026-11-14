//! speech.* commands: speech engines on this Hearth (AI_INTEGRATION §4.3, ADR-146, ADR-147).
//! Registered with `r.add`, never `add_mcp`: connected AI apps never reach them.
//!
//! - Settings → AI → Providers (guardians): `speech.status`, `speech.configure`, `speech.model.*`
//!   and `speech.voice.*`. Getting a model or a Kokoro folder is a guardian action; a hosted server
//!   refuses it (its models are the operator's).
//! - Read-aloud (any member): `speech.available` says only whether read-aloud and dictation work for
//!   the person asking, and `speech.speak` reads text aloud with Kokoro. The server picks the
//!   feature from who asks (`read_aloud` for an adult, `word_help` for a student), so a student can
//!   never name one. A student's goes through the student gate (S352: her Read-aloud switch,
//!   younger-student mode, Kokoro ready; it stays on during an assessment) and is kept in her
//!   `word_help` day session as a `read_aloud` turn for the guardian.

use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, Audience, LISTENS};
use hearth_core::ai::policy::{self, Requester};
use hearth_core::ai::speech::{SpeechChoice, Spoken, TtsCall, models};
use hearth_core::tutor::gate;
use hearth_core::tutor::session::{self, Turn, Who};
use hearth_core::{CoreError, CoreResult};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

/// `{}` → `SpeechStatus`: the engines, installed models and voices, the catalog and downloads in
/// progress.
async fn status(ctx: Ctx, _v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    actor.require_guardian()?;
    ok(ctx.app.ai.speech().status(ctx.pool(), &actor.household_id).await)
}

/// A field that may be left out (`None`), set to null (`Some(None)`) or set (`Some(Some(v))`).
fn present<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ConfigureReq {
    /// The model file to use, or null for "the first one installed".
    #[serde(default, deserialize_with = "present")]
    stt_model: Option<Option<String>>,
    /// The Kokoro folder, or null for "the first one installed".
    #[serde(default, deserialize_with = "present")]
    tts_model: Option<Option<String>>,
    /// The voice read-aloud uses, or null for the folder's default.
    #[serde(default, deserialize_with = "present")]
    tts_voice: Option<Option<String>>,
}

/// `{sttModel?, ttsModel?, ttsVoice?}` (each a string or null; left out = unchanged) → status. A
/// model must be installed and a voice one of the folder's; audited.
async fn configure(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: ConfigureReq = parse(v)?;
    let engines = ctx.app.ai.speech();
    let choice = SpeechChoice { stt_model: r.stt_model, tts_model: r.tts_model, tts_voice: r.tts_voice };
    engines.configure(ctx.pool(), &actor, &choice).await?;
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

/// `{}` → `{read, listen}` for **this** person, and nothing about why.
/// - An adult: `read` when Read-aloud (`read_aloud`) is on and Kokoro is ready; `listen` when an
///   adult speech-to-text feature is on and whisper.cpp is ready.
/// - A student: the student gate without logging, as `helper.status` computes it: `read` when her
///   Read-aloud switch (`word_help`) passes with Kokoro ready, `listen` when dictation passes with
///   speech-to-text ready. Otherwise the web reads aloud with the device's own voice.
async fn available(ctx: Ctx, _v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    if actor.is_student() {
        let (pool, gw, now) = (ctx.pool(), &ctx.app.ai, chrono::Utc::now());
        let read = gate::evaluate_read_aloud(pool, gw, &actor, now).await?.is_ok();
        let listen = gate::evaluate(pool, gw, &actor, "dictation", gate::Target::None, now).await?.is_ok();
        return ok(json!({ "read": read, "listen": listen }));
    }
    let (pool, h) = (ctx.pool(), actor.household_id.as_str());
    let engines = ctx.app.ai.speech();
    let read = policy::load_setting(pool, h, "read_aloud").await?.enabled && engines.tts_for(pool, h).await.is_some();
    let mut listen_on = false;
    for k in LISTENS.iter().filter(|k| features::lookup(k).is_some_and(|s| s.audience != Audience::Student)) {
        listen_on |= policy::load_setting(pool, h, k).await?.enabled;
    }
    let listen = listen_on && engines.stt_for(pool, h).await.is_some();
    ok(json!({ "read": read, "listen": listen }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SpeakReq {
    text: String,
    #[serde(default)]
    voice: Option<String>,
    #[serde(default)]
    speed: Option<f32>,
}

/// `{text, voice?, speed?}` → `Spoken` (`{audio: base64 WAV, mime, ms, voice}`): read text aloud
/// with Kokoro on this Hearth. There is no feature field: an adult gets `read_aloud`, a student
/// `word_help` (D2, their own id) behind the student gate, and the gateway's policy decides.
async fn speak(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: SpeakReq = parse(v)?;
    if actor.is_student() {
        return ok(speak_for_student(&ctx, actor, r).await?);
    }
    let spec =
        features::lookup("read_aloud").ok_or_else(|| CoreError::Internal("read_aloud isn't registered".into()))?;
    let call = TtsCall {
        requester: Requester::User(actor),
        feature: spec,
        class: spec.class,
        subjects: vec![],
        text: r.text,
        voice: r.voice,
        speed: r.speed.unwrap_or(1.0),
        deadline: None,
    };
    ok(ctx.app.ai.synthesize(call).await?)
}

/// The most of a read-aloud kept in the transcript.
const READ_ALOUD_KEPT: usize = 1_000;

/// A student's read-aloud with Kokoro: the student gate for her Read-aloud switch (logged), then
/// the engine as her (D2, her own id: a page may hold her work), then a `read_aloud` turn in her
/// `word_help` day session.
async fn speak_for_student(ctx: &Ctx, actor: hearth_core::auth::Actor, r: SpeakReq) -> CoreResult<Spoken> {
    let (pool, gw, now) = (ctx.pool(), &ctx.app.ai, chrono::Utc::now());
    let g = match gate::check_read_aloud(pool, gw, &actor, now).await? {
        Ok(g) => g,
        Err(refusal) => return Err(CoreError::Unavailable(refusal.message())),
    };
    let spec = features::lookup(gate::READ_ALOUD_KEY)
        .ok_or_else(|| CoreError::Internal("word_help isn't registered".into()))?;
    let text: String = r.text.chars().take(READ_ALOUD_KEPT).collect();
    let call = TtsCall {
        requester: Requester::User(actor.clone()),
        feature: spec,
        class: DataClass::D2,
        subjects: vec![g.student_id.clone()],
        text: r.text,
        voice: r.voice,
        speed: r.speed.unwrap_or(1.0),
        deadline: None,
    };
    let spoken = gw.synthesize(call).await?;
    let row = session::open_today(pool, &g.student_id, gate::READ_ALOUD_KEY, None, now).await?;
    let mut t = Turn::new(row.next_n(), Who::Student, text.trim(), now);
    t.kind = Some("read_aloud".into());
    t.data = Some(json!({ "voice": spoken.voice, "ms": spoken.ms }));
    // Numbered when written: word help or another piece may be writing the same day session.
    session::append_next(pool, &row, &[t], &[], chrono::Utc::now()).await?;
    Ok(spoken)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VoiceImportReq {
    dir: String,
}

/// `{dir}` → the installed Kokoro folder: copy a Kokoro model folder from this computer.
async fn voice_import(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: VoiceImportReq = parse(v)?;
    ok(models::import_dir(&ctx.app.ai.speech(), ctx.pool(), &actor, &r.dir).await?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VoiceTryReq {
    #[serde(default)]
    voice: Option<String>,
}

/// `{voice?}` → `Spoken`: "Try it" reads a fixed phrase, so it works before Read-aloud is on.
async fn voice_try(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: VoiceTryReq = parse(v)?;
    ok(ctx.app.ai.try_voice(&actor, r.voice.as_deref()).await?)
}

pub fn register(r: &mut Registry) {
    r.add("speech.status", MinRole::Guardian, status);
    r.add("speech.configure", MinRole::Guardian, configure);
    r.add("speech.model.download", MinRole::Guardian, download);
    r.add("speech.model.import", MinRole::Guardian, import);
    r.add("speech.model.remove", MinRole::Guardian, remove);
    r.add("speech.voice.import", MinRole::Guardian, voice_import);
    r.add("speech.voice.try", MinRole::Guardian, voice_try);
    // Read-aloud for every member; the feature and its policy are decided inside.
    r.add("speech.available", MinRole::Member, available);
    r.add("speech.speak", MinRole::Member, speak);
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use hearth_core::CoreError;
    use hearth_core::ai::speech::SpeechEngines;
    use hearth_core::ai::speech::mock::FakeTts;
    use serde_json::{Value, json};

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
            ("speech.voice.import", json!({ "dir": std::env::temp_dir().to_string_lossy() })),
        ] {
            assert!(matches!(k.guardian(cmd, payload).await, Err(CoreError::Forbidden(_))), "{cmd}");
        }
    }

    // ---- S347 · text-to-speech

    fn with_fake_tts(k: &Kit) -> std::sync::Arc<FakeTts> {
        let tts = std::sync::Arc::new(FakeTts::new());
        k.app.ai.set_speech(std::sync::Arc::new(SpeechEngines::fake(None, Some(tts.clone()))));
        tts
    }

    async fn log(k: &Kit) -> Vec<(Option<String>, String, String)> {
        sqlx::query_as("SELECT feature_key, actor, outcome FROM ai_call_log ORDER BY rowid")
            .fetch_all(&k.app.pool)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn speech_speak_picks_the_feature_from_the_actor() {
        let k = Kit::new().await;
        // Read-aloud is off by default: Unavailable, as the matrix row expects.
        let e = k.guardian("speech.speak", json!({ "text": "Hello" })).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(_)), "{e:?}");
        k.guardian("ai.feature.set", json!({ "key": "read_aloud", "enabled": true, "allowCloud": "D2" }))
            .await
            .unwrap();
        let s = k.guardian("ai.settings", json!({})).await.unwrap();
        let row = s["features"].as_array().unwrap().iter().find(|f| f["key"] == "read_aloud").unwrap().clone();
        assert_eq!((row["engineOnly"].as_bool(), row["speech"].as_str()), (Some(true), Some("speak")));
        assert_eq!(row["setting"]["allowCloud"], Value::Null, "an engine-only feature never sends");
        // On, but no engine yet.
        let e = k.guardian("speech.speak", json!({ "text": "Hello" })).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(ref m) if m.contains("Kokoro")), "{e:?}");

        let tts = with_fake_tts(&k);
        let spoken = k.guardian("speech.speak", json!({ "text": "Hello", "voice": "bf_emma", "speed": 1.2 })).await;
        let spoken = spoken.unwrap();
        assert_eq!(
            (spoken["mime"].as_str(), spoken["ms"].as_u64(), spoken["voice"].as_str()),
            (Some("audio/wav"), Some(300), Some("bf_emma"))
        );
        use base64::Engine;
        let wav = base64::engine::general_purpose::STANDARD.decode(spoken["audio"].as_str().unwrap()).unwrap();
        assert!(hearth_core::ai::speech::wav::read(&wav, "audio").is_ok());
        // Co-teachers read aloud too (an adult feature).
        k.as_actor(&k.coteacher, "speech.speak", json!({ "text": "Hi" })).await.unwrap();
        // A student gets word_help behind the student gate (S352), off in the Kit: Unavailable, and
        // they can't name a feature.
        let e = k.as_student(&k.eli, "speech.speak", json!({ "text": "Hello" })).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(ref m) if m == "The helper isn't turned on for you."), "{e:?}");
        let e = k.as_student(&k.eli, "speech.speak", json!({ "text": "Hello", "feature": "read_aloud" })).await;
        assert!(matches!(e, Err(CoreError::Invalid { .. })), "{e:?}");
        assert_eq!(tts.calls(), 2, "only the adults' calls reached the engine");
        let rows = log(&k).await;
        let eli = format!("user:{}", k.student_actor(&k.eli).user_id);
        assert_eq!(
            rows.iter().map(|r| (r.0.as_deref().unwrap(), r.2.as_str())).collect::<Vec<_>>(),
            [
                ("read_aloud", "denied_feature_off"),
                ("read_aloud", "denied_no_speech"),
                ("read_aloud", "ok"),
                ("read_aloud", "ok"),
                ("word_help", "denied_feature_off"),
            ]
        );
        assert_eq!(rows[4].1, eli);
        // Too long, or nothing to read: Invalid, and no row.
        let e = k.guardian("speech.speak", json!({ "text": "a".repeat(1_001) })).await.unwrap_err();
        assert!(matches!(e, CoreError::Invalid { ref field, .. } if field == "text"), "{e:?}");
        assert_eq!(log(&k).await.len(), 5);
    }

    #[tokio::test]
    async fn speech_available_says_only_yes_or_no() {
        let k = Kit::new().await;
        let both = |v: &Value| (v["read"].as_bool(), v["listen"].as_bool());
        let s = k.as_student(&k.eli, "speech.available", json!({})).await.unwrap();
        let keys: Vec<&String> = s.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["listen", "read"], "nothing about why");
        assert_eq!(both(&s), (Some(false), Some(false)));
        assert_eq!(both(&k.guardian("speech.available", json!({})).await.unwrap()), (Some(false), Some(false)));
        // On, but no engine: still no.
        k.guardian("ai.feature.set", json!({ "key": "read_aloud", "enabled": true })).await.unwrap();
        assert_eq!(both(&k.guardian("speech.available", json!({})).await.unwrap()), (Some(false), Some(false)));
        with_fake_tts(&k);
        assert_eq!(both(&k.guardian("speech.available", json!({})).await.unwrap()), (Some(true), Some(false)));
        let co = k.as_actor(&k.coteacher, "speech.available", json!({})).await.unwrap();
        assert_eq!(both(&co), (Some(true), Some(false)));
        // A student never gets the adults' read-aloud (S352 adds theirs behind the student gate).
        let s = k.as_student(&k.june, "speech.available", json!({})).await.unwrap();
        assert_eq!(both(&s), (Some(false), Some(false)));
        assert!(log(&k).await.is_empty(), "asking is never an AI call");
    }

    #[tokio::test]
    async fn speech_voice_import_configure_and_try() {
        let k = Kit::new().await;
        let src =
            std::env::temp_dir().join(format!("hearth-kokoro-{}", hearth_core::ids::new_id())).join("kokoro-en-v0_19");
        std::fs::create_dir_all(src.join("espeak-ng-data")).unwrap();
        for f in ["model.onnx", "voices.bin", "tokens.txt", "espeak-ng-data/phontab"] {
            std::fs::write(src.join(f), b"x").unwrap();
        }
        let m = k.guardian("speech.voice.import", json!({ "dir": src.to_string_lossy() })).await.unwrap();
        assert_eq!(m["file"], "kokoro-en-v0_19");
        assert!(
            k.as_actor(&k.coteacher, "speech.voice.import", json!({ "dir": src.to_string_lossy() })).await.is_err()
        );
        let s = k.guardian("speech.status", json!({})).await.unwrap();
        assert_eq!(
            (s["tts"]["engine"].as_str(), s["tts"]["chosen"].as_str()),
            (Some("Kokoro"), Some("kokoro-en-v0_19"))
        );
        assert_eq!((s["tts"]["program"].as_bool(), s["tts"]["voice"].as_str()), (Some(false), Some("af_sarah")));
        assert_eq!(s["tts"]["voices"].as_array().unwrap().len(), 11);
        // Choosing a voice leaves the speech-to-text choice alone; a voice the folder lacks is refused.
        let s = k.guardian("speech.configure", json!({ "ttsVoice": "am_adam" })).await.unwrap();
        assert_eq!(s["tts"]["voice"], "am_adam");
        let e = k.guardian("speech.configure", json!({ "ttsVoice": "nope" })).await.unwrap_err();
        assert!(matches!(e, CoreError::Invalid { ref field, .. } if field == "ttsVoice"), "{e:?}");
        let e = k.guardian("speech.configure", json!({ "ttsModel": "missing" })).await.unwrap_err();
        assert!(matches!(e, CoreError::Invalid { ref field, .. } if field == "ttsModel"), "{e:?}");
        let c = hearth_core::ai::speech::config(&k.app.pool, &k.guardian.household_id).await.unwrap();
        assert_eq!((c.stt_model, c.tts_voice.as_deref()), (None, Some("am_adam")));
        assert_eq!(
            k.guardian("speech.configure", json!({ "ttsVoice": null })).await.unwrap()["tts"]["voice"],
            "af_sarah"
        );

        // Try it: no program here, so refused; with an engine, it reads the fixed phrase with the
        // voice asked for, though Read-aloud is still off.
        let e = k.guardian("speech.voice.try", json!({})).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(_)), "{e:?}");
        let tts = with_fake_tts(&k);
        let spoken = k.guardian("speech.voice.try", json!({ "voice": "af_sky" })).await.unwrap();
        assert_eq!(spoken["voice"], "af_sky");
        assert_eq!(tts.seen.lock().unwrap()[0].0, "Hello! This is how I sound.");
        assert!(k.as_actor(&k.coteacher, "speech.voice.try", json!({})).await.is_err());
        let rows = log(&k).await;
        assert_eq!(
            rows.iter().map(|r| (r.0.as_deref().unwrap(), r.2.as_str())).collect::<Vec<_>>(),
            [("probe", "denied_no_speech"), ("probe", "ok")]
        );
        let actions: Vec<String> =
            sqlx::query_scalar("SELECT action FROM audit_log WHERE action LIKE 'speech.%' ORDER BY rowid")
                .fetch_all(&k.app.pool)
                .await
                .unwrap();
        assert_eq!(actions, ["speech.voice.import", "speech.configure", "speech.configure"]);
        let _ = std::fs::remove_dir_all(src.parent().unwrap());
    }
}
