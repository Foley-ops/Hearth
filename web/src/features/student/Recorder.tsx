import { useRef, useState } from 'react';
import { upload, type ApiError } from '../../api/call';
import { Button, useToast } from '../../components';
import { t } from '../../i18n';

type State = 'idle' | 'recording' | 'saving' | 'saved';

export function recorderSupported(): boolean {
  return typeof window.MediaRecorder === 'function' && !!navigator.mediaDevices?.getUserMedia;
}

/** Pick a type the browser can record: WebM (Chrome/Firefox) or MP4 (Safari/iPad). */
export function pickMime(): string {
  const can = (m: string) => typeof MediaRecorder.isTypeSupported === 'function' && MediaRecorder.isTypeSupported(m);
  return ['audio/webm', 'audio/mp4'].find(can) ?? 'audio/webm';
}

/** Record / Stop / Record again, uploaded as audio; file upload where recording isn't supported. */
export function Recorder({
  ownerId,
  ownerType = 'submission',
  disabled,
  onDone,
  labels,
}: {
  ownerId: string;
  ownerType?: string;
  disabled?: boolean;
  onDone: () => void;
  labels?: { record: string; stop: string; again: string; saved: string };
}) {
  const toast = useToast();
  const [state, setState] = useState<State>('idle');
  const rec = useRef<MediaRecorder | null>(null);
  const chunks = useRef<Blob[]>([]);
  const L = labels ?? {
    record: t('recorder.record'),
    stop: t('recorder.stop'),
    again: t('recorder.again'),
    saved: t('recorder.saved'),
  };

  const send = async (blob: Blob, name: string) => {
    setState('saving');
    try {
      await upload(ownerType, ownerId, blob, name);
      setState('saved');
      onDone();
    } catch (err) {
      setState('idle');
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };

  if (!recorderSupported()) {
    return (
      <label className="btn">
        {t('student.uploadAudio')}
        <input
          className="visually-hidden"
          type="file"
          accept="audio/*"
          disabled={disabled}
          onChange={(e) => {
            const f = e.target.files?.[0];
            if (f) void send(f, f.name);
          }}
        />
      </label>
    );
  }

  const start = async () => {
    try {
      const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
      const mime = pickMime();
      const r = new MediaRecorder(stream, { mimeType: mime });
      chunks.current = [];
      r.ondataavailable = (e) => chunks.current.push(e.data);
      r.onstop = () => {
        stream.getTracks().forEach((tr) => tr.stop());
        void send(new Blob(chunks.current, { type: mime }), `narration.${mime === 'audio/mp4' ? 'm4a' : 'webm'}`);
      };
      rec.current = r;
      r.start();
      setState('recording');
    } catch {
      toast.show(t('recorder.noMic'), { tone: 'error' });
    }
  };

  return (
    <div className="recorder row">
      {state === 'recording' ? (
        <Button variant="danger" onClick={() => rec.current?.stop()}>
          {L.stop}
        </Button>
      ) : (
        <Button variant="primary" disabled={disabled || state === 'saving'} onClick={() => void start()}>
          {state === 'saved' ? L.again : L.record}
        </Button>
      )}
      <span role="status" className="small">
        {state === 'recording'
          ? t('recorder.recording')
          : state === 'saving'
            ? t('typed.saving')
            : state === 'saved'
              ? L.saved
              : ''}
      </span>
    </div>
  );
}
