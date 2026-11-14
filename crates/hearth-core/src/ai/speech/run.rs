//! The gateway glue for speech engines (ADR-146, ADR-147): the same policy as a model call, then the
//! engine, with one `ai_call_log` row. Called from `Gateway::transcribe` and `Gateway::synthesize`.
//!
//! Order: who may ask and whether the feature is on (`policy::decide`, with the engine as a local
//! candidate) come first, so nobody learns whether speech is set up for a feature they cannot use;
//! only then is the engine looked up. Nothing is sent off the machine, so the pseudonymizer, the
//! leak scan, the cache and budgets don't apply; the class is still floored and logged.

use std::time::{Duration, Instant};

use base64::Engine;
use serde::Serialize;
use serde_json::json;
use sha2::Digest;

use super::SpeechEngines;
use super::stt::{SpeechError, SttOptions, Transcript};
use super::tts::{self, Tts};
use super::wav::Pcm16k;
use crate::ai::features::{FeatureRef, FeatureSpec, LISTENS, PROBE, SPEAKS};
use crate::ai::gateway::{Provenance, label};
use crate::ai::ledger::{self, CallRecord};
use crate::ai::policy::{self, Candidate, Denial, PolicyInput, Requester};
use crate::ai::runs::RunSink;
use crate::ai::types::{Caps, Usage};
use crate::ai::{DataClass, Locality};
use crate::auth::Actor;
use crate::db::Pool;
use crate::{CoreError, CoreResult, time};

/// What a person hears when no speech-to-text engine is ready.
pub const NOT_SET_UP: &str =
    "Speech-to-text isn't set up on this Hearth yet. A guardian can set it up in Settings → AI → Providers.";
const TOO_LONG: &str = "Hearth couldn't finish turning the recording into text in time. Try a shorter recording.";
const FAILED: &str = "Hearth couldn't turn the recording into text. Try again.";

/// What a person hears when no text-to-speech engine is ready.
pub const TTS_NOT_SET_UP: &str =
    "Read-aloud with Kokoro isn't set up on this Hearth yet. A guardian can set it up in Settings → AI → Providers.";
const TTS_TOO_LONG: &str = "Hearth couldn't finish reading that aloud in time. Try a shorter part.";
const TTS_FAILED: &str = "Hearth couldn't read that aloud. Try again.";

/// The AI log's provider for whisper.cpp.
pub const WHISPER_ID: &str = "speech:whisper.cpp";
pub const WHISPER_LABEL: &str = "whisper.cpp on this Hearth";
/// The AI log's provider for Kokoro.
pub const KOKORO_ID: &str = "speech:kokoro";
pub const KOKORO_LABEL: &str = "Kokoro on this Hearth";
/// What "Try it" reads (Settings → AI → Providers): fixed, so it carries no household data.
pub const TRY_TEXT: &str = "Hello! This is how I sound.";

/// One recording to turn into text.
#[derive(Debug, Clone)]
pub struct SttCall {
    pub requester: Requester,
    /// Must be in `features::LISTENS`.
    pub feature: &'static FeatureSpec,
    /// Floored at the feature's class.
    pub class: DataClass,
    /// The students whose voice or work this is.
    pub subjects: Vec<String>,
    pub audio: Pcm16k,
    pub options: SttOptions,
    /// `None`: now + 4× the audio, between 30 s and 10 min.
    pub deadline: Option<Instant>,
}

/// What was heard, and where it came from.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Heard {
    pub transcript: Transcript,
    pub provenance: Provenance,
}

/// Text to read aloud.
#[derive(Debug, Clone)]
pub struct TtsCall {
    pub requester: Requester,
    /// Must be in `features::SPEAKS`.
    pub feature: &'static FeatureSpec,
    /// Floored at the feature's class: an adult passes the feature's, a student D2.
    pub class: DataClass,
    /// The students whose work this may be: none for an adult, `[own id]` for a student.
    pub subjects: Vec<String>,
    /// Checked with [`tts::speakable`] (at most 1,000 characters).
    pub text: String,
    /// One of the engine's voices; `None` uses the household's choice or the default.
    pub voice: Option<String>,
    /// 0.7–1.3.
    pub speed: f32,
    /// `None`: now + 30 s + 30 ms a character.
    pub deadline: Option<Instant>,
}

