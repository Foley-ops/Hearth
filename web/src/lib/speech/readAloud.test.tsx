import { act, cleanup, renderHook, waitFor } from '@testing-library/react';
import type { ReactNode } from 'react';
import { afterEach, expect, test, vi } from 'vitest';
import { ApiError } from '../../api/call';
import { mockApi, wrap } from '../../test/render';
import { chunks, deviceVoice, pickLocal, useReadAloud } from './readAloud';

type V = Partial<SpeechSynthesisVoice>;
const local: V = { name: 'Local', lang: 'en-US', localService: true, default: false };
const cloud: V = { name: 'Google US English', lang: 'en-US', localService: false, default: true };

interface Said {
  text: string;
  voice?: string;
  lang?: string;
}

/** `speechSynthesis` with these voices (a function: the list can change) and a log of what it said. */
function stubSpeech(voices: V[] | (() => V[])) {
  const target = new EventTarget();
  const spoken: Said[] = [];
  const cancel = vi.fn();
  Object.assign(target, {
    getVoices: () => (typeof voices === 'function' ? voices() : voices),
    speak: (u: { text: string; voice: V | null; lang: string }) =>
      spoken.push({ text: u.text, voice: u.voice?.name, lang: u.lang }),
    cancel,
  });
  vi.stubGlobal('speechSynthesis', target);
  vi.stubGlobal(
    'SpeechSynthesisUtterance',
    class {
      text: string;
      voice: V | null = null;
      lang = '';
      onend: (() => void) | null = null;
      onerror: (() => void) | null = null;
      constructor(text: string) {
        this.text = text;
      }
    },
  );
  return { spoken, target, cancel };
}

/** jsdom has no media playback or object URLs: `play` records the element and ends a clip soon after. */
function stubAudio() {
  const plays: { el: HTMLMediaElement; src: string }[] = [];
  vi.spyOn(HTMLMediaElement.prototype, 'play').mockImplementation(function (this: HTMLMediaElement) {
    plays.push({ el: this, src: this.src });
    if (!this.src.startsWith('data:')) setTimeout(() => this.dispatchEvent(new Event('ended')), 5);
    return Promise.resolve();
  });
  vi.spyOn(HTMLMediaElement.prototype, 'pause').mockImplementation(() => undefined);
  let n = 0;
  const revoked: string[] = [];
  Object.defineProperty(URL, 'createObjectURL', { configurable: true, writable: true, value: () => `blob:${++n}` });
  Object.defineProperty(URL, 'revokeObjectURL', {
    configurable: true,
    writable: true,
    value: (u: string) => revoked.push(u),
  });
  return { plays, revoked };
}

const wrapper = ({ children }: { children: ReactNode }) => wrap(<>{children}</>);
const spoken = (text: string) => ({ audio: btoa(`RIFF${text}`), mime: 'audio/wav', ms: 100, voice: 'af_sarah' });
/** Two sentences of 300 characters each: two Kokoro calls. */
const LONG = `${'a'.repeat(298)}. ${'b'.repeat(298)}.`;

