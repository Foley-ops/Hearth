//! WAV in and out (ADR-146). Speech engines take 16 kHz mono PCM16; the browser converts recordings
//! to that, and this reader also accepts 8–48 kHz, 1–2 channel, 16-bit PCM WAVs, which it down-mixes
//! and resamples. Nothing here needs a decoder crate: the format is read by hand.

use sha2::Digest;

use crate::{CoreError, CoreResult};

/// What every speech-to-text engine takes.
pub const RATE: u32 = 16_000;
/// Shorter than this is "empty".
pub const MIN_MS: u64 = 300;
/// Silent: RMS and peak both below these (of 32,767).
pub const SILENT_RMS: f64 = 120.0;
pub const SILENT_PEAK: i32 = 600;

const UNREADABLE: &str = "Hearth reads 16-bit PCM WAV recordings";

/// A PCM WAV as read: any of 8–48 kHz, 16-bit, 1–2 channels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wav {
    pub rate: u32,
    pub channels: u16,
    /// Interleaved.
    pub samples: Vec<i16>,
}

/// What every speech-to-text engine takes: 16 kHz, mono, 16-bit.
#[derive(Clone, PartialEq, Eq)]
pub struct Pcm16k {
    samples: Vec<i16>,
}

impl std::fmt::Debug for Pcm16k {
    /// Only its length: audio never lands in a panic message or a log line.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pcm16k").field("ms", &self.duration_ms()).field("samples", &self.samples.len()).finish()
    }
}

impl Pcm16k {
    /// 16 kHz mono samples as they are.
    pub fn from_samples(samples: Vec<i16>) -> Self {
        Pcm16k { samples }
    }

    pub fn samples(&self) -> &[i16] {
        &self.samples
    }

    pub fn duration_ms(&self) -> u64 {
        self.samples.len() as u64 * 1000 / u64::from(RATE)
    }

    /// As a WAV file, for an engine that reads one.
    pub fn to_wav(&self) -> Vec<u8> {
        encode(&self.samples, RATE, 1)
    }

    /// SHA-256 over the little-endian samples (what `FakeStt` and the provenance key on).
    pub fn sha256(&self) -> String {
        let mut h = sha2::Sha256::new();
        for s in &self.samples {
            h.update(s.to_le_bytes());
        }
        hex::encode(h.finalize())
    }

    /// Nothing to hear: RMS below 120 and peak below 600, computed in code.
    pub fn is_silent(&self) -> bool {
        if self.samples.is_empty() {
            return true;
        }
        let peak = self.samples.iter().map(|s| i32::from(*s).abs()).max().unwrap_or(0);
        let sum: f64 = self.samples.iter().map(|s| f64::from(*s) * f64::from(*s)).sum();
        let rms = (sum / self.samples.len() as f64).sqrt();
        rms < SILENT_RMS && peak < SILENT_PEAK
    }
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// The tail of KSDATAFORMAT_SUBTYPE_PCM, after its first two bytes (`01 00`).
const PCM_GUID_TAIL: [u8; 14] = [0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71];

/// RIFF/WAVE with fmt PCM (1), or WAVE_FORMAT_EXTENSIBLE with the PCM subformat GUID; 16-bit only.
/// Skips unknown chunks (LIST, fact); tolerates an odd-size pad byte; refuses a data chunk that runs
/// past the end.
pub fn read(bytes: &[u8], field: &str) -> CoreResult<Wav> {
    let bad = || CoreError::invalid(field, UNREADABLE);
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(bad());
    }
    let mut at = 12;
    let mut fmt: Option<(u32, u16)> = None;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32_at(bytes, at + 4) as usize;
        let body = at + 8;
        let end = body.checked_add(size).ok_or_else(bad)?;
        match id {
            b"fmt " => {
                if size < 16 || end > bytes.len() {
                    return Err(bad());
                }
                let tag = u16_at(bytes, body);
                let channels = u16_at(bytes, body + 2);
                let rate = u32_at(bytes, body + 4);
                let bits = u16_at(bytes, body + 14);
                let pcm = match tag {
                    1 => true,
                    0xFFFE => {
                        size >= 40 && u16_at(bytes, body + 24) == 1 && bytes[body + 26..body + 40] == PCM_GUID_TAIL
                    }
                    _ => false,
                };
                if !pcm || bits != 16 || !(1..=2).contains(&channels) || !(8_000..=48_000).contains(&rate) {
                    return Err(bad());
                }
                fmt = Some((rate, channels));
            }
            b"data" => {
                let (rate, channels) = fmt.ok_or_else(bad)?;
                if end > bytes.len() {
                    return Err(bad());
                }
                let frames = size / (2 * channels as usize);
                let n = frames * channels as usize;
                let samples =
                    (0..n).map(|i| i16::from_le_bytes([bytes[body + 2 * i], bytes[body + 2 * i + 1]])).collect();
                return Ok(Wav { rate, channels, samples });
            }
            _ => {}
        }
        // Chunks are word-aligned: an odd size is followed by a pad byte.
        at = end + (size & 1);
    }
    Err(bad())
}