/// What was read aloud: a base64 WAV, never stored on the server.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Spoken {
    pub audio: String,
    /// "audio/wav".
    pub mime: &'static str,
    /// Its length.
    pub ms: u64,
    pub voice: String,
}

/// The engine's deadline when the caller sets none.
pub fn default_deadline(audio_ms: u64) -> Duration {
    Duration::from_millis(audio_ms.saturating_mul(4)).clamp(Duration::from_secs(30), Duration::from_secs(600))
}

/// Who may ask, whether the feature is on and where the data may go, with the engine as a
/// candidate of `locality` (every engine Hearth ships is local).
async fn decide(
    pool: &Pool,
    hosted: bool,
    spec: &'static FeatureSpec,
    class: DataClass,
    requester: &Requester,
    subjects: &[String],
    locality: Locality,
) -> CoreResult<Result<(), Denial>> {
    let actor = requester.actor();
    let setting = policy::load_setting(pool, &actor.household_id, spec.key).await?;
    let student_enabled = match (actor.is_student(), &actor.student_id) {
        (true, Some(s)) => policy::student_enabled(pool, s, spec.key).await?,
        _ => false,
    };
    let caps = Caps::default();
    Ok(policy::decide(&PolicyInput {
        spec,
        class,
        setting: &setting,
        requester,
        student_enabled,
        subjects,
        hosted,
        feature_plugin: None,
        candidate: Candidate { model_id: "speech", locality, caps: Some(&caps), chosen: false },
    }))
}

fn record<'a>(h: &'a str, log_actor: &str, key: &'static str, class: DataClass) -> CallRecord<'a> {
    CallRecord {
        household_id: h,
        actor: log_actor.to_string(),
        feature_key: Some(key),
        mcp_app_id: None,
        data_class: class,
        provider_id: None,
        model: None,
    }
}

