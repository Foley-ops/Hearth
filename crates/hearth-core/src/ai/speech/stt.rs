//! Speech-to-text (AI_INTEGRATION §4.3, ADR-146): the [`Stt`] trait and its one engine,
//! whisper.cpp's `whisper-cli`, run once per job as a sidecar process on this machine.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use async_trait::async_trait;
use serde::Serialize;
use tokio::time::Instant;

use super::argv::engine_path;
use super::tmp::TempFiles;
use super::wav::Pcm16k;
use crate::ai::Locality;

/// whisper's initial prompt: at most this many words and characters.
pub const MAX_VOCAB_WORDS: usize = 30;
pub const MAX_PROMPT_CHARS: usize = 200;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SttOptions {
    /// "en", or None for the model's own detection ("auto"). An `.en` model always gets "en".
    pub language: Option<String>,
    /// Words to spell right (first names, course and book titles), passed as whisper's initial
    /// prompt. It stays on this machine: the engine is local. At most 30 words or 200 characters.
    pub vocabulary: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
    pub from_ms: u64,
    pub to_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Transcript {
    pub text: String,
    pub segments: Vec<Segment>,
    pub language: Option<String>,
    pub audio_ms: u64,
}

impl Transcript {
    /// One segment holding all of `text` (fakes and engines without timings).
    pub fn plain(text: &str, audio_ms: u64) -> Self {
        let text = text.trim().to_string();
        let segments =
            if text.is_empty() { vec![] } else { vec![Segment { from_ms: 0, to_ms: audio_ms, text: text.clone() }] };
        Transcript { text, segments, language: None, audio_ms }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SpeechError {
    #[error("not installed: {0}")]
    NotInstalled(String),
    #[error("timed out")]
    Timeout,
    #[error("{0}")]
    Failed(String),
}

impl SpeechError {
    /// `ai_call_log.outcome`.
    pub fn outcome(&self) -> &'static str {
        match self {
            SpeechError::NotInstalled(_) => "denied_no_speech",
            SpeechError::Timeout => "timeout",
            SpeechError::Failed(_) => "speech_failed",
        }
    }
}

#[async_trait]
pub trait Stt: Send + Sync {
    /// "whisper.cpp" (the AI log's label and the provenance's provider).
    fn engine(&self) -> &'static str;
    /// The model in use ("ggml-base.en.bin").
    fn model(&self) -> String;
    fn locality(&self) -> Locality {
        Locality::Local
    }
    async fn transcribe(&self, audio: &Pcm16k, o: &SttOptions, deadline: Instant) -> Result<Transcript, SpeechError>;
}

/// whisper.cpp's `whisper-cli`.
#[derive(Debug, Clone)]
pub struct WhisperCli {
    pub bin: PathBuf,
    pub model: PathBuf,
    pub threads: u32,
    /// `<data_dir>/speech/tmp`: where the recording is written while the engine reads it.
    pub tmp: PathBuf,
}

/// Windows: run without a console window.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// whisper's initial prompt from the vocabulary: whole words only, at most 30, within 200 characters.
pub fn prompt_of(vocabulary: &[String]) -> Option<String> {
    let mut out = String::new();
    for w in vocabulary.iter().take(MAX_VOCAB_WORDS) {
        let w: String = w.chars().filter(|c| !c.is_control()).collect::<String>().trim().to_string();
        if w.is_empty() {
            continue;
        }
        let next = if out.is_empty() { w } else { format!("{out}, {w}") };
        if next.chars().count() > MAX_PROMPT_CHARS {
            break;
        }
        out = next;
    }
    (!out.is_empty()).then_some(out)
}

impl WhisperCli {
    /// An English-only model (`ggml-base.en.bin`) always gets "en".
    fn english_only(&self) -> bool {
        self.model.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.contains(".en."))
    }

    /// Exactly: `-m <model> -f <wav> -of <out base> -oj -np -t <threads> -l <en|auto> [--prompt <vocab>]`.
    /// An array of arguments, never a shell line.
    pub fn args(&self, wav: &Path, out_base: &Path, o: &SttOptions) -> Vec<OsString> {
        let lang = if self.english_only() {
            "en".to_string()
        } else {
            o.language
                .clone()
                .filter(|l| l.len() <= 8 && l.chars().all(|c| c.is_ascii_alphabetic()))
                .unwrap_or("auto".into())
        };
        let mut a: Vec<OsString> = vec![
            "-m".into(),
            self.model.clone().into(),
            "-f".into(),
            wav.into(),
            "-of".into(),
            out_base.into(),
            "-oj".into(),
            "-np".into(),
            "-t".into(),
            self.threads.max(1).to_string().into(),
            "-l".into(),
            lang.into(),
        ];
        // On Windows the prompt must survive the ANSI command line (ADR-175): "Zoë" → "Zoe", and a
        // word with nothing ASCII left is dropped.
        let vocabulary: Vec<String> = o.vocabulary.iter().map(|w| super::argv::argv_text(w)).collect();
        if let Some(p) = prompt_of(&vocabulary) {
            a.push("--prompt".into());
            a.push(p.into());
        }
        a
    }

    /// whisper.cpp's `-oj` output → [`Transcript`]: `transcription[].text` cleaned, trimmed and
    /// joined with single spaces; `offsets.{from,to}` in ms; `result.language`.
    pub fn parse_output(json: &str, audio_ms: u64) -> Result<Transcript, SpeechError> {
        let unreadable = || SpeechError::Failed("whisper.cpp's output couldn't be read".into());
        let v: serde_json::Value = serde_json::from_str(json).map_err(|_| unreadable())?;
        let items = v.get("transcription").and_then(|t| t.as_array()).ok_or_else(unreadable)?;
        let mut segments = vec![];
        for it in items {
            let text = clean(it.get("text").and_then(|t| t.as_str()).ok_or_else(unreadable)?);
            if text.is_empty() {
                continue;
            }
            let at = |k: &str| it.pointer(&format!("/offsets/{k}")).and_then(|x| x.as_u64()).unwrap_or(0);
            segments.push(Segment { from_ms: at("from"), to_ms: at("to"), text });
        }
        let text = segments.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" ");
        let language = v.pointer("/result/language").and_then(|l| l.as_str()).map(String::from);
        Ok(Transcript { text, segments, language, audio_ms })
    }
}

