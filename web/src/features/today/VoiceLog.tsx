import { useState } from 'react';
import { Link } from 'react-router';
import { useAiFeatures, useAiRun } from '../../api/ai';
import { Button, Dialog, SelectField, TextAreaField, useToast } from '../../components';
import { AiPrivacyHint } from '../../components/ai/AiPrivacyHint';
import { t } from '../../i18n';
import { blobToBase64, toSpeechWav, VOICE_LOG_MAX_MS } from '../../lib/speech/wav';
import { recorderSupported, useMicRecorder } from '../student/useMicRecorder';

/** How far back a voice log may go (the server's `MAX_DAYS_BACK`). */
const DAYS_BACK = 14;

/** Today and the 14 days before it, newest first, as household-local `YYYY-MM-DD`. */
export function voiceLogDays(today: string): { value: string; label: string }[] {
  const [y, m, d] = today.split('-').map(Number);
  return Array.from({ length: DAYS_BACK + 1 }, (_, i) => {
    const day = new Date(y, m - 1, d - i);
    const value = `${day.getFullYear()}-${String(day.getMonth() + 1).padStart(2, '0')}-${String(day.getDate()).padStart(2, '0')}`;
    const label =
      i === 0
        ? t('voiceLog.today')
        : day.toLocaleDateString('en-US', { weekday: 'long', month: 'long', day: 'numeric' });
    return { value, label };
  });
}

/** "Log by voice (AI)" on Today (S348, AI_INTEGRATION §5.6): say or type what the family did;
 * Hearth suggests done blocks in the drafts inbox. Hidden unless voice logging is on; the
 * microphone shows only where speech-to-text is ready and this page may record. */
export function VoiceLog({ today }: { today: string }) {
  const { isOn, listens, inbox } = useAiFeatures();
  const [open, setOpen] = useState(false);
  if (!isOn('voice_logging')) return null;
  return (
    <>
      <Button onClick={() => setOpen(true)}>{t('today.voiceLog')}</Button>
      {open && (
        <VoiceLogDialog
          today={today}
          inbox={inbox}
          mic={listens('voice_logging') && recorderSupported()}
          onClose={() => setOpen(false)}
        />
      )}
    </>
  );
}

function VoiceLogDialog({
  today,
  mic,
  inbox,
  onClose,
}: {
  today: string;
  mic: boolean;
  inbox: boolean;
  onClose: () => void;
}) {
  const toast = useToast();
  const days = voiceLogDays(today);
  const [date, setDate] = useState(today);
  const [text, setText] = useState('');
  const rec = useMicRecorder({ maxMs: VOICE_LOG_MAX_MS });
  const run = useAiRun();
  const { status, result, error } = run.state;
  const running = status === 'running';
  const recording = rec.state === 'recording';
  const typed = text.trim();
  const ready = !!typed || (!!rec.blob && !recording);

  const record = async () => {
    if (!(await rec.start())) toast.show(t('recorder.noMic'), { tone: 'error' });
  };
  // Typed words win over a recording: the request carries exactly one of them.
  const go = () => {
    const blob = rec.blob;
    run.start('voice_logging', async () =>
      typed || !blob
        ? { date, text: typed }
        : { date, audio: await blobToBase64(await toSpeechWav(blob, VOICE_LOG_MAX_MS)) },
    );
  };

  return (
    <Dialog
      open
      title={t('voiceLog.title')}
      onClose={onClose}
      actions={
        <>
          {running ? (
            <Button onClick={run.cancel}>{t('ai.stop')}</Button>
          ) : (
            <Button onClick={onClose}>{t('common.close')}</Button>
          )}
          <Button variant="primary" disabled={!ready || running || recording} onClick={go}>
            {running ? t('ai.working') : t('voiceLog.go')}
          </Button>
        </>
      }
    >
      <div className="voice-log stack">
        <p className="small">{t('voiceLog.body')}</p>
        <SelectField label={t('voiceLog.day')} value={date} onChange={(e) => setDate(e.target.value)}>
          {days.map((d) => (
            <option key={d.value} value={d.value}>
              {d.label}
            </option>
          ))}
        </SelectField>
        {mic && (
          <div className="voice-log-mic row wrap">
            {recording ? (
              <Button variant="danger" onClick={rec.stop}>
                {t('voiceLog.stop')}
              </Button>
            ) : (
              <Button variant="primary" disabled={running} onClick={() => void record()}>
                {rec.blob ? t('voiceLog.again') : t('voiceLog.record')}
              </Button>
            )}
            <span role="status" className="small">
              {recording
                ? t('recorder.recording')
                : rec.blob
                  ? t('voiceLog.recorded', { seconds: rec.seconds })
                  : t('voiceLog.tooLong')}
            </span>
          </div>
        )}
        <TextAreaField
          label={mic ? t('voiceLog.orType') : t('voiceLog.type')}
          value={text}
          rows={3}
          maxLength={2000}
          onChange={(e) => setText(e.target.value)}
          hint={<AiPrivacyHint text={text} note={t('voiceLog.noPrivate')} />}
        />
        {mic && <p className="small muted">{t('voiceLog.local')}</p>}
        {status === 'done' &&
          (inbox ? (
            <p className="small" role="status">
              {t('ai.ready', { summary: result?.summary ?? t('voiceLog.title') })}{' '}
              <Link to="/settings/ai?tab=inbox">{t('ai.openInbox')}</Link>
            </p>
          ) : (
            <p className="small" role="status">
              {t('ai.sentToGuardian')}
            </p>
          ))}
        {status === 'error' && (
          <p className="small ai-error" role="alert">
            {error}
          </p>
        )}
      </div>
    </Dialog>
  );
}
