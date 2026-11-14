//! Fake speech engines for tests in every crate (`SpeechEngines::fake`). Nothing here runs a
//! program or reads a model; `engine()` is "whisper.cpp" (`FakeStt`) or "Kokoro" (`FakeTts`) and
//! `model()` "fake-stt" or "fake-tts", so the AI log looks as it would with the real engines.

use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use tokio::time::Instant;

use super::stt::{SpeechError, Stt, SttOptions, Transcript};
use super::tts::{SpeechOut, Tts, Voice, default_voices, normalize};
use super::wav::{self, Pcm16k};

/// Speech-to-text answers by fixture recording or from a queue.
#[derive(Default)]
pub struct FakeStt {
    replies: Mutex<VecDeque<Result<String, String>>>,
    by_hash: BTreeMap<String, String>,
    /// Every call: the recording's hash and the options.
    pub seen: Mutex<Vec<(String, SttOptions)>>,
    delay: Option<Duration>,
    in_flight: AtomicUsize,
    /// The most calls that ever ran at once.
    pub max_in_flight: AtomicUsize,
}

impl FakeStt {
    pub fn new() -> Self {
        Self::default()
    }

    /// Transcripts by fixture: reads `<dir>/transcripts.json` (`{"<file>": "<text>"}`) and keys each
    /// text by the SHA-256 of that file's 16 kHz samples. A recording that isn't a fixture fails
    /// loudly unless a reply is queued.
    pub fn from_fixtures(dir: &Path) -> Self {
        let text = std::fs::read_to_string(dir.join("transcripts.json")).expect("fixtures/speech/transcripts.json");
        let map: BTreeMap<String, String> = serde_json::from_str(&text).expect("transcripts.json");
        let by_hash = map
            .into_iter()
            .map(|(file, said)| {
                let bytes = std::fs::read(dir.join(&file)).unwrap_or_else(|_| panic!("fixtures/speech/{file}"));
                let pcm = wav::to_speech_input(&wav::read(&bytes, "audio").expect("fixture WAV"));
                (pcm.sha256(), said)
            })
            .collect();
        FakeStt { by_hash, ..Self::default() }
    }

    /// Queue a reply (the last one repeats).
    pub fn on(self, text: &str) -> Self {
        self.replies.lock().expect("replies").push_back(Ok(text.to_string()));
        self
    }

    /// Queue a failure (the engine exits non-zero).
    pub fn failing(self, msg: &str) -> Self {
        self.replies.lock().expect("replies").push_back(Err(msg.to_string()));
        self
    }

    /// Take this long per call (timeout and cancel tests).
    pub fn slow(mut self, d: Duration) -> Self {
        self.delay = Some(d);
        self
    }

    pub fn calls(&self) -> usize {
        self.seen.lock().expect("seen").len()
    }

    fn reply(&self, audio: &Pcm16k) -> Result<String, String> {
        let mut q = self.replies.lock().expect("replies");
        if q.len() > 1 {
            return q.pop_front().expect("reply");
        }
        if let Some(r) = q.front() {
            return r.clone();
        }
        self.by_hash
            .get(&audio.sha256())
            .cloned()
            .ok_or_else(|| "FakeStt: this recording is not a fixture and no reply is queued".to_string())
    }
}

struct Flight<'a>(&'a AtomicUsize);

impl Drop for Flight<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

#[async_trait]
impl Stt for FakeStt {
    fn engine(&self) -> &'static str {
        "whisper.cpp"
    }

    fn model(&self) -> String {
        "fake-stt".into()
    }

    async fn transcribe(&self, audio: &Pcm16k, o: &SttOptions, deadline: Instant) -> Result<Transcript, SpeechError> {
        self.seen.lock().expect("seen").push((audio.sha256(), o.clone()));
        let now = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_in_flight.fetch_max(now, Ordering::SeqCst);
        let _flight = Flight(&self.in_flight);
        if let Some(d) = self.delay
            && tokio::time::timeout_at(deadline, tokio::time::sleep(d)).await.is_err()
        {
            return Err(SpeechError::Timeout);
        }
        match self.reply(audio) {
            Ok(text) => Ok(Transcript::plain(&text, audio.duration_ms())),
            Err(e) => Err(SpeechError::Failed(e)),
        }
    }
}

/// Text-to-speech that reads nothing aloud: every call answers a 24 kHz sine WAV, 60 ms per
/// character, so a reply is a valid WAV whose length follows the text. `engine()` is "Kokoro" and
/// `model()` "fake-tts".
#[derive(Default)]
pub struct FakeTts {
    /// Every call: the text and the voice.
    pub seen: Mutex<Vec<(String, String)>>,
    fail: Option<String>,
    delay: Option<Duration>,
}

impl FakeTts {
    pub fn new() -> Self {
        Self::default()
    }

    /// Every call fails (the engine exits non-zero).
    pub fn failing(mut self, msg: &str) -> Self {
        self.fail = Some(msg.to_string());
        self
    }

    /// Take this long per call (timeout tests).
    pub fn slow(mut self, d: Duration) -> Self {
        self.delay = Some(d);
        self
    }

    pub fn calls(&self) -> usize {
        self.seen.lock().expect("seen").len()
    }

    /// The WAV a call for `text` answers.
    pub fn wav_for(text: &str) -> Vec<u8> {
        const RATE: u32 = 24_000;
        let n = text.chars().count() as u64 * 60 * u64::from(RATE) / 1000;
        let samples: Vec<i16> = (0..n)
            .map(|i| {
                let x = 0.3 * (2.0 * std::f64::consts::PI * 440.0 * i as f64 / f64::from(RATE)).sin();
                (x * 32767.0).trunc() as i16
            })
            .collect();
        wav::encode(&samples, RATE, 1)
    }
}

#[async_trait]
impl Tts for FakeTts {
    fn engine(&self) -> &'static str {
        "Kokoro"
    }

    fn model(&self) -> String {
        "fake-tts".into()
    }

    fn voices(&self) -> Vec<Voice> {
        default_voices()
    }

    async fn speak(&self, text: &str, voice: &str, _speed: f32, deadline: Instant) -> Result<SpeechOut, SpeechError> {
        self.seen.lock().expect("seen").push((text.to_string(), voice.to_string()));
        if let Some(d) = self.delay
            && tokio::time::timeout_at(deadline, tokio::time::sleep(d)).await.is_err()
        {
            return Err(SpeechError::Timeout);
        }
        if let Some(e) = &self.fail {
            return Err(SpeechError::Failed(e.clone()));
        }
        normalize(&Self::wav_for(text))
    }
}
