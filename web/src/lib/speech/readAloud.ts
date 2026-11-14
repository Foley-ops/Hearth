import { useCallback, useEffect, useRef, useState } from 'react';
import { call } from '../../api/call';
import { useCommand } from '../../api/hooks';

/** Who reads: Kokoro on this Hearth, or the device's own on-device voice. */
export type ReadEngine = 'kokoro' | 'device';

/** `speech.available`: whether read-aloud and dictation work for this person, and nothing else. */
export interface SpeechAvailable {
  read: boolean;
  listen: boolean;
}

/** `speech.speak`'s (and `speech.voice.try`'s) answer: a base64 WAV, never stored on the server. */
export interface Spoken {
  audio: string;
  mime: string;
  ms: number;
  voice: string;
}

export interface ReadAloud {
  /** Something can read aloud here (Kokoro, or an on-device voice). */
  supported: boolean;
  speaking: boolean;
  engine: ReadEngine | null;
  /** Read `text`. Call it straight from the click: iPad plays sound only inside the user's gesture. */
  speak(text: string): Promise<void>;
  stop(): void;
}

/** A 0-sample WAV, played inside the click so iPad lets the same element play Kokoro's audio later. */
const SILENT = 'data:audio/wav;base64,UklGRiQAAABXQVZFZm10IBAAAAABAAEAQB8AAIA+AAACABAAZGF0YQAAAAA=';
/** Kokoro clips kept for the page's life, by text. */
const CACHE = 30;

function synth(): SpeechSynthesis | undefined {
  return typeof window !== 'undefined' && 'speechSynthesis' in window ? window.speechSynthesis : undefined;
}

function voicesNow(): SpeechSynthesisVoice[] {
  try {
    return synth()?.getVoices?.() ?? [];
  } catch {
    return [];
  }
}

/** The on-device voice to read `lang` with: the device's default for that language, else any of
 * its voices for it, else its default local voice. Voices with `localService` false (Chrome's
 * "Google …", Edge's "… Online") send the text to a cloud service, so they are never used. */
export function pickLocal(voices: SpeechSynthesisVoice[], lang = 'en'): SpeechSynthesisVoice | null {
  const local = voices.filter((v) => v.localService === true);
  const want = lang.toLowerCase();
  const fits = (v: SpeechSynthesisVoice) => (v.lang ?? '').toLowerCase().replace('_', '-').startsWith(want);
  return (
    local.find((v) => fits(v) && v.default) ?? local.find(fits) ?? local.find((v) => v.default) ?? local[0] ?? null
  );
}

/** On-device voices only: `localService` voices never send text anywhere. Cloud voices are never
 * used. Waits up to 1 s for `voiceschanged` when the device hasn't listed its voices yet. */
export async function deviceVoice(lang = 'en'): Promise<SpeechSynthesisVoice | null> {
  const s = synth();
  if (!s || typeof SpeechSynthesisUtterance !== 'function') return null;
  const now = voicesNow();
  if (now.length > 0) return pickLocal(now, lang);
  return new Promise((resolve) => {
    const done = () => {
      clearTimeout(timer);
      s.removeEventListener?.('voiceschanged', done);
      resolve(pickLocal(voicesNow(), lang));
    };
    const timer = setTimeout(done, 1000);
    s.addEventListener?.('voiceschanged', done);
  });
}

/** Split at sentence ends into pieces of at most `max` characters (one engine call each); a
 * sentence longer than that is split between words. */
export function chunks(text: string, max = 400): string[] {
  const clean = text.replace(/\s+/g, ' ').trim();
  if (!clean) return [];
  // No lookbehind: iPads before iPadOS 16.4 can't parse it, and the whole bundle would fail there.
  const sentences = clean.replace(/([.!?…]) /g, '$1\n').split('\n');
  const out: string[] = [];
  let cur = '';
  const push = () => {
    if (cur) out.push(cur);
    cur = '';
  };
  for (const s of sentences) {
    if (s.length > max) {
      push();
      for (const w of s.split(' ')) {
        for (let i = 0; i < w.length; i += max) {
          const part = w.slice(i, i + max);
          if (cur && cur.length + 1 + part.length > max) push();
          cur = cur ? `${cur} ${part}` : part;
        }
      }
      push();
    } else if (cur && cur.length + 1 + s.length > max) {
      push();
      cur = s;
    } else {
      cur = cur ? `${cur} ${s}` : s;
    }
  }
  push();
  return out;
}

/** Play silence on `el` and pause it, inside the click: iPad then lets `el` play later. */
function prime(el: HTMLAudioElement) {
  el.src = SILENT;
  const primed = el.play();
  if (primed && typeof primed.catch === 'function') primed.catch(() => undefined);
  el.pause();
}

/** The WAV in a `Spoken` answer, ready for `URL.createObjectURL`. */
export function spokenBlob(s: Spoken): Blob {
  const bin = atob(s.audio);
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
  return new Blob([bytes], { type: s.mime || 'audio/wav' });
}

/** Read-aloud for this person: Kokoro on this Hearth when it is on for them (`speech.available`),
 * else the device's own on-device voice, else unsupported (callers say so). Works with every AI
 * feature off: the device voice needs nothing from the server. */
