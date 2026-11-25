//! Speech engines on this machine (AI_INTEGRATION §4.3, ADR-146, ADR-147). Speech-to-text is
//! whisper.cpp's `whisper-cli`; text-to-speech is Kokoro through sherpa-onnx; both run as sidecars.
//!
//! Every engine call goes through the [`Gateway`](super::gateway::Gateway) (`transcribe`,
//! `synthesize`), which runs the same policy as a model call and writes one `ai_call_log` row. Engines are local only: there
//! is no cloud speech adapter, so audio never leaves the machine. Getting a model is a guardian
//! action (a download from a fixed catalog, or a file on this computer); a hosted server's models
//! are the operator's.
//!
//! ```
//! use hearth_core::ai::speech::{wav, Pcm16k};
//! // The engines take 16 kHz mono PCM16; anything 8–48 kHz, 1–2 channels is converted.
//! let stereo = wav::encode(&[1000, 3000, 1000, 3000], 32_000, 2);
//! let pcm = wav::to_speech_input(&wav::read(&stereo, "audio").unwrap());
//! assert_eq!(pcm.samples(), &[2000]);
//! // Audio never lands in a log line: its Debug shows only its length.
//! assert_eq!(format!("{:?}", Pcm16k::from_samples(vec![0; 16_000])), "Pcm16k { ms: 1000, samples: 16000 }");
//! ```

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::auth::Actor;
use crate::config::Config;
use crate::db::Pool;
use crate::{CoreError, CoreResult};

pub mod argv;
pub mod mock;
pub mod models;
pub mod run;
pub mod stt;
#[cfg(test)]
mod tests;
pub mod tmp;
pub mod tts;
pub mod wav;

pub use models::{InstalledModel, ModelSource, NoNetwork};
pub use run::{Heard, Spoken, SttCall, TtsCall};
pub use stt::{Segment, SpeechError, Stt, SttOptions, Transcript, WhisperCli};
pub use tts::{KokoroCli, SpeechOut, Tts, Voice};
pub use wav::Pcm16k;

/// What a hosted server's guardian hears when asking to change speech models.
pub const MANAGED: &str = "Speech models on this server are set up by the server operator";

/// The household's choices (`setting` key `speech.config:<household id>`, exported with it).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SpeechConfig {
    /// The speech-to-text model file; `None` uses the first one installed.
    pub stt_model: Option<String>,
    /// The Kokoro folder; `None` uses the first one installed (S347).
    pub tts_model: Option<String>,
    /// The voice read-aloud uses; `None` (or one the folder lacks) uses its default.
    pub tts_voice: Option<String>,
}

/// A change to [`SpeechConfig`]: `None` leaves a choice as it is, `Some(None)` clears it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpeechChoice {
    pub stt_model: Option<Option<String>>,
    pub tts_model: Option<Option<String>>,
    pub tts_voice: Option<Option<String>>,
}

impl SpeechChoice {
    /// Only the speech-to-text model.
    pub fn stt(model: Option<&str>) -> Self {
        SpeechChoice { stt_model: Some(model.map(String::from)), ..Default::default() }
    }
}

pub fn config_key(household_id: &str) -> String {
    format!("speech.config:{household_id}")
}

pub async fn config(pool: &Pool, household_id: &str) -> CoreResult<SpeechConfig> {
    Ok(crate::settings::get(pool, &config_key(household_id)).await?.unwrap_or_default())
}

/// A catalog download in progress, or one that failed (`error`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub id: String,
    pub bytes: u64,
    pub total: Option<u64>,
    pub error: Option<String>,
}

/// Threads per speech job when `[speech] threads` is 0: one fewer than the CPUs this process may use,
/// at most 4, at least 1. ggml's workers spin while they wait, so asking for every CPU (or more) on
/// a machine doing anything else stalls them: on 2 CPUs whisper-cli took 2 s with 2 threads and
/// 156 s with 4 (ADR-183).
pub fn default_threads() -> u32 {
    threads_for(std::thread::available_parallelism().map(|n| n.get() as u32).unwrap_or(1))
}

