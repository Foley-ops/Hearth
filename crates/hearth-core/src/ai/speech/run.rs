//! The gateway glue for speech engines (ADR-146): the same policy as a model call, then the engine,
//! with one `ai_call_log` row. Called from `Gateway::transcribe`.
//!
//! Order: who may ask and whether the feature is on (`policy::decide`, with the engine as a local
//! candidate) come first, so nobody learns whether speech is set up for a feature they cannot use;
//! only then is the engine looked up. Nothing is sent off the machine, so the pseudonymizer, the
//! leak scan, the cache and budgets don't apply; the class is still floored and logged.

use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::json;
use sha2::Digest;

use super::SpeechEngines;
use super::stt::{SttOptions, Transcript};
use super::wav::Pcm16k;
use crate::ai::features::{FeatureRef, FeatureSpec, LISTENS};
use crate::ai::gateway::{Provenance, label};
use crate::ai::ledger::{self, CallRecord};
use crate::ai::policy::{self, Candidate, PolicyInput, Requester};
use crate::ai::runs::RunSink;
use crate::ai::types::{Caps, Usage};
use crate::ai::{DataClass, Locality};
use crate::db::Pool;
use crate::{CoreError, CoreResult, time};

/// What a person hears when no speech-to-text engine is ready.
pub const NOT_SET_UP: &str =
    "Speech-to-text isn't set up on this Hearth yet. A guardian can set it up in Settings → AI → Providers.";
const TOO_LONG: &str = "Hearth couldn't finish turning the recording into text in time. Try a shorter recording.";
const FAILED: &str = "Hearth couldn't turn the recording into text. Try again.";

/// The AI log's provider for whisper.cpp.
pub const WHISPER_ID: &str = "speech:whisper.cpp";
pub const WHISPER_LABEL: &str = "whisper.cpp on this Hearth";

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

/// The engine's deadline when the caller sets none.
pub fn default_deadline(audio_ms: u64) -> Duration {
    Duration::from_millis(audio_ms.saturating_mul(4)).clamp(Duration::from_secs(30), Duration::from_secs(600))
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
    let actor = call.requester.actor().clone();
    let h = actor.household_id.as_str();
    let class = call.class.max(spec.class);
    let log_actor = call.requester.log_actor();
    let feature_label = label(&FeatureRef::Spec(spec));
    let record = |provider: Option<&'static str>, model: Option<&'static str>| CallRecord {
        household_id: h,
        actor: log_actor.clone(),
        feature_key: Some(spec.key),
        mcp_app_id: None,
        data_class: class,
        provider_id: provider,
        model,
    };

    // 1–2. Policy, with the engine as a local candidate (every engine Hearth ships is local).
    let setting = policy::load_setting(pool, h, spec.key).await?;
    let student_enabled = match (actor.is_student(), &actor.student_id) {
        (true, Some(s)) => policy::student_enabled(pool, s, spec.key).await?,
        _ => false,
    };
    let caps = Caps::default();
    let decide = |locality: Locality| {
        policy::decide(&PolicyInput {
            spec,
            class,
            setting: &setting,
            requester: &call.requester,
            student_enabled,
            subjects: &call.subjects,
            hosted,
            feature_plugin: None,
            candidate: Candidate { model_id: "speech", locality, caps: Some(&caps), chosen: false },
        })
    };
    if let Err(d) = decide(Locality::Local) {
        ledger::record(pool, &record(None, None), d.outcome()).await?;
        return Err(d.into_core(&feature_label));
    }
    // 3. Only then the engine.
    let Some(stt) = engines.stt_for(pool, h).await else {
        ledger::record(pool, &record(None, None), "denied_no_speech").await?;
        return Err(CoreError::Unavailable(NOT_SET_UP.into()));
    };
    // 4. A future engine that isn't local is held to the cloud rules.
    if stt.locality() != Locality::Local
        && let Err(d) = decide(stt.locality())
    {
        ledger::record(pool, &record(None, None), d.outcome()).await?;
        return Err(d.into_core(&feature_label));
    }

    // 5. The log row, then the engine (one job at a time, bounded by the deadline).
    let model = stt.model();
    let audio_ms = call.audio.duration_ms();
    let r = CallRecord { provider_id: Some(WHISPER_ID), model: Some(&model), ..record(None, None) };
    let id = ledger::begin_engine(pool, &r, WHISPER_LABEL, Some(audio_ms)).await?;
    if let Some(s) = sink {
        s.set_call(Some(id.clone()));
    }
    let deadline = call.deadline.unwrap_or_else(|| Instant::now() + default_deadline(audio_ms));
    let deadline = tokio::time::Instant::from_std(deadline);
    let result = match tokio::time::timeout_at(deadline, engines.stt_gate.acquire()).await {
        Err(_) => Err(super::SpeechError::Timeout),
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
        Err(super::SpeechError::NotInstalled(_)) => return Err(CoreError::Unavailable(NOT_SET_UP.into())),
        Err(super::SpeechError::Timeout) => return Err(CoreError::Unavailable(TOO_LONG.into())),
        Err(super::SpeechError::Failed(why)) => {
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