pub(crate) async fn transcribe(
    pool: &Pool,
    hosted: bool,
    engines: &SpeechEngines,
    call: SttCall,
    sink: Option<&RunSink>,
) -> CoreResult<Heard> {
    let spec = call.feature;
    if !LISTENS.contains(&spec.key) {
        return Err(CoreError::Internal(format!("{} doesn't listen", spec.key)));
    }
    // Code refuses what no engine should get, whoever built the audio: never an AI call or a row.
    if call.audio.duration_ms() < super::wav::MIN_MS {
        return Err(CoreError::invalid("audio", "The recording is empty"));
    }
    if call.audio.is_silent() {
        return Err(CoreError::invalid("audio", "Hearth couldn't hear anything in the recording"));
    }
    let h = call.requester.actor().household_id.clone();
    let class = call.class.max(spec.class);
    let log_actor = call.requester.log_actor();
    let feature_label = label(&FeatureRef::Spec(spec));
    let rec = record(&h, &log_actor, spec.key, class);

    // 1–2. Policy, with the engine as a local candidate.
    if let Err(d) = decide(pool, hosted, spec, class, &call.requester, &call.subjects, Locality::Local).await? {
        ledger::record(pool, &rec, d.outcome()).await?;
        return Err(d.into_core(&feature_label));
    }
    // 3. Only then the engine.
    let Some(stt) = engines.stt_for(pool, &h).await else {
        ledger::record(pool, &rec, "denied_no_speech").await?;
        return Err(CoreError::Unavailable(NOT_SET_UP.into()));
    };
    // 4. A future engine that isn't local is held to the cloud rules.
    if stt.locality() != Locality::Local
        && let Err(d) = decide(pool, hosted, spec, class, &call.requester, &call.subjects, stt.locality()).await?
    {
        ledger::record(pool, &rec, d.outcome()).await?;
        return Err(d.into_core(&feature_label));
    }

    // 5. The log row, then the engine (one job at a time, bounded by the deadline).
    let model = stt.model();
    let audio_ms = call.audio.duration_ms();
    let r = CallRecord { provider_id: Some(WHISPER_ID), model: Some(&model), ..rec.clone() };
    let id = ledger::begin_engine(pool, &r, WHISPER_LABEL, Some(audio_ms)).await?;
    if let Some(s) = sink {
        s.set_call(Some(id.clone()));
    }
    let deadline = call.deadline.unwrap_or_else(|| Instant::now() + default_deadline(audio_ms));
    let deadline = tokio::time::Instant::from_std(deadline);
    let result = match tokio::time::timeout_at(deadline, engines.stt_gate.acquire()).await {
        Err(_) => Err(SpeechError::Timeout),
        Ok(permit) => {
            let _permit = permit.map_err(CoreError::internal)?;
            stt.transcribe(&call.audio, &call.options, deadline).await
        }
    };
    let outcome = match &result {
        Ok(_) => "ok",
        Err(e) => e.outcome(),
    };
    ledger::finish(pool, &id, outcome, Usage::default()).await?;
    if let Some(s) = sink {
        s.set_call(None);
    }
    let transcript = match result {
        Ok(t) => t,
        Err(SpeechError::NotInstalled(_)) => return Err(CoreError::Unavailable(NOT_SET_UP.into())),
        Err(SpeechError::Timeout) => return Err(CoreError::Unavailable(TOO_LONG.into())),
        Err(SpeechError::Failed(why)) => {
            tracing::warn!("speech-to-text failed: {why}");
            return Err(CoreError::Unavailable(FAILED.into()));
        }
    };

    // 6. Where it came from. An empty transcript is still `ok`: the feature decides.
    let input = json!({
        "engine": stt.engine(),
        "model": model,
        "language": call.options.language,
        "vocab": call.options.vocabulary,
        "audio": call.audio.sha256(),
    });
    Ok(Heard {
        transcript,
        provenance: Provenance {
            provider_id: WHISPER_ID.into(),
            model,
            prompt_version: None,
            input_hash: hex::encode(sha2::Sha256::digest(input.to_string().as_bytes())),
            at: time::now_iso(),
            warnings: vec![],
        },
    })
}

/// The voice to read with: the one asked for (it must be the engine's), else the household's
/// choice, else the engine's default.
async fn pick_voice(
    engines: &SpeechEngines,
    pool: &Pool,
    h: &str,
    tts: &dyn Tts,
    asked: Option<&str>,
) -> CoreResult<String> {
    let voices = tts.voices();
    match asked {
        Some(v) if voices.iter().any(|x| x.id == v) => Ok(v.to_string()),
        Some(_) => Err(CoreError::invalid("voice", "That voice isn't installed")),
        None => Ok(engines.voice_for(pool, h, &voices).await.unwrap_or_else(|| tts::DEFAULT_VOICE.into())),
    }
}

/// What to read, with which voice, how fast and by when.
struct Phrase<'a> {
    text: &'a str,
    voice: String,
    speed: f32,
    deadline: Instant,
}

/// Log the row, wait for the text-to-speech gate, read, and close the row with the audio length.
async fn run_tts(
    pool: &Pool,
    engines: &SpeechEngines,
    tts: &dyn Tts,
    rec: &CallRecord<'_>,
    phrase: Phrase<'_>,
) -> CoreResult<Spoken> {
    let Phrase { text, voice, speed, deadline } = phrase;
    let model = tts.model();
    let r = CallRecord { provider_id: Some(KOKORO_ID), model: Some(&model), ..rec.clone() };
    let id = ledger::begin_engine(pool, &r, KOKORO_LABEL, None).await?;
    let deadline = tokio::time::Instant::from_std(deadline);
    let result = match tokio::time::timeout_at(deadline, engines.tts_gate.acquire()).await {
        Err(_) => Err(SpeechError::Timeout),
        Ok(permit) => {
            let _permit = permit.map_err(CoreError::internal)?;
            tts.speak(text, &voice, tts::clamp_speed(speed), deadline).await
        }
    };
    let (outcome, ms) = match &result {
        Ok(out) => ("ok", Some(out.audio_ms)),
        Err(e) => (e.outcome(), None),
    };
    ledger::finish_engine(pool, &id, outcome, ms).await?;
    match result {
        Ok(out) => Ok(Spoken {
            audio: base64::engine::general_purpose::STANDARD.encode(&out.wav),
            mime: "audio/wav",
            ms: out.audio_ms,
            voice,
        }),
        Err(SpeechError::NotInstalled(_)) => Err(CoreError::Unavailable(TTS_NOT_SET_UP.into())),
        Err(SpeechError::Timeout) => Err(CoreError::Unavailable(TTS_TOO_LONG.into())),
        Err(SpeechError::Failed(why)) => {
            tracing::warn!("text-to-speech failed: {why}");
            Err(CoreError::Unavailable(TTS_FAILED.into()))
        }
    }
}

