import { useState } from 'react';
import { call, type ApiError } from '../../../api/call';
import { Button } from '../../../components';
import { t } from '../../../i18n';
import { SpeechAudioError, blobToBase64, toSpeechWav } from '../../../lib/speech/wav';
import { useEditorInsert } from '../TypedEditor';
import { recorderSupported, useMicRecorder } from '../useMicRecorder';
import './helpers.css';

/** The longest clip (the server's `DICTATION_MAX_MS`). */
export const DICTATION_MAX_MS = 60_000;

type Step =
  { kind: 'idle' } | { kind: 'working' } | { kind: 'heard'; text: string } | { kind: 'message'; text: string };

/**
 * Dictation (S352, ADR-152): "Speak instead of type". Records at most a minute, turns it into a
 * 16 kHz WAV in the browser, and the server turns it into words on this computer (never a cloud
 * service; no browser speech recognition, which uploads audio). The words show first; they go
 * into the work only when the student presses "Add it".
 */
export function DictateButton({
  assignmentId,
  field = 'typed',
  onAdd,
  disabled,
}: {
  assignmentId?: string;
  field?: 'typed' | 'reading_note';
  /** Where "Add it" puts the words; in the typed editor's slot, the editor itself. */
  onAdd?(text: string): void;
  disabled?: boolean;
}) {
  const [step, setStep] = useState<Step>({ kind: 'idle' });
  const editor = useEditorInsert();
  const add = onAdd ?? editor ?? (() => undefined);
  const send = async (blob: Blob) => {
    setStep({ kind: 'working' });
    try {
      const wav = await toSpeechWav(blob, DICTATION_MAX_MS);
      const payload: Record<string, unknown> = { audioBase64: await blobToBase64(wav), field };
      if (assignmentId) payload.assignmentId = assignmentId;
      const r = await call<{ text: string }>('helper.dictate', payload);
      setStep(
        r.text.trim() ? { kind: 'heard', text: r.text.trim() } : { kind: 'message', text: t('helper.dictateNothing') },
      );
    } catch (err) {
      const text =
        err instanceof SpeechAudioError
          ? t('helper.dictateFailed')
          : (err as ApiError).message || t('helper.dictateFailed');
      setStep({ kind: 'message', text });
    }
  };
  const mic = useMicRecorder({ maxMs: DICTATION_MAX_MS, onStop: (b) => void send(b) });
  const recording = mic.state === 'recording';
  const begin = async () => {
    if (typeof window.isSecureContext === 'boolean' && !window.isSecureContext) {
      setStep({ kind: 'message', text: t('helper.dictateNeedsSecure') });
      return;
    }
    if (!recorderSupported() || !(await mic.start())) {
      setStep({ kind: 'message', text: t('helper.dictateNoMic') });
      return;
    }
    setStep({ kind: 'idle' });
  };
  const left = Math.max(0, Math.round(DICTATION_MAX_MS / 1000) - mic.seconds);
  return (
    <div className="dictate">
      <div className="row wrap">
        <Button
          className="helper-btn"
          aria-pressed={recording}
          disabled={disabled || step.kind === 'working'}
          onClick={() => (recording ? mic.stop() : void begin())}
        >
          {recording ? t('helper.dictateStop') : t('helper.dictate')}
        </Button>
        <span className="small muted" role="status">
          {recording
            ? t('helper.listening', { seconds: left })
            : step.kind === 'working'
              ? t('helper.dictateWorking')
              : step.kind === 'message'
                ? step.text
                : ''}
        </span>
      </div>
      {step.kind === 'heard' && (
        <div className="stack">
          <p className="dictate-heard">{t('helper.dictateHeard', { text: step.text })}</p>
          <div className="row wrap">
            <Button
              variant="primary"
              className="helper-btn"
              onClick={() => {
                add(step.text);
                setStep({ kind: 'idle' });
              }}
            >
              {t('helper.dictateAdd')}
            </Button>
            <Button className="helper-btn" onClick={() => void begin()}>
              {t('helper.dictateAgain')}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}
