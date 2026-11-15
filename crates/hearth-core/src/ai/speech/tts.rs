//! Text-to-speech (AI_INTEGRATION §4.3 and §5.8, ADR-147): the [`Tts`] trait and its one engine,
//! Kokoro through sherpa-onnx's `sherpa-onnx-offline-tts`, run once per phrase as a sidecar process
//! on this machine. Without it, the web reads aloud with the device's own on-device voice.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use async_trait::async_trait;
use serde::Serialize;
use tokio::time::Instant;

use super::argv::{argv_text, engine_path, fold};
use super::stt::SpeechError;
use super::tmp::TempFiles;
use super::wav;
use crate::ai::Locality;
use crate::{CoreError, CoreResult};

/// The most characters one call reads (the web splits longer text at sentence ends).
pub const MAX_SPEAK_CHARS: usize = 1_000;
/// The slowest and fastest reading speed.
pub const MIN_SPEED: f32 = 0.7;
pub const MAX_SPEED: f32 = 1.3;
/// The voice used when the household chose none: Kokoro v0.19's `af_sarah`.
pub const DEFAULT_VOICE: &str = "af_sarah";

/// A voice the engine can read with. `id` is Kokoro's speaker name ("af_sarah").
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Voice {
    pub id: String,
    pub label: String,
    /// BCP 47 ("en-US").
    pub lang: String,
}

/// What the engine read: a PCM16 WAV and its length.
#[derive(Clone, PartialEq, Eq)]
pub struct SpeechOut {
    pub wav: Vec<u8>,
    pub audio_ms: u64,
}

impl std::fmt::Debug for SpeechOut {
    /// Only its size: audio never lands in a log line.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpeechOut").field("bytes", &self.wav.len()).field("ms", &self.audio_ms).finish()
    }
}

#[async_trait]
pub trait Tts: Send + Sync {
    /// "Kokoro" (the AI log's label).
    fn engine(&self) -> &'static str;
    /// The model folder's name ("kokoro-en-v0_19").
    fn model(&self) -> String;
    /// Its voices, in speaker-id order.
    fn voices(&self) -> Vec<Voice>;
    fn locality(&self) -> Locality {
        Locality::Local
    }
    /// Read `text` (already [`speakable`]) with `voice` (one of [`Tts::voices`]) at `speed`.
    async fn speak(&self, text: &str, voice: &str, speed: f32, deadline: Instant) -> Result<SpeechOut, SpeechError>;
}

/// Kokoro v0.19's English voices by speaker id (sherpa-onnx's model card). A folder that ships a
/// `voices.txt` (one speaker name per line, in id order) uses that list instead.
pub const KOKORO_EN_VOICES: &[(&str, &str)] = &[
    ("af", "American English · Default"),
    ("af_bella", "American English · Bella"),
    ("af_nicole", "American English · Nicole"),
    ("af_sarah", "American English · Sarah"),
    ("af_sky", "American English · Sky"),
    ("am_adam", "American English · Adam"),
    ("am_michael", "American English · Michael"),
    ("bf_emma", "British English · Emma"),
    ("bf_isabella", "British English · Isabella"),
    ("bm_george", "British English · George"),
    ("bm_lewis", "British English · Lewis"),
];

/// Kokoro names a voice `<language letter><f|m>_<name>`.
fn language_of(id: &str) -> (&'static str, &'static str) {
    match id.chars().next() {
        Some('a') => ("en-US", "American English"),
        Some('b') => ("en-GB", "British English"),
        Some('e') => ("es", "Spanish"),
        Some('f') => ("fr", "French"),
        Some('h') => ("hi", "Hindi"),
        Some('i') => ("it", "Italian"),
        Some('j') => ("ja", "Japanese"),
        Some('p') => ("pt-BR", "Portuguese"),
        Some('z') => ("zh", "Chinese"),
        _ => ("en", "Voice"),
    }
}

fn voice(id: &str, label: Option<&str>) -> Voice {
    let (lang, language) = language_of(id);
    let label = label.map(String::from).unwrap_or_else(|| match id.split_once('_') {
        Some((_, name)) if !name.is_empty() => {
            let mut c = name.chars();
            let name = c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
            format!("{language} · {name}")
        }
        _ => id.to_string(),
    });
    Voice { id: id.to_string(), label, lang: lang.to_string() }
}

