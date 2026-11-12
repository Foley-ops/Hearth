import { useQueryClient } from '@tanstack/react-query';
import { call, type ApiError } from '../../api/call';
import { useCommand } from '../../api/hooks';
import { Card, EmptyState, Pill, useToast } from '../../components';
import { t } from '../../i18n';
import { addDays, timeRange, todayIn, zonedToUtc } from '../../lib/time';
import type { Occurrence } from '../week/types';
import { useStudent } from './StudentShell';
import { YoungToday } from './YoungToday';

export function isNow(o: Occurrence, now = Date.now()): boolean {
  return o.status === 'now' || (o.status !== 'done' && Date.parse(o.start) <= now && now < Date.parse(o.end));
}

/** Today's blocks from the student's own lanes and the together lane. */
export function useStudentDay() {
  const { me } = useStudent();
  const tz = me.household.timezone;
  const day = todayIn(tz);
  const range = { from: zonedToUtc(day, 0, tz), to: zonedToUtc(addDays(day, 1), 0, tz) };
  const q = useCommand<Occurrence[]>('schedule.listRange', range);
  return { ...q, tz, day, key: ['schedule.listRange', range] };
}

export function useCheckOff() {
  const { me } = useStudent();
  const qc = useQueryClient();
  const toast = useToast();
  const canSelfMark = me.student?.canSelfMark ?? false;
  const toggle = async (o: Occurrence) => {
    try {
      await call('schedule.setStatus', {
        blockId: o.blockId,
        occurrenceStart: o.occurrenceStart,
        status: o.status === 'done' ? 'planned' : 'done',
      });
      await qc.invalidateQueries({ predicate: (q) => String(q.queryKey[0]).startsWith('schedule.') });
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };
  /** Students may check off their own blocks (not together ones), when allowed. */
  const can = (o: Occurrence) => canSelfMark && !o.together && o.source === 'local';
  return { toggle, can };
}

export function StudentToday() {
  const { layout } = useStudent();
  if (layout === 'young') return <YoungToday />;
  return <RegularToday layout={layout} />;
}

function RegularToday({ layout }: { layout: string }) {
  const { data, tz } = useStudentDay();
  const { toggle, can } = useCheckOff();
  const list = (data ?? []).filter((o) => o.source !== 'external' || o.studentIds.length > 0);
  const body = (
    <>
      {list.length === 0 && <EmptyState>{t('portal.nothingToday')}</EmptyState>}
      {list.map((o) => {
        const now = isNow(o);
        const cls = ['sched-row', now ? 'now' : '', o.status === 'done' ? 'done' : ''].filter(Boolean).join(' ');
        return (
          <div key={o.blockId + o.occurrenceStart} className={cls}>
            {can(o) ? (
              <button
                type="button"
                className="round-check"
                aria-pressed={o.status === 'done'}
                aria-label={t('portal.markDone', { title: o.title })}
                onClick={() => void toggle(o)}
              >
                {o.status === 'done' ? '✓' : ''}
              </button>
            ) : null}
            <span className="time">{timeRange(o.start, o.durationMin, tz)}</span>
            <span className="title">{o.title}</span>
            {now && <Pill tone="inverse">{t('portal.now')}</Pill>}
          </div>
        );
      })}
    </>
  );
  if (layout === 'phone') {
    const done = list.filter((o) => o.status === 'done').length;
    return (
      <>
        <div className="phone-title">
          <h1>{t('portal.today')}</h1>
          <span className="small muted">{t('portal.doneOf', { done, total: list.length })}</span>
        </div>
        {body}
      </>
    );
  }
  return (
    <>
      <h1>{t('portal.today')}</h1>
      <Card title={t('portal.schedule')}>{body}</Card>
    </>
  );
}
