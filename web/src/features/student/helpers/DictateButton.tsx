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
  | { kind: 'idle' }
  | { kind: 'working' }
  | { kind: 'heard'; text: string; saving?: boolean; error?: string }
  | { kind: 'message'; text: string };

/**
 * Dictation (S352, ADR-152): "Speak instead of type". Records at most a minute, turns it into a
 * 16 kHz WAV in the browser, and the server turns it into words on this computer (never a cloud
 * service; no browser speech recognition, which uploads audio). The words show first; they go
 * into the work only when the student presses "Add it". When "Add it" saves over the network (the
 * younger layout), the words stay on screen until the save lands, and stay there with the error
 * if it fails, so she never has to say them again.
 */
export function DictateButton({
  assignmentId,
  field = 'typed',
  onAdd,
  onStart,
  disabled,
}: {
  assignmentId?: string;
  field?: 'typed' | 'reading_note';
  /** Where "Add it" puts the words; in the typed editor's slot, the editor itself. A promise is
   * awaited: the words go away only once it resolves, and a rejection shows its message. */
  onAdd?(text: string): void | Promise<unknown>;
  /** A new recording starts (so a caller can clear an earlier "added" line). */
  onStart?(): void;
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
    onStart?.();
    setStep({ kind: 'idle' });
  };
  const addHeard = async (text: string) => {
    setStep({ kind: 'heard', text, saving: true });
    try {
      await add(text);
      setStep({ kind: 'idle' });
    } catch (err) {
      setStep({ kind: 'heard', text, error: (err as ApiError).message || t('helper.dictateFailed') });
    }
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
                : step.kind === 'heard' && step.error
                  ? step.error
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
              disabled={disabled || step.saving}
              onClick={() => void addHeard(step.text)}
            >
              {t('helper.dictateAdd')}
            </Button>
            <Button className="helper-btn" disabled={disabled || step.saving} onClick={() => void begin()}>
              {t('helper.dictateAgain')}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}