afterEach(() => {
  // Unmount first: the hook stops its audio on unmount, while the media stubs are still there.
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

test('falls back to the device voice when Kokoro is off', async () => {
  const { spoken: said } = stubSpeech([cloud, local]);
  const calls = mockApi({ 'speech.available': { read: false, listen: false } });
  const { result } = renderHook(() => useReadAloud(), { wrapper });
  await waitFor(() => expect(calls.some((c) => c.command === 'speech.available')).toBe(true));
  expect(result.current.supported).toBe(true);
  // Spoken inside the click, without awaiting anything (iPad needs the gesture).
  act(() => {
    void result.current.speak('Hello there. How are you?');
    expect(said).toEqual([{ text: 'Hello there. How are you?', voice: 'Local', lang: 'en-US' }]);
  });
  expect(result.current.speaking).toBe(true);
  expect(result.current.engine).toBe('device');
  expect(calls.some((c) => c.command === 'speech.speak')).toBe(false);
});

test('never uses a cloud voice', async () => {
  const { spoken: said } = stubSpeech([cloud, { ...cloud, name: 'Microsoft Aria Online (Natural)' }]);
  mockApi({ 'speech.available': { read: false, listen: false } });
  const { result } = renderHook(() => useReadAloud(), { wrapper });
  expect(result.current.supported).toBe(false);
  await act(async () => {
    await result.current.speak('Hello');
  });
  expect(said).toEqual([]);
  expect(result.current.speaking).toBe(false);
  expect(pickLocal([cloud as SpeechSynthesisVoice])).toBeNull();
});

test('uses Kokoro when it is on: one call per piece, played in order through the element primed in the click', async () => {
  stubSpeech([]);
  const { plays, revoked } = stubAudio();
  const calls = mockApi({
    'speech.available': { read: true, listen: false },
    'speech.speak': (p: unknown) => spoken((p as { text: string }).text),
  });
  const { result, unmount } = renderHook(() => useReadAloud(), { wrapper });
  // No device voice here, so only Kokoro makes it supported.
  await waitFor(() => expect(result.current.supported).toBe(true));
  let done: Promise<void> = Promise.resolve();
  act(() => {
    done = result.current.speak(LONG);
    // Primed synchronously, inside the click.
    expect(plays.map((p) => p.src)).toEqual([expect.stringMatching(/^data:audio\/wav/)]);
  });
  expect(result.current.engine).toBe('kokoro');
  await act(async () => {
    await done;
  });
  const asked = calls.filter((c) => c.command === 'speech.speak').map((c) => c.payload);
  expect(asked).toEqual(chunks(LONG).map((text) => ({ text })));
  expect(asked).toHaveLength(2);
  expect(plays.slice(1).map((p) => p.src)).toEqual(['blob:1', 'blob:2']);
  expect(plays[1].el).toBe(plays[0].el);
  expect(plays[2].el).toBe(plays[0].el);
  expect(result.current.speaking).toBe(false);
  // The same text again comes from the page's cache.
  await act(async () => {
    await result.current.speak(LONG);
  });
  expect(calls.filter((c) => c.command === 'speech.speak')).toHaveLength(2);
  unmount();
  expect(revoked.sort()).toEqual(['blob:1', 'blob:2']);
});

test('a Kokoro failure falls back to the device voice for the rest', async () => {
  const { spoken: said } = stubSpeech([local]);
  stubAudio();
  let n = 0;
  mockApi({
    'speech.available': { read: true, listen: false },
    'speech.speak': (p: unknown) =>
      ++n === 1 ? new ApiError('unavailable', 'Kokoro failed', 503) : spoken((p as { text: string }).text),
  });
  const { result } = renderHook(() => useReadAloud(), { wrapper });
  await waitFor(() => expect(result.current.supported).toBe(true));
  await act(async () => {
    await new Promise((r) => setTimeout(r, 10));
  });
  act(() => {
    void result.current.speak(LONG);
  });
  await waitFor(() => expect(said).toHaveLength(2));
  expect(said.map((s) => s.text)).toEqual(chunks(LONG));
  expect(said.every((s) => s.voice === 'Local')).toBe(true);
  expect(result.current.engine).toBe('device');
});

test('stop silences both engines', async () => {
  const { cancel } = stubSpeech([local]);
  mockApi({ 'speech.available': { read: false, listen: false } });
  const { result } = renderHook(() => useReadAloud(), { wrapper });
  act(() => {
    void result.current.speak('Hello');
  });
  expect(result.current.speaking).toBe(true);
  act(() => result.current.stop());
  expect(result.current.speaking).toBe(false);
  expect(cancel).toHaveBeenCalled();
});

test('chunks split at sentence ends, at most 400 characters each', () => {
  expect(chunks('  One.   Two!\nThree?  ')).toEqual(['One. Two! Three?']);
  expect(chunks(' \n ')).toEqual([]);
  const sentences = Array.from({ length: 12 }, (_, i) => `Sentence ${i} ${'word '.repeat(10).trim()}.`);
  const text = sentences.join(' ');
  const out = chunks(text);
  expect(out.length).toBeGreaterThan(1);
  expect(out.every((p) => p.length <= 400 && p.endsWith('.'))).toBe(true);
  expect(out.join(' ')).toBe(text);
  // One very long sentence is split between words.
  const long = 'word '.repeat(200).trim();
  const parts = chunks(long);
  expect(parts.every((p) => p.length <= 400)).toBe(true);
  expect(parts.join(' ')).toBe(long);
  expect(chunks('x'.repeat(900)).map((p) => p.length)).toEqual([400, 400, 100]);
});

test('waits for voiceschanged when the device has not listed its voices yet', async () => {
  let list: V[] = [];
  const { target } = stubSpeech(() => list);
  const found = deviceVoice();
  list = [cloud, local];
  target.dispatchEvent(new Event('voiceschanged'));
  expect((await found)?.name).toBe('Local');
  // The hook picks the voice up too.
  list = [];
  mockApi({ 'speech.available': { read: false, listen: false } });
  const { result } = renderHook(() => useReadAloud(), { wrapper });
  expect(result.current.supported).toBe(false);
  list = [local];
  act(() => {
    target.dispatchEvent(new Event('voiceschanged'));
  });
  expect(result.current.supported).toBe(true);
  // Only cloud voices: none, at once.
  list = [cloud];
  expect(await deviceVoice()).toBeNull();
});
