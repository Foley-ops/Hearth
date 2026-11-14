import { t } from '../../i18n';

/** What the speech engines take (ADR-146): 16 kHz mono PCM16 WAV, converted here in the browser,
 * because the server has no WebM/Opus or AAC decoder. The server checks it again. */
export const SPEECH_RATE = 16_000;
/** The longest narration Hearth transcribes (the server's `NARRATION_MAX_MS`). */
export const NARRATION_MAX_MS = 5 * 60_000;
/** The longest voice log (the server's `VOICE_LOG_MAX_MS`). */
export const VOICE_LOG_MAX_MS = 2 * 60_000;

export type SpeechAudioProblem = 'unreadable' | 'tooLong' | 'empty';

/** A recording this browser can't turn into speech input. Its message is ready to show. */
export class SpeechAudioError extends Error {
  readonly kind: SpeechAudioProblem;
  constructor(kind: SpeechAudioProblem, maxMs = NARRATION_MAX_MS) {
    super(
      kind === 'unreadable'
        ? t('review.recordingUnreadable')
        : kind === 'empty'
          ? t('review.recordingEmpty')
          : t('review.recordingTooLong', { minutes: Math.round(maxMs / 60_000) }),
    );
    this.name = 'SpeechAudioError';
    this.kind = kind;
  }
}

/** Samples (−1…1) → a PCM16 little-endian WAV with the same 44-byte header the server writes.
 * Each sample is `trunc(clamp(x, −1, 1) × 32767)`, the rule `fixtures/speech/contract-440hz.wav`
 * was made with. */
export function encodeWav(samples: ArrayLike<number>, rate: number): Blob {
  const data = samples.length * 2;
  const buf = new ArrayBuffer(44 + data);
  const v = new DataView(buf);
  const ascii = (at: number, s: string) => [...s].forEach((c, i) => v.setUint8(at + i, c.charCodeAt(0)));
  ascii(0, 'RIFF');
  v.setUint32(4, 36 + data, true);
  ascii(8, 'WAVEfmt ');
  v.setUint32(16, 16, true);
  v.setUint16(20, 1, true);
  v.setUint16(22, 1, true);
  v.setUint32(24, rate, true);
  v.setUint32(28, rate * 2, true);
  v.setUint16(32, 2, true);
  v.setUint16(34, 16, true);
  ascii(36, 'data');
  v.setUint32(40, data, true);
  for (let i = 0; i < samples.length; i++) {
    const x = Math.max(-1, Math.min(1, samples[i]));
    v.setInt16(44 + 2 * i, Math.trunc(x * 32767), true);
  }
  return new Blob([buf], { type: 'audio/wav' });
}

/** Linear resampling of one channel to 16 kHz (when OfflineAudioContext can't, older Safari). */
export function resample(input: Float32Array, from: number, to = SPEECH_RATE): Float32Array {
  if (from === to || input.length === 0) return input;
  const n = Math.round((input.length * to) / from);
  const out = new Float32Array(n);
  const step = from / to;
  const last = input.length - 1;
  for (let i = 0; i < n; i++) {
    const pos = i * step;
    const j = Math.min(Math.floor(pos), last);
    const frac = pos - j;
    out[i] = input[j] + (input[Math.min(j + 1, last)] - input[j]) * frac;
  }
  return out;
}

type AudioCtor = new () => AudioContext;

function decode(ctx: AudioContext, buf: ArrayBuffer): Promise<AudioBuffer> {
  // The promise form, with the callback form for older Safari.
  return new Promise((resolve, reject) => {
    try {
      const p = ctx.decodeAudioData(buf, resolve, reject) as Promise<AudioBuffer> | undefined;
      if (p && typeof p.then === 'function') p.then(resolve, reject);
    } catch (e) {
      reject(e);
    }
  });
}

/** A blob's bytes (`Blob.arrayBuffer`, or FileReader where a browser lacks it). */
export function bytesOf(b: Blob): Promise<ArrayBuffer> {
  if (typeof b.arrayBuffer === 'function') return b.arrayBuffer();
  return new Promise((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(r.result as ArrayBuffer);
    r.onerror = () => reject(r.error);
    r.readAsArrayBuffer(b);
  });
}

/** Any recording this browser can play → 16 kHz mono WAV (ADR-146): decode it, then render it at
 * 16 kHz with an OfflineAudioContext (or resample in JS where that fails). Never sends a 44.1 or
 * 48 kHz WAV. Throws `SpeechAudioError`. */
export async function toSpeechWav(blob: Blob, maxMs: number): Promise<Blob> {
  const w = window as unknown as { AudioContext?: AudioCtor; webkitAudioContext?: AudioCtor };
  const Ctor = w.AudioContext ?? w.webkitAudioContext;
  if (!Ctor) throw new SpeechAudioError('unreadable', maxMs);
  const bytes = await bytesOf(blob);
  if (bytes.byteLength === 0) throw new SpeechAudioError('empty', maxMs);
  let decoded: AudioBuffer;
  const ctx = new Ctor();
  try {
    decoded = await decode(ctx, bytes.slice(0));
  } catch {
    throw new SpeechAudioError('unreadable', maxMs);
  } finally {
    void ctx.close?.();
  }
  if (decoded.length === 0 || decoded.duration === 0) throw new SpeechAudioError('empty', maxMs);
  if (decoded.duration * 1000 > maxMs) throw new SpeechAudioError('tooLong', maxMs);
  let samples: Float32Array;
  try {
    const off = new OfflineAudioContext(1, Math.ceil(decoded.duration * SPEECH_RATE), SPEECH_RATE);
    const src = off.createBufferSource();
    src.buffer = decoded;
    src.connect(off.destination);
    src.start(0);
    samples = (await off.startRendering()).getChannelData(0);
  } catch {
    samples = resample(decoded.getChannelData(0), decoded.sampleRate);
  }
  return encodeWav(samples, SPEECH_RATE);
}

/** A blob's bytes as base64 (no `data:` prefix). */
export async function blobToBase64(b: Blob): Promise<string> {
  const bytes = new Uint8Array(await bytesOf(b));
  let s = '';
  for (let i = 0; i < bytes.length; i += 0x8000) {
    s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return btoa(s);
}

/** Fetch a recording the page already plays (an attachment) and convert it for speech-to-text:
 * base64 of its 16 kHz WAV. */
export async function attachmentForSpeech(url: string, maxMs: number): Promise<string> {
  let blob: Blob;
  try {
    const r = await fetch(url, { credentials: 'same-origin' });
    if (!r.ok) throw new Error(String(r.status));
    blob = await r.blob();
  } catch {
    throw new SpeechAudioError('unreadable', maxMs);
  }
  return blobToBase64(await toSpeechWav(blob, maxMs));
}
