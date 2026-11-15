import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { call, type ApiError } from '../../api/call';
import { useCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Button, useToast } from '../../components';
import { t } from '../../i18n';
import { clock, dayName, minutesOfDay, zoned } from '../../lib/time';
import type { DraftView } from '../settings/DraftsInbox';
import { batchUndo, undoBatch } from './undoCreate';

/** One change of a week plan as the proposer described it (`meta.changes`). */
interface Line {
  op?: string;
  before?: { title?: string; start?: string; studentIds?: string[] | null; together?: boolean };
  after?: { title?: string; start?: string; studentIds?: string[] | null; together?: boolean };
}

/** "Mon 9:00" in the household's zone. */
function when(iso: string | undefined, tz: string): string {
  if (!iso) return '';
  return `${dayName(zoned(iso, tz).date)} ${clock(minutesOfDay(iso, tz))}`;
}

function who(side: Line['after'], students: Student[]): string {
  if (!side) return '';
  if (side.together) return t('week.legendTogether');
  return (side.studentIds ?? [])
    .map((id) => students.find((s) => s.id === id)?.displayName)
    .filter(Boolean)
    .join(', ');
}

/** A line of the diff: "+ Mon 9:00 · Section 4.3 · Eli" or "Tue 10:00 → Wed 9:30 · Math · Eli". */
export function diffLine(c: Line, tz: string, students: Student[]): string {
  const a = c.after ?? {};
  if (c.op === 'move') {
    const title = c.before?.title ?? a.title ?? '';
    return [`${when(c.before?.start, tz)} → ${when(a.start, tz)}`, title, who(c.before, students)]
      .filter(Boolean)
      .join(' · ');
  }
  return ['+ ' + when(a.start, tz), a.title ?? '', who(a, students)].filter(Boolean).join(' · ');
}

/** The week plan the AI proposed for `monday`, as a diff on the week planner: each change on one
 * line, with Accept (applies every change, or none) and Discard. Guardians only (the drafts inbox
 * is theirs); nothing changes until Accept. */
export function WeekPlanDiff({
  monday,
  tz,
  students,
  inbox,
}: {
  monday: string;
  tz: string;
  students: Student[];
  inbox: boolean;
}) {
  const drafts = useCommand<DraftView[]>('draft.list', { status: 'pending' }, { enabled: inbox });
  const qc = useQueryClient();
  const toast = useToast();
  const [busy, setBusy] = useState<string | null>(null);
  if (!inbox) return null;
  const mine = (drafts.data ?? []).filter(
    (d) => d.featureKey === 'week_plan' && d.payload?.op === 'batch' && d.payload?.meta?.weekStart === monday,
  );
  if (mine.length === 0) return null;
  const act = async (d: DraftView, command: 'draft.accept' | 'draft.discard', done: string) => {
    setBusy(d.id);
    try {
      const res = await call<{ result?: unknown }>(command, { id: d.id });
      // An accepted plan can be taken back in one step: the blocks it added are deleted and the
      // ones it moved go back (ADR-158).
      const steps = command === 'draft.accept' ? batchUndo(res?.result) : [];
      toast.show(done, steps.length > 0 ? { action: undoBatch(steps, qc, toast) } : undefined);
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    } finally {
      setBusy(null);
      await qc.invalidateQueries({
        predicate: (q) => ['schedule.', 'draft.'].some((p) => String(q.queryKey[0]).startsWith(p)),
      });
    }
  };
  return (
    <div className="week-plan-diff">
      {mine.map((d) => {
        const meta = d.payload?.meta ?? {};
        const lines = Array.isArray(meta.changes) ? (meta.changes as Line[]) : [];
        return (
          <div key={d.id} className="week-plan-draft">
            <h3 className="small">{t('week.proposed')}</h3>
            {typeof meta.summary === 'string' && <p className="small">{meta.summary}</p>}
            <ul className="small" aria-label={t('week.proposed')}>
              {lines.map((c, i) => (
                <li key={i}>{diffLine(c, tz, students)}</li>
              ))}
            </ul>
            <div className="row wrap">
              <Button
                size="small"
                variant="primary"
                disabled={busy === d.id}
                onClick={() => void act(d, 'draft.accept', t('week.planAccepted'))}
              >
                {t('week.acceptPlan')}
              </Button>
              <Button
                size="small"
                disabled={busy === d.id}
                onClick={() => void act(d, 'draft.discard', t('week.planDiscarded'))}
              >
                {t('week.discardPlan')}
              </Button>
            </div>
          </div>
        );
      })}
    </div>
  );
}