/// Down-mix (average) and linear-resample to 16 kHz.
pub fn to_speech_input(w: &Wav) -> Pcm16k {
    let ch = usize::from(w.channels.max(1));
    let mono: Vec<i16> =
        w.samples.chunks_exact(ch).map(|f| (f.iter().map(|s| i32::from(*s)).sum::<i32>() / ch as i32) as i16).collect();
    if w.rate == RATE || mono.is_empty() {
        return Pcm16k { samples: mono };
    }
    let out_len = ((mono.len() as u64 * u64::from(RATE) + u64::from(w.rate) / 2) / u64::from(w.rate)) as usize;
    let step = f64::from(w.rate) / f64::from(RATE);
    let last = mono.len() - 1;
    let samples = (0..out_len)
        .map(|i| {
            let pos = i as f64 * step;
            let j = (pos.floor() as usize).min(last);
            let frac = pos - j as f64;
            let (a, b) = (f64::from(mono[j]), f64::from(mono[(j + 1).min(last)]));
            (a + (b - a) * frac).round().clamp(-32768.0, 32767.0) as i16
        })
        .collect();
    Pcm16k { samples }
}

/// A PCM16 WAV file (44-byte header), the same layout the browser encoder writes.
pub fn encode(samples: &[i16], rate: u32, channels: u16) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + data as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&channels.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 2 * u32::from(channels)).to_le_bytes());
    b.extend_from_slice(&(2 * channels).to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        b.extend_from_slice(&s.to_le_bytes());
    }
    b
}

/// "1 minute", "5 minutes", "45 seconds".
fn length_words(ms: u64) -> String {
    match (ms / 60_000, ms % 60_000) {
        (1, 0) => "1 minute".into(),
        (n, 0) if n > 1 => format!("{n} minutes"),
        _ if ms / 1000 == 1 => "1 second".into(),
        _ => format!("{} seconds", ms / 1000),
    }
}

/// Read a recording for an engine, refusing in code what no engine should get: unreadable, empty
/// (under 300 ms), longer than `max_ms`, or silent.
pub fn speech_input(bytes: &[u8], field: &str, max_ms: u64) -> CoreResult<Pcm16k> {
    let pcm = to_speech_input(&read(bytes, field)?);
    let ms = pcm.duration_ms();
    if ms < MIN_MS {
        return Err(CoreError::invalid(field, "The recording is empty"));
    }
    if ms > max_ms {
        return Err(CoreError::invalid(
            field,
            format!("Hearth transcribes recordings up to {} long", length_words(max_ms)),
        ));
    }
    if pcm.is_silent() {
        return Err(CoreError::invalid(field, "Hearth couldn't hear anything in the recording"));
    }
    Ok(pcm)
}
