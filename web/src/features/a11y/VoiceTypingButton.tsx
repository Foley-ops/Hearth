import { useState } from 'react';
import { call, type ApiError } from '../../api/call';
import { Button } from '../../components';
import { t } from '../../i18n';
import { SpeechAudioError, blobToBase64, toSpeechWav } from '../../lib/speech/wav';
import { recorderSupported, useMicRecorder } from '../student/useMicRecorder';
import { useA11y } from './A11yProvider';

/** The longest clip (the server's `DICTATION_MAX_MS`). */
export const VOICE_MAX_MS = 60_000;

/** Where the words go; a note's words are sensitive (D3 on the server). */
export type VoiceField = 'note' | 'comment' | 'message' | 'other';

/** Put dictated words after what a box already holds. */
export function appendWords(current: string, words: string): string {
  const w = words.trim();
  if (!w) return current;
  return current.trim() ? `${current.replace(/\s+$/, '')} ${w}` : w;
}

/**
 * Voice typing for adults (S355, ADR-155): a microphone beside a text box. Records at most a
 * minute, turns it into a 16 kHz WAV in the browser, and `a11y.voiceType` turns it into words on
 * this computer (never a cloud service, never the browser's speech recognition). The recording is
 * not kept. Shown only when the guardian turned Voice typing on, speech-to-text is set up here and
 * this person turned it on for themselves.
 */
export function VoiceTypingButton({ field, onText }: { field: VoiceField; onText(text: string): void }) {
  const { info } = useA11y();
  const [msg, setMsg] = useState('');
  const [working, setWorking] = useState(false);
  const send = async (blob: Blob) => {
    setWorking(true);
    setMsg(t('a11y.voiceWorking'));
    try {
      const wav = await toSpeechWav(blob, VOICE_MAX_MS);
      const r = await call<{ text: string }>('a11y.voiceType', { audioBase64: await blobToBase64(wav), field });
      if (r.text.trim()) {
        onText(r.text.trim());
        setMsg('');
      } else setMsg(t('a11y.voiceNothing'));
    } catch (err) {
      setMsg(
        err instanceof SpeechAudioError ? t('a11y.voiceFailed') : (err as ApiError).message || t('a11y.voiceFailed'),
      );
    } finally {
      setWorking(false);
    }
  };
  const mic = useMicRecorder({ maxMs: VOICE_MAX_MS, onStop: (b) => void send(b) });
  if (!info?.voiceTyping?.on) return null;
  const recording = mic.state === 'recording';
  const begin = async () => {
    if (typeof window.isSecureContext === 'boolean' && !window.isSecureContext) {
      setMsg(t('a11y.voiceNeedsSecure'));
      return;
    }
    if (!recorderSupported() || !(await mic.start())) {
      setMsg(t('a11y.voiceNoMic'));
      return;
    }
    setMsg('');
  };
  const left = Math.max(0, Math.round(VOICE_MAX_MS / 1000) - mic.seconds);
  return (
    <div className="row wrap voice-typing">
      <Button
        size="small"
        aria-pressed={recording}
        disabled={working}
        onClick={() => (recording ? mic.stop() : void begin())}
      >
        {recording ? t('a11y.voiceStop') : t('a11y.startVoiceTyping')}
      </Button>
      <span className="small muted" role="status">
        {recording ? t('a11y.voiceListening', { seconds: left }) : msg}
      </span>
    </div>
  );
}
