import { useSensitiveCheck } from '../../api/ai';
import { t } from '../../i18n';
import './ai.css';

/** The hint under a field whose words go to an AI model (ADR-179): "Don't include health or
 * learning details…" (or the field's own `note`), plus, when the words typed look like they do,
 * which kind (D2 grades or behavior, D3 health or learning details) and that they will still be
 * sent. Warn-only: nothing is blocked or changed. Pass it as a field's `hint`, so the warning is
 * part of the field's accessible description; its status region is always rendered, so a warning
 * that appears is announced. */
export function AiPrivacyHint({ text, before, note }: { text: string; before?: string; note?: string }) {
  const classes = useSensitiveCheck(text);
  const shown = ['D2', 'D3'].filter((c) => classes.includes(c));
  return (
    <>
      {before ? `${before} ` : ''}
      {note ?? t('ai.noPrivateDetails')}
      <span className="ai-sensitive" role="status">
        {shown.map((c) => (
          <span key={c} className="ai-sensitive-line">
            {t(`ai.sensitive.${c}`)}
          </span>
        ))}
      </span>
    </>
  );
}