static MARKERS: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"\[[^\]]{1,30}\]|\((?i:music|applause|silence|inaudible|laughs?|noise)\)").expect("markers")
});

/// Drop whisper's non-speech markers (`[BLANK_AUDIO]`, `[MUSIC]`, `(music)`, `(silence)`,
/// `(inaudible)`, `[ Silence ]`, …) and collapse the whitespace left behind.
pub fn clean(text: &str) -> String {
    MARKERS.replace_all(text, " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

#[async_trait]
impl Stt for WhisperCli {
    fn engine(&self) -> &'static str {
        "whisper.cpp"
    }

    fn model(&self) -> String {
        self.model.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
    }

    async fn transcribe(&self, audio: &Pcm16k, o: &SttOptions, deadline: Instant) -> Result<Transcript, SpeechError> {
        if !self.bin.is_file() {
            return Err(SpeechError::NotInstalled("whisper-cli".into()));
        }
        if !self.model.is_file() {
            return Err(SpeechError::NotInstalled(self.model()));
        }
        // The recording and whisper's answer live only while this call runs (deleted on drop, on
        // every path, including a Stop that drops this future).
        let failed = |e: std::io::Error| SpeechError::Failed(e.to_string());
        let cwd = std::path::absolute(&self.tmp).map_err(failed)?;
        let mut tmp = TempFiles::new(&cwd).map_err(|e| SpeechError::Failed(e.to_string()))?;
        let wav = tmp.file("wav");
        let json = tmp.file("json");
        let base = tmp.base();
        std::fs::write(&wav, audio.to_wav()).map_err(|e| SpeechError::Failed(e.to_string()))?;
        // The engine runs in the temp folder, so a path Windows can't pass in the ANSI code page goes
        // relative to it (ADR-175).
        let at = |p: &Path| std::path::absolute(p).map(|p| engine_path(&p, &cwd)).map_err(failed);
        let view = WhisperCli { model: at(&self.model)?, ..self.clone() };
        let mut cmd = tokio::process::Command::new(std::path::absolute(&self.bin).map_err(failed)?);
        cmd.args(view.args(&at(&wav)?, &at(&base)?, o))
            .current_dir(&cwd)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        let child = cmd.spawn().map_err(|e| SpeechError::Failed(format!("whisper-cli didn't start: {e}")))?;
        let out = match tokio::time::timeout_at(deadline, child.wait_with_output()).await {
            Err(_) => return Err(SpeechError::Timeout),
            Ok(r) => r.map_err(|e| SpeechError::Failed(e.to_string()))?,
        };
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("whisper-cli failed");
            return Err(SpeechError::Failed(last.chars().take(200).collect()));
        }
        let text =
            std::fs::read_to_string(&json).map_err(|_| SpeechError::Failed("whisper-cli wrote no answer".into()))?;
        Self::parse_output(&text, audio.duration_ms())
    }
}
