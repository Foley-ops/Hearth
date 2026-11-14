// Writes contract-440hz.wav and fake-ggml.bin (ADR-146).
//
// contract-440hz.wav is the cross-language WAV contract: 0.25 s of a 440 Hz sine at amplitude 0.5,
// 16 kHz, mono, PCM16, with the same 44-byte header and sample rule as the browser encoder
// (`web/src/lib/speech/wav.ts` encodeWav, S348): int = trunc(clamp(x, -1, 1) * 32767).
// Rust `ai::speech::wav::read` and the web encoder are both tested against it.
//
// fake-ggml.bin is the ggml magic ("lmgg") followed by 60 bytes: a stand-in model for the download
// and import tests. It is not a model.
//
// Run: node fixtures/speech/make-contract.mjs
import { writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));

export function encodeWav(samples, rate) {
  const data = samples.length * 2;
  const buf = new ArrayBuffer(44 + data);
  const v = new DataView(buf);
  const text = (at, s) => [...s].forEach((c, i) => v.setUint8(at + i, c.charCodeAt(0)));
  text(0, 'RIFF');
  v.setUint32(4, 36 + data, true);
  text(8, 'WAVE');
  text(12, 'fmt ');
  v.setUint32(16, 16, true);
  v.setUint16(20, 1, true); // PCM
  v.setUint16(22, 1, true); // mono
  v.setUint32(24, rate, true);
  v.setUint32(28, rate * 2, true);
  v.setUint16(32, 2, true);
  v.setUint16(34, 16, true);
  text(36, 'data');
  v.setUint32(40, data, true);
  samples.forEach((x, i) => v.setInt16(44 + i * 2, Math.trunc(Math.max(-1, Math.min(1, x)) * 32767), true));
  return new Uint8Array(buf);
}

const rate = 16000;
const sine = Array.from({ length: rate / 4 }, (_, i) => 0.5 * Math.sin((2 * Math.PI * 440 * i) / rate));
writeFileSync(join(here, 'contract-440hz.wav'), encodeWav(sine, rate));

const ggml = new Uint8Array(64);
ggml.set([0x6c, 0x6d, 0x67, 0x67]); // "lmgg"
for (let i = 4; i < 64; i++) ggml[i] = i;
writeFileSync(join(here, 'fake-ggml.bin'), ggml);
