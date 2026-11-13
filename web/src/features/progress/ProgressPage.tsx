import { useState, type ReactNode } from 'react';
import { useSearchParams } from 'react-router';
import { useCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Avatar, Button, EmptyState, SegmentedControl } from '../../components';
import { t } from '../../i18n';
import { PluginReports } from '../plugins/ui/PluginSlot';
import type { Range, Summary } from './types';
import './progress.css';

/** A titled section of the page (Reading, Textbooks, Grades, Habits). */
export function ProgressSection({ id, title, children }: { id: string; title: string; children: ReactNode }) {
  return (
    <section className="progress-section" aria-labelledby={`${id}-h`} id={id}>
      <h2 id={`${id}-h`}>{title}</h2>
      {children}
    </section>
  );
}

/** A chart card with its "What am I looking at?" sentence. */
export function ChartCard({ explain, children }: { explain: string; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="card chart-card">
      {children}
      <Button variant="link" size="small" aria-expanded={open} onClick={() => setOpen(!open)}>
        {t('progress.whatIsThis')}
      </Button>
      {open && <p className="small muted">{explain}</p>}
    </div>
  );
}

/** The parts of the page; each later step fills one in. */
export interface ProgressParts {
  flags?: (s: Summary, student: Student) => ReactNode;
  reading?: (s: Summary, student: Student) => ReactNode;
  textbooks?: (s: Summary, student: Student) => ReactNode;
  grades?: (s: Summary, student: Student) => ReactNode;
  habits?: (s: Summary, student: Student) => ReactNode;
}

const RANGES: Range[] = ['weeks4', 'term', 'year'];

function termWeeks(s: Summary): string | null {
  if (!s.scope.term || s.scope.range !== 'term') return s.scope.term;
  const [a, b] = [Date.parse(s.scope.from), Date.parse(s.scope.to)];
  const weeks = Math.floor((b - a) / (7 * 86_400_000)) + 1;
  return t('progress.termWeeks', { term: s.scope.term, n: weeks });
}

/** `/progress` (PROGRESS_ANALYTICS §5; Progress.dc.html): one student at a time, by range. */
export function ProgressPage({ parts = {} }: { parts?: ProgressParts }) {
  const [params, setParams] = useSearchParams();
  const students = useCommand<Student[]>('student.list', {});
  const active = (students.data ?? []).filter((s) => !s.archived);
  const studentId = params.get('student') ?? active[0]?.id ?? '';
  const range = (RANGES as string[]).includes(params.get('range') ?? '') ? (params.get('range') as Range) : 'term';
  const student = active.find((s) => s.id === studentId);
  const summary = useCommand<Summary>('progress.summary', { studentId, range }, { enabled: !!studentId });
  const set = (k: string, v: string) => {
    const next = new URLSearchParams(params);
    next.set(k, v);
    setParams(next, { replace: true });
  };
  const s = summary.data;
  return (
    <main className="page progress-page">
      <header className="page-header">
        <div className="titles">
          <span className="eyebrow">{(s && termWeeks(s)) ?? t('progress.eyebrow')}</span>
          <h1>{t('progress.title')}</h1>
        </div>
        <div className="row wrap">
          {active.map((x) => (
            <button
              key={x.id}
              type="button"
              className="pill-toggle"
              aria-pressed={x.id === studentId}
              onClick={() => set('student', x.id)}
            >
              <Avatar name={x.displayName} color={x.color} size={22} /> {x.displayName}
            </button>
          ))}
          <SegmentedControl<Range>
            label={t('progress.range')}
            value={range}
            onChange={(r) => set('range', r)}
            options={RANGES.map((r) => ({ value: r, label: t(`progress.range_${r}`) }))}
          />
        </div>
      </header>
      <p className="small muted">{t('progress.local')}</p>
      {students.data && active.length === 0 && <EmptyState>{t('progress.noStudents')}</EmptyState>}
      {summary.isPending && studentId && <p className="muted">{t('common.loading')}</p>}
      {summary.error && <p role="alert">{summary.error.message}</p>}
      {s && student && (
        <>
          <ProgressSection id="flags" title={t('progress.worthALook')}>
            {parts.flags?.(s, student) ?? null}
          </ProgressSection>
          <ProgressSection id="reading" title={t('progress.reading')}>
            {parts.reading?.(s, student) ?? null}
          </ProgressSection>
          <ProgressSection id="textbooks" title={t('progress.textbooks')}>
            {parts.textbooks?.(s, student) ?? null}
          </ProgressSection>
          <ProgressSection id="grades" title={t('progress.grades')}>
            {parts.grades?.(s, student) ?? null}
          </ProgressSection>
          <ProgressSection id="habits" title={t('progress.habits')}>
            {parts.habits?.(s, student) ?? null}
          </ProgressSection>
          <PluginReports studentId={student.id} />
        </>
      )}
    </main>
  );
}