pub(crate) fn threads_for(cpus: u32) -> u32 {
    cpus.saturating_sub(1).clamp(1, 4)
}

/// The speech engines this Hearth can run, and where their programs and models are.
pub struct SpeechEngines {
    pub(crate) whisper_bin: PathBuf,
    /// sherpa-onnx's `sherpa-onnx-offline-tts` (Kokoro, S347).
    pub(crate) tts_bin: PathBuf,
    pub(crate) models_dir: PathBuf,
    pub(crate) tmp_dir: PathBuf,
    pub(crate) threads: u32,
    pub(crate) allow_download: bool,
    pub(crate) hosted: bool,
    /// One speech-to-text job at a time per install, so a laptop never runs two whisper processes.
    pub(crate) stt_gate: tokio::sync::Semaphore,
    /// One text-to-speech job at a time, apart from speech-to-text, so "Hear it" never waits
    /// behind a narration.
    pub(crate) tts_gate: tokio::sync::Semaphore,
    /// Catalog id → progress.
    pub(crate) downloads: Mutex<BTreeMap<String, Progress>>,
    pub(crate) source: Arc<dyn ModelSource>,
    /// Tests: engines that are always ready.
    fake_stt: Option<Arc<dyn Stt>>,
    fake_tts: Option<Arc<dyn Tts>>,
}

impl SpeechEngines {
    /// Nothing ready and nothing reachable (the gateway's default).
    pub fn none() -> Self {
        SpeechEngines {
            whisper_bin: PathBuf::new(),
            tts_bin: PathBuf::new(),
            models_dir: PathBuf::new(),
            tmp_dir: PathBuf::new(),
            threads: 1,
            allow_download: false,
            hosted: false,
            stt_gate: tokio::sync::Semaphore::new(1),
            tts_gate: tokio::sync::Semaphore::new(1),
            downloads: Mutex::new(BTreeMap::new()),
            source: Arc::new(NoNetwork),
            fake_stt: None,
            fake_tts: None,
        }
    }