pub(crate) async fn synthesize(
    pool: &Pool,
    hosted: bool,
    engines: &SpeechEngines,
    call: TtsCall,
) -> CoreResult<Spoken> {
    let spec = call.feature;
    if !SPEAKS.contains(&spec.key) {
        return Err(CoreError::Internal(format!("{} doesn't speak", spec.key)));
    }
    // Code refuses what no voice should read: never an AI call or a row.
    let text = tts::speakable(&call.text)?;
    let h = call.requester.actor().household_id.clone();
    let class = call.class.max(spec.class);
    let log_actor = call.requester.log_actor();
    let feature_label = label(&FeatureRef::Spec(spec));
    let rec = record(&h, &log_actor, spec.key, class);

    // Policy first, then the engine (as in `transcribe`).
    if let Err(d) = decide(pool, hosted, spec, class, &call.requester, &call.subjects, Locality::Local).await? {
        ledger::record(pool, &rec, d.outcome()).await?;
        return Err(d.into_core(&feature_label));
    }
    let Some(tts) = engines.tts_for(pool, &h).await else {
        ledger::record(pool, &rec, "denied_no_speech").await?;
        return Err(CoreError::Unavailable(TTS_NOT_SET_UP.into()));
    };
    if tts.locality() != Locality::Local
        && let Err(d) = decide(pool, hosted, spec, class, &call.requester, &call.subjects, tts.locality()).await?
    {
        ledger::record(pool, &rec, d.outcome()).await?;
        return Err(d.into_core(&feature_label));
    }
    let voice = pick_voice(engines, pool, &h, tts.as_ref(), call.voice.as_deref()).await?;
    let deadline = call.deadline.unwrap_or_else(|| Instant::now() + tts::default_deadline(text.chars().count()));
    // No cache: phrases are short, and a cache row would keep the text.
    run_tts(pool, engines, tts.as_ref(), &rec, Phrase { text: &text, voice, speed: call.speed, deadline }).await
}

/// "Try it" in Settings → AI → Providers: read [`TRY_TEXT`] with a voice (guardians). It carries no
/// household data, so it runs as the probe does (`feature_key` "probe", D0) and works before
/// Read-aloud is turned on; it is refused only when no engine is ready.
pub(crate) async fn try_voice(
    pool: &Pool,
    engines: &SpeechEngines,
    actor: &Actor,
    voice: Option<&str>,
) -> CoreResult<Spoken> {
    actor.require_guardian()?;
    let h = actor.household_id.as_str();
    let log_actor = Requester::User(actor.clone()).log_actor();
    let rec = record(h, &log_actor, PROBE.key, PROBE.class);
    let Some(tts) = engines.tts_for(pool, h).await else {
        ledger::record(pool, &rec, "denied_no_speech").await?;
        return Err(CoreError::Unavailable(TTS_NOT_SET_UP.into()));
    };
    let voice = pick_voice(engines, pool, h, tts.as_ref(), voice).await?;
    let deadline = Instant::now() + tts::default_deadline(TRY_TEXT.len());
    run_tts(pool, engines, tts.as_ref(), &rec, Phrase { text: TRY_TEXT, voice, speed: 1.0, deadline }).await
}