export function useReadAloud(): ReadAloud {
  const available = useCommand<SpeechAvailable>('speech.available', {}, { staleTime: 60_000, retry: false });
  const kokoro = available.data?.read === true;
  // The device voice is found when the page mounts (and again when the device lists its voices),
  // never inside `speak`: an await there would leave the click's gesture behind on iPad.
  const [voice, setVoice] = useState<SpeechSynthesisVoice | null>(() => pickLocal(voicesNow()));
  const [speaking, setSpeaking] = useState(false);
  const [engine, setEngine] = useState<ReadEngine | null>(null);
  const audio = useRef<HTMLAudioElement | null>(null);
  const generation = useRef(0);
  const settle = useRef<(() => void) | null>(null);
  const cache = useRef(new Map<string, string>());

  useEffect(() => {
    const s = synth();
    if (!s) return;
    const update = () => setVoice(pickLocal(voicesNow()));
    update();
    s.addEventListener?.('voiceschanged', update);
    return () => s.removeEventListener?.('voiceschanged', update);
  }, []);

  const end = useCallback((gen: number) => {
    if (gen !== generation.current) return;
    setSpeaking(false);
    setEngine(null);
    settle.current?.();
    settle.current = null;
  }, []);

  const stop = useCallback(() => {
    generation.current++;
    const el = audio.current;
    if (el) {
      el.onended = null;
      el.onerror = null;
      el.pause();
    }
    synth()?.cancel();
    setSpeaking(false);
    setEngine(null);
    settle.current?.();
    settle.current = null;
  }, []);

  useEffect(() => {
    const urls = cache.current;
    return () => {
      stop();
      for (const u of urls.values()) URL.revokeObjectURL(u);
      urls.clear();
    };
  }, [stop]);

  /** Queue every piece on the device voice, synchronously (iPad needs the first inside the click). */
  const onDevice = useCallback(
    (pieces: string[], gen: number) => {
      const s = synth();
      if (!s || !voice || pieces.length === 0) {
        end(gen);
        return;
      }
      setEngine('device');
      s.cancel();
      pieces.forEach((p, i) => {
        const u = new SpeechSynthesisUtterance(p);
        u.voice = voice;
        u.lang = voice.lang;
        if (i === pieces.length - 1) {
          u.onend = () => end(gen);
          u.onerror = () => end(gen);
        }
        s.speak(u);
      });
    },
    [voice, end],
  );

  /** A clip for `text`: from the page's cache, or from Kokoro (the oldest of 30 is let go). */
  const clip = useCallback(async (text: string): Promise<string> => {
    const urls = cache.current;
    const hit = urls.get(text);
    if (hit) {
      urls.delete(text);
      urls.set(text, hit);
      return hit;
    }
    const spoken = await call<Spoken>('speech.speak', { text });
    const url = URL.createObjectURL(spokenBlob(spoken));
    urls.set(text, url);
    while (urls.size > CACHE) {
      const [oldest, u] = urls.entries().next().value as [string, string];
      urls.delete(oldest);
      URL.revokeObjectURL(u);
    }
    return url;
  }, []);

  const play = (el: HTMLAudioElement, url: string, gen: number) =>
    new Promise<boolean>((resolve) => {
      el.onended = () => resolve(true);
      el.onerror = () => resolve(false);
      el.src = url;
      const p = el.play();
      if (p && typeof p.catch === 'function') p.catch(() => resolve(false));
      if (gen !== generation.current) resolve(false);
    });

  const onKokoro = useCallback(
    async (pieces: string[], gen: number, el: HTMLAudioElement) => {
      let next: Promise<string> | null = clip(pieces[0]);
      for (let i = 0; i < pieces.length; i++) {
        let url: string;
        try {
          url = await (next as Promise<string>);
        } catch {
          // Kokoro failed: the rest is read by the device voice, with no toast.
          if (gen === generation.current) onDevice(pieces.slice(i), gen);
          return;
        }
        if (gen !== generation.current) return;
        // Fetch the next piece while this one plays: each call loads the model.
        next = i + 1 < pieces.length ? clip(pieces[i + 1]) : null;
        next?.catch(() => undefined);
        const played = await play(el, url, gen);
        if (gen !== generation.current) return;
        if (!played) {
          onDevice(pieces.slice(i), gen);
          return;
        }
      }
      end(gen);
    },
    [clip, onDevice, end],
  );

  const speak = useCallback(
    (text: string): Promise<void> => {
      stop();
      const gen = ++generation.current;
      const pieces = chunks(text);
      if (pieces.length === 0) return Promise.resolve();
      const done = new Promise<void>((resolve) => {
        settle.current = resolve;
      });
      if (kokoro) {
        // Prime one element inside the click; every Kokoro piece then plays through it.
        const el = audio.current ?? (audio.current = new Audio());
        prime(el);
        setSpeaking(true);
        setEngine('kokoro');
        void onKokoro(pieces, gen, el);
        return done;
      }
      if (voice && typeof SpeechSynthesisUtterance === 'function') {
        setSpeaking(true);
        onDevice(pieces, gen);
        return done;
      }
      end(gen);
      return done;
    },
    [kokoro, voice, stop, onKokoro, onDevice, end],
  );

  const supported = kokoro || (voice !== null && typeof SpeechSynthesisUtterance === 'function');
  return { supported, speaking, engine, speak, stop };
}