/// The v0.19 English voices.
pub fn default_voices() -> Vec<Voice> {
    KOKORO_EN_VOICES.iter().map(|(id, label)| voice(id, Some(label))).collect()
}

/// A speaker name from `voices.txt`: `[A-Za-z0-9_]`, at most 40 characters.
fn valid_voice_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The voices of a Kokoro folder, in speaker-id order: its `voices.txt` if it has one, else the
/// speaker names in its `model.onnx` ([`speakers_in_model`]), else the v0.19 English list.
pub fn voices_in(dir: &Path) -> Vec<Voice> {
    let listed = std::fs::read_to_string(dir.join("voices.txt"))
        .ok()
        .map(|t| t.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect::<Vec<_>>())
        .filter(|named| !named.is_empty() && named.iter().all(|n| valid_voice_id(n)));
    let Some(named) = listed.or_else(|| speakers_in_model(&dir.join("model.onnx"))) else { return default_voices() };
    named.iter().map(|id| voice(id, KOKORO_EN_VOICES.iter().find(|(k, _)| k == id).map(|(_, l)| *l))).collect()
}

/// How far from its end a Kokoro `model.onnx` is searched for its metadata.
const MODEL_TAIL: u64 = 1 << 20;

/// The speaker names a Kokoro `model.onnx` carries in its metadata (`speaker_names`, comma
/// separated, in speaker-id order): v0.19 has 11 (`af` … `bm_lewis`), multi-lang v1.0 has 54
/// (`af_alloy` … `em_santa`, with `af_sarah` at 9). ONNX keeps `metadata_props` at the end of the
/// file, so only its last 1 MB is read: the entry is the protobuf key `speaker_names` followed by its
/// value (field 2, length-delimited). `None` when there is none or a name isn't a voice id.
pub fn speakers_in_model(model: &Path) -> Option<Vec<String>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(model).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(MODEL_TAIL))).ok()?;
    let mut tail = Vec::new();
    f.take(MODEL_TAIL).read_to_end(&mut tail).ok()?;
    const KEY: &[u8] = b"\x0a\x0dspeaker_names\x12";
    let at = tail.windows(KEY.len()).position(|w| w == KEY)? + KEY.len();
    // The value's length: a varint.
    let (mut n, mut shift, mut i) = (0usize, 0u32, at);
    loop {
        let b = *tail.get(i)?;
        n |= usize::from(b & 0x7f).checked_shl(shift)?;
        i += 1;
        if b & 0x80 == 0 {
            break;
        }
        shift += 7;
        if shift > 21 {
            return None;
        }
    }
    let value = std::str::from_utf8(tail.get(i..i.checked_add(n)?)?).ok()?;
    let names: Vec<String> = value.split(',').map(|s| s.trim().to_string()).collect();
    (!names.is_empty() && names.len() <= 500 && names.iter().all(|n| valid_voice_id(n))).then_some(names)
}

/// The voice to use when none is asked for: `af_sarah` if the engine has it, else its first.
pub fn default_voice(voices: &[Voice]) -> Option<&Voice> {
    voices.iter().find(|v| v.id == DEFAULT_VOICE).or_else(|| voices.first())
}

/// Text a voice may read: control characters become spaces, whitespace is collapsed, and a leading
/// run of `-` goes (so the text can never look like an engine option). At most
/// [`MAX_SPEAK_CHARS`] characters; nothing left → Invalid("text", "Nothing to read").
pub fn speakable(text: &str) -> CoreResult<String> {
    let spaced: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let collapsed = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = collapsed.trim_start_matches(|c: char| c == '-' || c.is_whitespace()).to_string();
    if s.is_empty() {
        return Err(CoreError::invalid("text", "Nothing to read"));
    }
    if s.chars().count() > MAX_SPEAK_CHARS {
        return Err(CoreError::invalid("text", "Hearth reads up to 1,000 characters at a time"));
    }
    Ok(s)
}

/// A reading speed Kokoro takes: 0.7 to 1.3 (1 when not a number).
pub fn clamp_speed(speed: f32) -> f32 {
    if speed.is_finite() { speed.clamp(MIN_SPEED, MAX_SPEED) } else { 1.0 }
}

