//! Fake speech engines for tests in every crate (`SpeechEngines::fake`). Nothing here runs a
//! program or reads a model; `engine()` is "whisper.cpp" and `model()` "fake-stt", so the AI log
//! looks as it would with the real engine.

use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use tokio::time::Instant;

use super::stt::{SpeechError, Stt, SttOptions, Transcript};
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
