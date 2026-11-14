import { afterEach, expect, test, vi } from 'vitest';
import { blobToBase64, bytesOf, encodeWav, resample, SpeechAudioError, toSpeechWav } from './wav';

afterEach(() => vi.unstubAllGlobals());

/** `fixtures/speech/contract-440hz.wav`, read from disk (the app's types don't include node). */
async function contract(): Promise<Uint8Array> {
  const fs = await import(/* @vite-ignore */ 'node:' + 'fs');
  // Tests run from web/ (`npm --prefix web test`).
  const cwd = (globalThis as unknown as { process: { cwd(): string } }).process.cwd();
  return new Uint8Array(fs.readFileSync(`${cwd}/../fixtures/speech/contract-440hz.wav`));
}

/** A decoded recording, as Web Audio would give it. */
function buffer(seconds: number, rate = 48_000) {
  const n = Math.round(seconds * rate);
  const data = new Float32Array(n).map((_, i) => 0.25 * Math.sin((2 * Math.PI * 220 * i) / rate));
  return { length: n, duration: seconds, sampleRate: rate, numberOfChannels: 1, getChannelData: () => data };
}

/** Stub AudioContext (decode) and OfflineAudioContext (render at the rate asked for). */
function stubAudio(decoded: ReturnType<typeof buffer> | Error, offline: 'ok' | 'throws' = 'ok') {
  const made: { channels: number; length: number; rate: number }[] = [];
  class Ctx {
    decodeAudioData() {
      return decoded instanceof Error ? Promise.reject(decoded) : Promise.resolve(decoded);
    }
    close() {
      return Promise.resolve();
    }
  }
  class Offline {
    destination = {};
    length: number;
    constructor(channels: number, length: number, rate: number) {
      if (offline === 'throws') throw new Error('not supported');
      this.length = length;
      made.push({ channels, length, rate });
    }
    createBufferSource() {
      return { buffer: null, connect() {}, start() {} };
    }
    startRendering() {
      const out = new Float32Array(this.length).fill(0.5);
      return Promise.resolve({ getChannelData: () => out });
    }
  }
  vi.stubGlobal('AudioContext', Ctx);
  vi.stubGlobal('OfflineAudioContext', Offline);
  return made;
}

async function header(b: Blob) {
  const v = new DataView(await bytesOf(b));
  return { channels: v.getUint16(22, true), rate: v.getUint32(24, true), bytes: v.getUint32(40, true) };
}

test('encodeWav of the 440 Hz formula is byte for byte the contract fixture', async () => {
  const rate = 16_000;
  const sine = Float64Array.from({ length: rate / 4 }, (_, i) => 0.5 * Math.sin((2 * Math.PI * 440 * i) / rate));
  const mine = new Uint8Array(await bytesOf(encodeWav(sine, rate)));
  expect(mine).toEqual(await contract());
  // Clamped, then truncated: −1.5 → −32767, 2 → 32767.
  const v = new DataView(await bytesOf(encodeWav([-1.5, 2, 0.00001], rate)));
  expect([v.getInt16(44, true), v.getInt16(46, true), v.getInt16(48, true)]).toEqual([-32767, 32767, 0]);
});

test('toSpeechWav renders any recording at 16 kHz mono', async () => {
  const made = stubAudio(buffer(1.5));
  const wav = await toSpeechWav(new Blob(['webm-ish bytes'], { type: 'audio/webm' }), 60_000);
  expect(wav.type).toBe('audio/wav');
  expect(made).toEqual([{ channels: 1, length: 24_000, rate: 16_000 }]);
  expect(await header(wav)).toEqual({ channels: 1, rate: 16_000, bytes: 48_000 });
});

test('older Safari: where OfflineAudioContext fails, channel 0 is resampled in JS', async () => {
  stubAudio(buffer(0.5, 44_100), 'throws');
  const wav = await toSpeechWav(new Blob(['x']), 60_000);
  expect(await header(wav)).toEqual({ channels: 1, rate: 16_000, bytes: 16_000 });
  expect(resample(new Float32Array([0, 1, 0, 1]), 32_000)).toEqual(new Float32Array([0, 0]));
});

test('too long, unreadable and empty recordings are refused with a message', async () => {
  stubAudio(buffer(301));
  await expect(toSpeechWav(new Blob(['x']), 300_000)).rejects.toMatchObject({
    kind: 'tooLong',
    message: 'Hearth transcribes recordings up to 5 minutes long.',
  });
  stubAudio(new Error('EncodingError'));
  const e = await toSpeechWav(new Blob(['x']), 300_000).catch((x: unknown) => x);
  expect(e).toBeInstanceOf(SpeechAudioError);
  expect((e as SpeechAudioError).kind).toBe('unreadable');
  expect((e as Error).message).toContain("This browser can't read this recording");
  await expect(toSpeechWav(new Blob([]), 300_000)).rejects.toMatchObject({ kind: 'empty' });
  vi.stubGlobal('AudioContext', undefined);
  await expect(toSpeechWav(new Blob(['x']), 300_000)).rejects.toMatchObject({ kind: 'unreadable' });
});

test('blobToBase64 has no data: prefix', async () => {
  expect(await blobToBase64(new Blob(['hi!']))).toBe('aGkh');
});