    /// The paths `[speech]` names, or the defaults: the programs next to Hearth's own binary, the
    /// models in `<data_dir>/speech/models`. No IO. `source` is how catalog downloads are fetched
    /// (`HttpSource` in the app, [`NoNetwork`] in every test app).
    pub fn from_config(c: &Config, source: Arc<dyn ModelSource>) -> Self {
        let beside = |name: &str| {
            std::env::current_exe()
                .map(|e| e.with_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX)))
                .unwrap_or_default()
        };
        let s = &c.speech;
        let speech_dir = c.data_dir().join("speech");
        SpeechEngines {
            whisper_bin: if s.whisper_bin.is_empty() { beside("whisper-cli") } else { PathBuf::from(&s.whisper_bin) },
            tts_bin: if s.tts_bin.is_empty() { beside("sherpa-onnx-offline-tts") } else { PathBuf::from(&s.tts_bin) },
            models_dir: if s.models_dir.is_empty() { speech_dir.join("models") } else { PathBuf::from(&s.models_dir) },
            tmp_dir: speech_dir.join("tmp"),
            threads: if s.threads == 0 { default_threads() } else { s.threads },
            allow_download: s.allow_download && !c.server.hosted,
            hosted: c.server.hosted,
            source,
            ..Self::none()
        }
    }

    /// Fetch catalog downloads through `s` (tests).
    pub fn with_source(mut self, s: Arc<dyn ModelSource>) -> Self {
        self.source = s;
        self
    }

    /// Engines that are always ready, for tests in every crate (`mock::FakeStt`, `mock::FakeTts`).
    pub fn fake(stt: Option<Arc<dyn Stt>>, tts: Option<Arc<dyn Tts>>) -> Self {
        SpeechEngines { fake_stt: stt, fake_tts: tts, ..Self::none() }
    }

    /// Delete recordings a crash left behind (once, at start-up).
    pub fn sweep_tmp(&self) {
        if !self.tmp_dir.as_os_str().is_empty() {
            let n = tmp::sweep(&self.tmp_dir);
            if n > 0 {
                tracing::info!("removed {n} leftover speech files");
            }
        }
    }

    pub(crate) fn refuse_if_managed(&self) -> CoreResult<()> {
        if self.hosted { Err(CoreError::Forbidden(MANAGED.into())) } else { Ok(()) }
    }

    /// Where imported Kokoro folders live: `<models>/kokoro/<folder>`.
    pub(crate) fn kokoro_dir(&self) -> PathBuf {
        if self.models_dir.as_os_str().is_empty() { PathBuf::new() } else { self.models_dir.join("kokoro") }
    }

    /// The model this household uses: its choice if it is still installed, else the first one.
    async fn chosen_stt(&self, pool: &Pool, household_id: &str) -> Option<String> {
        let installed = models::installed(self);
        let chosen = config(pool, household_id).await.ok().and_then(|c| c.stt_model);
        chosen.filter(|m| installed.iter().any(|i| &i.file == m)).or_else(|| installed.first().map(|i| i.file.clone()))
    }

    /// The Kokoro folder this household uses: its choice if it is still installed, else the first.
    async fn chosen_tts(&self, pool: &Pool, household_id: &str) -> Option<String> {
        let installed = models::installed_voices(self);
        let chosen = config(pool, household_id).await.ok().and_then(|c| c.tts_model);
        chosen.filter(|m| installed.iter().any(|i| &i.file == m)).or_else(|| installed.first().map(|i| i.file.clone()))
    }

    /// The speech-to-text engine ready for this household, if any.
    pub async fn stt_for(&self, pool: &Pool, household_id: &str) -> Option<Arc<dyn Stt>> {
        if let Some(f) = &self.fake_stt {
            return Some(f.clone());
        }
        if !self.whisper_bin.is_file() {
            return None;
        }
        let model = self.chosen_stt(pool, household_id).await?;
        Some(Arc::new(WhisperCli {
            bin: self.whisper_bin.clone(),
            model: self.models_dir.join(model),
            threads: self.threads,
            tmp: self.tmp_dir.clone(),
        }))
    }

    /// The text-to-speech engine ready for this household, if any.
    pub async fn tts_for(&self, pool: &Pool, household_id: &str) -> Option<Arc<dyn Tts>> {
        if let Some(f) = &self.fake_tts {
            return Some(f.clone());
        }
        if !self.tts_bin.is_file() {
            return None;
        }
        let folder = self.chosen_tts(pool, household_id).await?;
        Some(Arc::new(KokoroCli {
            bin: self.tts_bin.clone(),
            dir: self.kokoro_dir().join(folder),
            threads: self.threads,
            tmp: self.tmp_dir.clone(),
        }))
    }

    /// The voices of the household's Kokoro folder (or the fake's), and the one read-aloud uses.
    fn tts_voices(&self, folder: Option<&str>) -> Vec<Voice> {
        match (&self.fake_tts, folder) {
            (Some(f), _) => f.voices(),
            (None, Some(folder)) => tts::voices_in(&self.kokoro_dir().join(folder)),
            (None, None) => vec![],
        }
    }

    /// The voice to read with: the household's choice when the engine has it, else the default.
    pub async fn voice_for(&self, pool: &Pool, household_id: &str, voices: &[Voice]) -> Option<String> {
        let chosen = config(pool, household_id).await.ok().and_then(|c| c.tts_voice);
        chosen
            .filter(|v| voices.iter().any(|x| &x.id == v))
            .or_else(|| tts::default_voice(voices).map(|v| v.id.clone()))
    }

    /// What Settings → AI → Providers shows (guardians).
    pub async fn status(&self, pool: &Pool, household_id: &str) -> SpeechStatus {
        let models = models::installed(self);
        let chosen = match &self.fake_stt {
            Some(f) => Some(f.model()),
            None => self.chosen_stt(pool, household_id).await,
        };
        let program = self.fake_stt.is_some() || self.whisper_bin.is_file();
        let folders = models::installed_voices(self);
        let tts_chosen = match &self.fake_tts {
            Some(f) => Some(f.model()),
            None => self.chosen_tts(pool, household_id).await,
        };
        let tts_program = self.fake_tts.is_some() || self.tts_bin.is_file();
        let voices = self.tts_voices(tts_chosen.as_deref());
        let voice = self.voice_for(pool, household_id, &voices).await;
        let catalog = models::catalog()
            .into_iter()
            .map(|m| models::CatalogView {
                id: m.id,
                kind: m.kind,
                label: m.label,
                file: m.file,
                approx_bytes: m.approx_bytes,
                host: models::host_of(m.url),
                pinned: m.sha256.is_some(),
                installed: models.iter().any(|i| i.file == m.file),
            })
            .collect();
        let downloading = self.downloads.lock().expect("downloads").values().cloned().collect();
        SpeechStatus {
            stt: EngineStatus {
                engine: "whisper.cpp",
                program,
                ready: program && chosen.is_some(),
                models,
                chosen,
                voices: vec![],
                voice: None,
            },
            tts: EngineStatus {
                engine: "Kokoro",
                program: tts_program,
                ready: tts_program && tts_chosen.is_some(),
                models: folders,
                chosen: tts_chosen,
                voices,
                voice,
            },
            catalog,
            downloading,
            can_download: self.allow_download && !self.hosted,
            can_import: !self.hosted,
        }
    }

    /// Change the household's speech choices (`None` in a field leaves it; `Some(None)` clears it).
    /// Guardians only; a model must be installed, and a voice one of the chosen folder's voices.
    pub async fn configure(&self, pool: &Pool, actor: &Actor, choice: &SpeechChoice) -> CoreResult<()> {
        actor.require_guardian()?;
        if let Some(Some(m)) = &choice.stt_model
            && !models::installed(self).iter().any(|i| &i.file == m)
        {
            return Err(CoreError::invalid("sttModel", "That speech model isn't installed"));
        }
        if let Some(Some(m)) = &choice.tts_model
            && !models::installed_voices(self).iter().any(|i| &i.file == m)
        {
            return Err(CoreError::invalid("ttsModel", "That Kokoro folder isn't installed"));
        }
        let h = &actor.household_id;
        let mut c = config(pool, h).await?;
        if let Some(m) = &choice.stt_model {
            c.stt_model = m.clone();
        }
        if let Some(m) = &choice.tts_model {
            c.tts_model = m.clone();
        }
        if let Some(Some(v)) = &choice.tts_voice {
            let folder = match &self.fake_tts {
                Some(f) => Some(f.model()),
                None => {
                    let installed = models::installed_voices(self);
                    c.tts_model
                        .clone()
                        .filter(|m| installed.iter().any(|i| &i.file == m))
                        .or_else(|| installed.first().map(|i| i.file.clone()))
                }
            };
            let voices = self.tts_voices(folder.as_deref());
            if !voices.iter().any(|x| &x.id == v) {
                return Err(CoreError::invalid("ttsVoice", "That voice isn't in the Kokoro folder"));
            }
        }
        if let Some(v) = &choice.tts_voice {
            c.tts_voice = v.clone();
        }
        crate::settings::set(pool, &config_key(h), &c).await?;
        crate::audit::record(
            pool,
            Some(actor),
            "speech.configure",
            h,
            serde_json::json!({ "sttModel": c.stt_model, "ttsModel": c.tts_model, "ttsVoice": c.tts_voice }),
        )
        .await
    }
}

/// Settings → AI → Providers: speech on this Hearth.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechStatus {
    pub stt: EngineStatus,
    /// Kokoro (S347).
    pub tts: EngineStatus,
    pub catalog: Vec<models::CatalogView>,
    pub downloading: Vec<Progress>,
    pub can_download: bool,
    pub can_import: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatus {
    /// "whisper.cpp" or "Kokoro".
    pub engine: &'static str,
    /// The program was found.
    pub program: bool,
    /// Model files (speech-to-text) or folders (Kokoro).
    pub models: Vec<InstalledModel>,
    pub chosen: Option<String>,
    /// The program and a model are both there.
    pub ready: bool,
    /// Kokoro: the chosen folder's voices (empty for speech-to-text).
    pub voices: Vec<Voice>,
    /// Kokoro: the voice read-aloud uses.
    pub voice: Option<String>,
}