/// The engine's deadline for `chars` characters: 30 s plus 30 ms a character.
pub fn default_deadline(chars: usize) -> std::time::Duration {
    std::time::Duration::from_secs(30) + std::time::Duration::from_millis(30 * chars as u64)
}

/// sherpa-onnx's `sherpa-onnx-offline-tts` with a Kokoro model folder.
#[derive(Debug, Clone)]
pub struct KokoroCli {
    pub bin: PathBuf,
    /// The model folder: `model.onnx`, `voices.bin`, `tokens.txt`, and `espeak-ng-data/` (v0.19 with
    /// sherpa-onnx 1.x) or `lexicon-us-en.txt` (multi-language v1.0, also `dict/`; sherpa-onnx 2).
    pub dir: PathBuf,
    pub threads: u32,
    /// `<data_dir>/speech/tmp`: where the engine writes its WAV while this call runs.
    pub tmp: PathBuf,
}

/// The entries a Kokoro folder has: (name, is a folder). `espeak-ng-data` may be missing when the
/// folder has `lexicon-us-en.txt` (sherpa-onnx 2, see [`KokoroCli::check_dir`]).
pub const KOKORO_PARTS: &[(&str, bool)] =
    &[("model.onnx", false), ("voices.bin", false), ("tokens.txt", false), ("espeak-ng-data", true)];

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn opt(name: &str, value: impl AsRef<std::ffi::OsStr>) -> OsString {
    let mut s = OsString::from(format!("--{name}="));
    s.push(value);
    s
}

impl KokoroCli {
    /// `--kokoro-model=<dir>/model.onnx --kokoro-voices=<dir>/voices.bin --kokoro-tokens=<dir>/tokens.txt
    /// [--kokoro-data-dir=<dir>/espeak-ng-data] [--kokoro-lexicon=<dir>/lexicon-us-en.txt]
    /// [--kokoro-dict-dir=<dir>/dict] --num-threads=<n> --sid=<n> --kokoro-length-scale=<1/speed>
    /// --output-filename=<out> -- <text>`. An array of arguments, never a shell line; the text is one
    /// argument after `--` (the end of options), so it can never be read as an option.
    pub fn args(&self, text: &str, sid: u32, speed: f32, out: &Path) -> Vec<OsString> {
        self.args_with(text, sid, speed, out, &|p: &Path| p.to_path_buf())
    }

    /// [`KokoroCli::args`] with each path passed through `at` (the engine's own view of it). The
    /// folder's entries are looked up on this machine as they are. `--kokoro-data-dir` is given only
    /// when the folder has `espeak-ng-data/` (sherpa-onnx 2 ignores it and reads the lexicon).
    fn args_with(&self, text: &str, sid: u32, speed: f32, out: &Path, at: &dyn Fn(&Path) -> PathBuf) -> Vec<OsString> {
        let d = &self.dir;
        let mut a = vec![
            opt("kokoro-model", at(&d.join("model.onnx"))),
            opt("kokoro-voices", at(&d.join("voices.bin"))),
            opt("kokoro-tokens", at(&d.join("tokens.txt"))),
        ];
        if d.join("espeak-ng-data").is_dir() {
            a.push(opt("kokoro-data-dir", at(&d.join("espeak-ng-data"))));
        }
        if d.join("lexicon-us-en.txt").is_file() {
            a.push(opt("kokoro-lexicon", at(&d.join("lexicon-us-en.txt"))));
        }
        if d.join("dict").is_dir() {
            a.push(opt("kokoro-dict-dir", at(&d.join("dict"))));
        }
        a.push(opt("num-threads", self.threads.max(1).to_string()));
        a.push(opt("sid", sid.to_string()));
        // sherpa-onnx takes the speed as a length scale (1 / speed).
        a.push(opt("kokoro-length-scale", format!("{:.2}", 1.0 / clamp_speed(speed))));
        a.push(opt("output-filename", at(out)));
        a.push("--".into());
        a.push(text.into());
        a
    }

