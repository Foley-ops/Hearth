import { Link } from 'react-router';
import { useAiFeatures, useAiRun, type AiRunResult } from '../../api/ai';
import { t } from '../../i18n';
import { Button } from '../index';
import './ai.css';

/** An "… (AI)" button for one AI feature. Renders nothing unless the feature is on for this person
 * (shipped, switched on, a model set up, their role). The answer becomes drafts in the guardian's
 * inbox; nothing changes until a guardian accepts one. */
export function AiAction({
  feature,
  input,
  label,
  size = 'small',
  variant = 'secondary',
  disabled = false,
  onDone,
}: {
  feature: string;
  /** The request, or a function that builds it when pressed (a recording converted for
   * speech-to-text, S348); what it throws (a `SpeechAudioError`) shows as the error. */
  input: Record<string, unknown> | (() => Promise<Record<string, unknown>>);
  label: string;
  size?: 'small' | 'normal';
  variant?: 'secondary' | 'primary';
  /** For a form that feeds `input`: blocks the run until it is filled in. */
  disabled?: boolean;
  /** Called (guardians only) once the drafts are stored and the inbox refreshed. */
  onDone?: (r: { draftIds: string[]; summary?: string }) => void;
}) {
  const { isOn, inbox } = useAiFeatures();
  const run = useAiRun((r: AiRunResult) => {
    if (inbox && r.draftIds) onDone?.({ draftIds: r.draftIds, summary: r.summary });
  });
  if (!isOn(feature)) return null;
  const { status, result, error } = run.state;
  const running = status === 'running';
  return (
    <div className="ai-action">
      <div className="row wrap">
        <Button size={size} variant={variant} disabled={disabled || running} onClick={() => run.start(feature, input)}>
          {running ? t('ai.working') : label}
        </Button>
        {running && (
          <Button size={size} onClick={run.cancel}>
            {t('ai.stop')}
          </Button>
        )}
      </div>
      {status === 'done' &&
        (inbox ? (
          <p className="small" role="status">
            {t('ai.ready', { summary: result?.summary ?? label })}{' '}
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
  );
}
