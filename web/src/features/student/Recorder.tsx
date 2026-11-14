import { useState } from 'react';
import { upload, type ApiError } from '../../api/call';
import { Button, useToast } from '../../components';
import { t } from '../../i18n';
import { recorderSupported, useMicRecorder } from './useMicRecorder';

export { pickMime, recorderSupported } from './useMicRecorder';

type Saving = 'idle' | 'saving' | 'saved';

/** Record / Stop / Record again, uploaded as audio; file upload where recording isn't supported.
 * A student's recording is never cut off (no length cap). */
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
  const [saving, setSaving] = useState<Saving>('idle');
  const L = labels ?? {
    record: t('recorder.record'),
    stop: t('recorder.stop'),
    again: t('recorder.again'),
    saved: t('recorder.saved'),
  };

  const send = async (blob: Blob, name: string) => {
    setSaving('saving');
    try {
      await upload(ownerType, ownerId, blob, name);
      setSaving('saved');
      onDone();
    } catch (err) {
      setSaving('idle');
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };

  const mic = useMicRecorder({
    onStop: (blob, mime) => void send(blob, `narration.${mime === 'audio/mp4' ? 'm4a' : 'webm'}`),
  });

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
    if (!(await mic.start())) toast.show(t('recorder.noMic'), { tone: 'error' });
  };

  const recording = mic.state === 'recording';
  return (
    <div className="recorder row">
      {recording ? (
        <Button variant="danger" onClick={mic.stop}>
          {L.stop}
        </Button>
      ) : (
        <Button variant="primary" disabled={disabled || saving === 'saving'} onClick={() => void start()}>
          {saving === 'saved' ? L.again : L.record}
        </Button>
      )}
      <span role="status" className="small">
        {recording
          ? t('recorder.recording')
          : saving === 'saving'
            ? t('typed.saving')
            : saving === 'saved'
              ? L.saved
              : ''}
      </span>
    </div>
  );
}
