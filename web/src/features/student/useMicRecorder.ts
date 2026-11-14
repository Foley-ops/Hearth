import { useEffect, useRef, useState } from 'react';

export type MicState = 'idle' | 'recording' | 'done';

/** Whether this browser can record from the microphone here (not on a LAN `http://` page, which
 * isn't a secure context, nor where MediaRecorder is missing). */
export function recorderSupported(): boolean {
  return typeof window.MediaRecorder === 'function' && !!navigator.mediaDevices?.getUserMedia;
}

/** Pick a type the browser can record: WebM (Chrome/Firefox) or MP4 (Safari/iPad). */
export function pickMime(): string {
  const can = (m: string) => typeof MediaRecorder.isTypeSupported === 'function' && MediaRecorder.isTypeSupported(m);
  return ['audio/webm', 'audio/mp4'].find(can) ?? 'audio/webm';
}

/** Record from the microphone: `start` (false when the mic can't be opened), `stop`, and the
 * recording once stopped (`blob`, its `mime`, its length in `seconds`). With `maxMs` it stops by
 * itself at that length; without, it records until stopped (students' narrations are never cut
 * off). `onStop` gets each finished recording. */
export function useMicRecorder({
  maxMs,
  onStop,
}: { maxMs?: number; onStop?: (blob: Blob, mime: string) => void } = {}) {
  const [state, setState] = useState<MicState>('idle');
  const [blob, setBlob] = useState<Blob | null>(null);
  const [mime, setMime] = useState('');
  const [seconds, setSeconds] = useState(0);
  const rec = useRef<MediaRecorder | null>(null);
  const stream = useRef<MediaStream | null>(null);
  const chunks = useRef<Blob[]>([]);
  const began = useRef(0);
  const timers = useRef<{ tick?: ReturnType<typeof setInterval>; cap?: ReturnType<typeof setTimeout> }>({});
  const stopped = useRef(onStop);
  useEffect(() => {
    stopped.current = onStop;
  });

  const clear = () => {
    clearInterval(timers.current.tick);
    clearTimeout(timers.current.cap);
    timers.current = {};
  };

  const stop = () => {
    clear();
    if (rec.current && rec.current.state !== 'inactive') rec.current.stop();
  };

  // Leaving the page (or closing the dialog) stops the recording and releases the microphone:
  // stopping a MediaRecorder alone leaves the stream's tracks, and the mic, on.
  useEffect(
    () => () => {
      clear();
      const r = rec.current;
      if (r && r.state !== 'inactive') {
        r.onstop = null;
        r.stop();
      }
      stream.current?.getTracks().forEach((tr) => tr.stop());
      stream.current = null;
    },
    [],
  );

  const start = async (): Promise<boolean> => {
    try {
      const s = await navigator.mediaDevices.getUserMedia({ audio: true });
      stream.current = s;
      const m = pickMime();
      const r = new MediaRecorder(s, { mimeType: m });
      chunks.current = [];
      r.ondataavailable = (e) => chunks.current.push(e.data);
      r.onstop = () => {
        s.getTracks().forEach((tr) => tr.stop());
        if (stream.current === s) stream.current = null;
        const b = new Blob(chunks.current, { type: m });
        setSeconds(Math.max(0, Math.round((Date.now() - began.current) / 1000)));
        setBlob(b);
        setMime(m);
        setState('done');
        stopped.current?.(b, m);
      };
      rec.current = r;
      began.current = Date.now();
      setSeconds(0);
      setBlob(null);
      r.start();
      setState('recording');
      timers.current.tick = setInterval(() => setSeconds(Math.round((Date.now() - began.current) / 1000)), 1000);
      if (maxMs) timers.current.cap = setTimeout(stop, maxMs);
      return true;
    } catch {
      // The mic opened but recording couldn't start: release it.
      stream.current?.getTracks().forEach((tr) => tr.stop());
      stream.current = null;
      return false;
    }
  };

  const reset = () => {
    stop();
    setBlob(null);
    setSeconds(0);
    setState('idle');
  };

  return { state, start, stop, blob, mime, seconds, reset };
}
