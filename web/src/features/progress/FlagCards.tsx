import { useMutationCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Button, Chip, useToast } from '../../components';
import { AiAction } from '../../components/ai/AiAction';
import { t } from '../../i18n';
import { shortDate, type FlagList, type StoredFlag } from './types';

const INVALIDATE = ['progress.'];

/** The page section a flag's chart is in. */
export function areaOf(metric: string): 'reading' | 'textbooks' | 'grades' | 'habits' | 'external' {
  switch (metric[0]) {
    case 'A':
      return 'reading';
    case 'B':
      return 'textbooks';
    case 'C':
      return 'grades';
    case 'D':
      return 'habits';
    default:
      return 'external';
  }
}

/** The id of the chart card a flag belongs to. */
export const chartId = (metric: string, subject?: string) =>
  subject ? `chart-${metric}-${subject}` : `chart-${metric}`;

function when(f: StoredFlag, today: Date): string {
  const to = new Date(`${f.to}T12:00:00`);
  const days = (today.getTime() - to.getTime()) / 86_400_000;
  if (days >= -1 && days < 7) return t('progress.thisWeek');
  return f.from === f.to ? shortDate(f.to) : `${shortDate(f.from)} – ${shortDate(f.to)}`;
}

function showChart(f: StoredFlag) {
  const el =
    document.getElementById(chartId(f.metric, f.subject)) ??
    document.getElementById(chartId(f.metric)) ??
    document.getElementById(areaOf(f.metric));
  el?.scrollIntoView({ behavior: 'smooth', block: 'start' });
  el?.focus?.();
}

function FlagCard({ f }: { f: StoredFlag }) {
  const toast = useToast();
  const dismiss = useMutationCommand('progress.dismissFlag', INVALIDATE);
  const snooze = useMutationCommand('progress.snoozeFlag', INVALIDATE);
  const harder = useMutationCommand('reading.setHarder', INVALIDATE);
  const done = (msg: string) => ({
    onSuccess: () => toast.show(msg),
    onError: (e: Error) => toast.show(e.message, { tone: 'error' }),
  });
  return (
    <article className="card flag-card" aria-labelledby={`flag-${f.id}`}>
      <div className="row wrap">
        <Chip tone="danger">{t(`progress.${areaOf(f.metric)}`)}</Chip>
        <span className="small muted">{when(f, new Date())}</span>
      </div>
      <h3 id={`flag-${f.id}`}>{f.title}</h3>
      <p>{f.detail}</p>
      <p className="small muted">{t('progress.rule', { rule: f.ruleText })}</p>
      <div className="row wrap">
        <Button size="small" onClick={() => showChart(f)}>
          {t('progress.showChart')}
        </Button>
        <AiAction feature="flag_explainer" input={{ flagId: f.id }} label={t('progress.explain')} />
        <AiAction feature="struggle_playbook" input={{ flagId: f.id }} label={t('progress.playbookAI')} />
        {f.rule === 'behind_plan' && (
          <AiAction feature="catch_up_plan" input={{ textbookId: f.subject }} label={t('progress.catchUpAI')} />
        )}
        {f.rule === 'long_book' && (
          <Button
            size="small"
            onClick={() => harder.mutate({ id: f.subject, harder: true }, done(t('progress.markedHarder')))}
          >
            {t('progress.markHarder')}
          </Button>
        )}
        <Button size="small" onClick={() => snooze.mutate({ id: f.id }, done(t('progress.snoozed')))}>
          {t('progress.snooze')}
          <span className="visually-hidden">{`: ${f.title}`}</span>
        </Button>
        <Button size="small" onClick={() => dismiss.mutate({ id: f.id }, done(t('progress.dismissed')))}>
          {t('progress.dismiss')}
          <span className="visually-hidden">{`: ${f.title}`}</span>
        </Button>
      </div>
    </article>
  );
}

/**
 * "Worth a look" (PROGRESS_ANALYTICS §4–§5): at most three flag cards, the rest in a list.
 * "Explain (AI)", "What could help? (AI)" and, on a behind-plan card, "Catch-up plan (AI)" appear
 * only while the flag explainer, the struggle playbook or the catch-up plan is on for this guardian;
 * their answers are drafts in the drafts inbox (review assignments, session changes and catch-up
 * work apply only when accepted), and the flag never changes.
 */
export function FlagCards({ flags, student }: { flags: FlagList; student: Student }) {
  if (flags.shown.length === 0) {
    return (
      <div className="all-clear" role="status">
        {t('progress.allClear', { name: student.displayName })}
      </div>
    );
  }
  return (
    <>
      <div className="flag-grid">
        {flags.shown.map((f) => (
          <FlagCard key={f.id} f={f} />
        ))}
      </div>
      {flags.waiting.length > 0 && (
        <details className="flag-waiting">
          <summary>{t('progress.moreFlags', { n: flags.waiting.length })}</summary>
          <div className="flag-grid">
            {flags.waiting.map((f) => (
              <FlagCard key={f.id} f={f} />
            ))}
          </div>
        </details>
      )}
    </>
  );
}
