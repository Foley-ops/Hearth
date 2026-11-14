//! Recordings for speech features (S348; dictation reuses it in S352): the browser converts a
//! recording to 16 kHz mono PCM16 WAV (ADR-146) and sends it as base64 in the request. It is checked
//! here in code (size, WAV, length, silence) before any engine runs, held in memory for the run, and
//! never stored: the engine reads it from a temp file that is deleted when the call ends.

use base64::Engine;
use hearth_core::ai::speech::{Pcm16k, wav};
use hearth_core::{CoreError, CoreResult};

/// The base64 text of a recording is refused before decoding past this length (about 10 minutes of
/// 16 kHz WAV; well under `ai.run`'s body limit).
pub const MAX_AUDIO_B64: usize = 26_000_000;
/// The longest narration Hearth transcribes.
pub const NARRATION_MAX_MS: u64 = 5 * 60_000;
/// The longest voice log.
pub const VOICE_LOG_MAX_MS: u64 = 2 * 60_000;
/// The longest dictation clip (S352; S355's voice typing too).
pub const DICTATION_MAX_MS: u64 = 60_000;

/// A recording sent inline as base64 (never stored) → its checked 16 kHz samples: the length cap,
/// then the decode, then `wav::speech_input` (a readable PCM WAV, not empty, at most `max_ms`, not
/// silent). `field` names the request field in errors.
pub fn from_base64(s: &str, field: &str, max_ms: u64) -> CoreResult<Pcm16k> {
    let s = s.trim();
    if s.is_empty() {
        return Err(CoreError::invalid(field, "The recording is empty"));
    }
    if s.len() > MAX_AUDIO_B64 {
        return Err(CoreError::invalid(field, "This recording is too long for Hearth to turn into text"));
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(s)
        .map_err(|_| CoreError::invalid(field, "The recording could not be read"))?;
    wav::speech_input(&bytes, field, max_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    fn tone(ms: u64) -> Vec<u8> {
        let n = ms * 16;
        let samples: Vec<i16> = (0..n).map(|i| if (i / 20) % 2 == 0 { 8000 } else { -8000 }).collect();
        wav::encode(&samples, 16_000, 1)
    }

    /// Only a readable WAV of a sendable length with something to hear gets through, and every
    /// refusal names the request's field.
    #[test]
    fn only_checked_recordings_get_through() {
        let fixture = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/speech/narration-river.wav"),
        )
        .unwrap();
        let pcm = from_base64(&b64(&fixture), "audio", NARRATION_MAX_MS).unwrap();
        assert!(pcm.duration_ms() > 5000, "{pcm:?}");

        let silent = wav::encode(&vec![0i16; 32_000], 16_000, 1);
        let six_minutes = tone(6 * 60_000);
        let cases: [(String, &str); 6] = [
            (String::new(), "empty"),
            ("not base64!".into(), "could not be read"),
            (b64(b"plain words, not a recording"), "16-bit PCM WAV"),
            (b64(&silent), "couldn't hear anything"),
            (b64(&six_minutes), "up to 5 minutes"),
            ("A".repeat(MAX_AUDIO_B64 + 4), "too long"),
        ];
        for (input, words) in cases {
            let e = from_base64(&input, "audio", NARRATION_MAX_MS).unwrap_err();
            assert!(
                matches!(&e, CoreError::Invalid { field, message } if field == "audio" && message.contains(words)),
                "{words}: {e:?}"
            );
        }
        let e = from_base64(&b64(&tone(3 * 60_000)), "audio", VOICE_LOG_MAX_MS).unwrap_err();
        assert!(e.to_string().contains("up to 2 minutes"), "{e}");
    }
}