    /// The folder is usable: `model.onnx`, `voices.bin` and `tokens.txt`, and something to turn text
    /// into sounds: `espeak-ng-data/` (what sherpa-onnx 1.x reads) or `lexicon-us-en.txt` (what
    /// sherpa-onnx 2 reads; it no longer uses espeak-ng). The dict is optional.
    pub fn check_dir(dir: &Path) -> CoreResult<()> {
        if !dir.is_dir() {
            return Err(CoreError::invalid("dir", "That isn't a folder on this computer"));
        }
        let lexicon = dir.join("lexicon-us-en.txt").is_file();
        for (name, folder) in KOKORO_PARTS {
            let p = dir.join(name);
            let there = if *folder { p.is_dir() } else { p.is_file() };
            if !there && !(*name == "espeak-ng-data" && lexicon) {
                return Err(CoreError::invalid("dir", format!("That Kokoro folder has no {name}")));
            }
        }
        Ok(())
    }

    /// What the engine is given to read: [`fold`]ed (sherpa-onnx 2's English lexicon has no accented
    /// words), and on Windows ASCII only ([`argv_text`], ADR-175).
    pub fn engine_text(text: &str) -> String {
        argv_text(&fold(text))
    }
}

#[async_trait]
impl Tts for KokoroCli {
    fn engine(&self) -> &'static str {
        "Kokoro"
    }

    fn model(&self) -> String {
        self.dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
    }

    fn voices(&self) -> Vec<Voice> {
        voices_in(&self.dir)
    }

    async fn speak(&self, text: &str, voice: &str, speed: f32, deadline: Instant) -> Result<SpeechOut, SpeechError> {
        if !self.bin.is_file() {
            return Err(SpeechError::NotInstalled("sherpa-onnx-offline-tts".into()));
        }
        if Self::check_dir(&self.dir).is_err() {
            return Err(SpeechError::NotInstalled(self.model()));
        }
        let voices = self.voices();
        let sid = voices.iter().position(|v| v.id == voice).unwrap_or(0) as u32;
        let text = Self::engine_text(text);
        if text.trim().is_empty() {
            return Err(SpeechError::Failed("nothing in the text can be passed to Kokoro".into()));
        }
        // The engine's WAV lives only while this call runs (deleted on drop, on every path).
        let failed = |e: std::io::Error| SpeechError::Failed(e.to_string());
        let cwd = std::path::absolute(&self.tmp).map_err(failed)?;
        let mut tmp = TempFiles::new(&cwd).map_err(|e| SpeechError::Failed(e.to_string()))?;
        let out = tmp.file("wav");
        // The engine runs in the temp folder, so a path Windows can't pass in the ANSI code page goes
        // relative to it (ADR-175).
        let at = |p: &Path| std::path::absolute(p).map(|p| engine_path(&p, &cwd)).unwrap_or_else(|_| p.to_path_buf());
        let mut cmd = tokio::process::Command::new(std::path::absolute(&self.bin).map_err(failed)?);
        cmd.args(self.args_with(&text, sid, speed, &out, &at))
            .current_dir(&cwd)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        let child =
            cmd.spawn().map_err(|e| SpeechError::Failed(format!("sherpa-onnx-offline-tts didn't start: {e}")))?;
        let res = match tokio::time::timeout_at(deadline, child.wait_with_output()).await {
            Err(_) => return Err(SpeechError::Timeout),
            Ok(r) => r.map_err(|e| SpeechError::Failed(e.to_string()))?,
        };
        if !res.status.success() {
            let err = String::from_utf8_lossy(&res.stderr);
            let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("sherpa-onnx-offline-tts failed");
            return Err(SpeechError::Failed(last.chars().take(200).collect()));
        }
        let bytes = std::fs::read(&out).map_err(|_| SpeechError::Failed("Kokoro wrote no audio".into()))?;
        normalize(&bytes)
    }
}

/// An engine's WAV, checked and re-encoded with the plain 44-byte header the browser plays.
pub fn normalize(bytes: &[u8]) -> Result<SpeechOut, SpeechError> {
    let w = wav::read(bytes, "audio").map_err(|_| SpeechError::Failed("Kokoro's audio couldn't be read".into()))?;
    let frames = w.samples.len() as u64 / u64::from(w.channels.max(1));
    let audio_ms = frames * 1000 / u64::from(w.rate.max(1));
    if audio_ms == 0 {
        return Err(SpeechError::Failed("Kokoro's audio was empty".into()));
    }
    Ok(SpeechOut { wav: wav::encode(&w.samples, w.rate, w.channels), audio_ms })
}
