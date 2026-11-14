import { useQueryClient } from '@tanstack/react-query';
import { useMemo, useState } from 'react';
import { useSearchParams } from 'react-router';
import { useAiFeatures } from '../../api/ai';
import { useCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Button, SegmentedControl, studentColors, useToast } from '../../components';
import { t } from '../../i18n';
import { addDays, longDate, mondayOf, monthName, parseHm, todayIn, weekTitle, zonedToUtc } from '../../lib/time';
import { MonthView, monthRange } from './MonthView';
import type { Category } from '../settings/CategoriesSettings';
import type { Term } from '../settings/TermsSettings';
import { call, type ApiError } from '../../api/call';
import { AddBlockDialog } from './AddBlockDialog';
import { AdoptDialog } from './AdoptDialog';
import { CoopAgendaDialog } from './CoopAgendaDialog';
import { NEXT_STATUS } from './Blocks';
import { PlannerBoard } from './PlannerBoard';
import { PlanWithAi } from './PlanWithAi';
import { useScopeDialog } from './ScopeDialog';
import { RhythmsPanel } from './RhythmsPanel';
import { TotalsPanel } from './TotalsPanel';
import { Tray, type TrayItem } from './Tray';
import type { Conflict, Household, Occurrence, ShiftMove } from './types';
import type { GridGeometry } from './WeekGrid';
import './week.css';

type View = 'day' | 'week' | 'month';

/** "Fall term · week 13" for the term containing `date`, else null. */
export function termWeekLabel(terms: Term[], date: string): string | null {
  const term = terms.find((x) => x.startDate <= date && date <= x.endDate);
  if (!term) return null;
  const start = mondayOf(term.startDate);
  const weeks = Math.round((Date.parse(mondayOf(date)) - Date.parse(start)) / (7 * 86400000)) + 1;
  return t('week.termWeek', { term: term.name, n: weeks });
}

export function useWeekData(monday: string, days: number) {
  const household = useCommand<Household>('household.get', {});
  const tz = household.data?.timezone ?? 'UTC';
  const from = zonedToUtc(monday, 0, tz);
  const to = zonedToUtc(addDays(monday, days), 0, tz);
  const occurrences = useCommand<Occurrence[]>('schedule.listRange', { from, to }, { enabled: !!household.data });
  return { household, tz, from, to, occurrences };
}

export function Legend({ students, showExternal }: { students: Student[]; showExternal: boolean }) {
  const sw = (bg: string, border: string) => (
    <span aria-hidden="true" className="swatch" style={{ background: bg, border: `1px solid ${border}` }} />
  );
  return (
    <div className="week-legend">
      {students.map((s) => (
        <span key={s.id}>
          {sw(studentColors(s.color).tint, studentColors(s.color).border)}
          {s.displayName}
        </span>
      ))}
      <span>
        {sw('var(--block-together-bg)', 'var(--block-together-border)')}
        {t('week.legendTogether')}
      </span>
      <span>
        {sw('var(--block-life-bg)', 'var(--block-life-border)')}
        {t('week.legendLife')}
      </span>
      <span>
        {sw('var(--block-meal-bg)', 'var(--block-meal-border)')}
        {t('week.legendMeals')}
      </span>
      {showExternal && (
        <span>
          <span
            aria-hidden="true"
            className="swatch"
            style={{
              background: 'var(--block-external-bg)',
              border: 'var(--block-external-border)',
            }}
          />
          {t('week.legendExternal')}
        </span>
      )}
      <span className="hint">{t('week.hint')}</span>
    </div>
  );
}

export function WeekPage() {
  const [params, setParams] = useSearchParams();
  const view = (params.get('view') as View) || 'week';
  const household = useCommand<Household>('household.get', {});
  const tz = household.data?.timezone ?? 'UTC';
  const today = todayIn(tz);
  const monday = params.get('week') ?? mondayOf(today);
  const students = useCommand<Student[]>('student.list', {});
  const terms = useCommand<Term[]>('term.list', {});
  const categories = useCommand<Category[]>('category.list', {});
  const friday = addDays(monday, 4);
  const day = params.get('day') ?? (monday <= today && today <= friday ? today : monday);
  const month = monthRange(view === 'day' ? day : monday);
  const [rangeStart, rangeDays] =
    view === 'day' ? [day, 1] : view === 'month' ? [month.start, month.days] : [monday, 5];
  const { occurrences, from, to } = useWeekData(rangeStart, rangeDays);
  const qc = useQueryClient();
  const scope = useScopeDialog();
  const [adding, setAdding] = useState(false);
  const [adopting, setAdopting] = useState<Occurrence | null>(null);
  const [agenda, setAgenda] = useState(false);
  const ai = useAiFeatures();
  const tray = useCommand<TrayItem[]>('schedule.unscheduled', {});
  const toast = useToast();
  const rangeKey = ['schedule.listRange', { from, to }];
  /** Keyboard path for dragging a tray item onto the grid: same block as a drop. */
  const placeFromTray = async (item: TrayItem, d: string, startMin: number) => {
    const category = (categories.data ?? []).find((c) => c.studentId === item.studentId && c.kind === 'academic');
    if (!category) return;
    try {
      await call('schedule.createBlock', {
        title: item.title,
        categoryId: category.id,
        startAt: zonedToUtc(d, startMin, tz),
        durationMin: item.minutes,
        studentIds: [item.studentId],
        ...(item.kind === 'lesson' ? { lessonId: item.id } : { assignmentId: item.id }),
      });
      toast.show(t('week.placed', { title: item.title }));
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    } finally {
      await qc.invalidateQueries({ predicate: (q) => String(q.queryKey[0]).startsWith('schedule.') });
    }
  };
  /** Plan → Now → Done → Plan, saved per occurrence with an optimistic update. */
  const cycle = async (o: Occurrence) => {
    const status = NEXT_STATUS[o.status];
    const before = qc.getQueryData<Occurrence[]>(rangeKey);
    qc.setQueryData<Occurrence[]>(rangeKey, (list) =>
      (list ?? []).map((x) =>
        x.blockId === o.blockId && x.occurrenceStart === o.occurrenceStart ? { ...x, status } : x,
      ),
    );
    try {
      await call('schedule.setStatus', { blockId: o.blockId, occurrenceStart: o.occurrenceStart, status });
    } catch (err) {
      qc.setQueryData(rangeKey, before);
      toast.show((err as ApiError).message, { tone: 'error' });
    }
    await qc.invalidateQueries({
      predicate: (q) => ['schedule.totals', 'today.summary'].includes(String(q.queryKey[0])),
    });
  };
  const refreshSchedule = () =>
    qc.invalidateQueries({ predicate: (q) => String(q.queryKey[0]).startsWith('schedule.') });
  /** Shift every student's unfinished lesson/assignment blocks from today forward; undoable. */
  const shiftForward = async () => {
    try {
      const moves: ShiftMove[] = [];
      for (const s of students.data ?? []) {
        const r = await call<{ moves: ShiftMove[] }>('schedule.shiftForward', { studentId: s.id, fromDate: today });
        moves.push(...r.moves);
      }
      await refreshSchedule();
      if (moves.length === 0) return toast.show(t('week.shiftNone'));
      toast.show(t('week.shiftDone', { n: moves.length }), {
        action: {
          label: t('common.undo'),
          onClick: async () => {
            for (const m of [...moves].reverse()) {
              await call('schedule.moveOccurrence', {
                blockId: m.blockId,
                occurrenceStart: m.occurrenceStart,
                newStart: m.from,
                scope: m.recurring ? 'this' : 'all',
              });
            }
            await refreshSchedule();
          },
        },
      });
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };
  const conflicts = useCommand<Conflict[]>('schedule.conflicts', { from, to }, { enabled: !!household.data });

  const go = (next: Partial<{ week: string; view: View; day: string }>) => {
    const p = new URLSearchParams(params);
    for (const [k, v] of Object.entries(next)) p.set(k, v);
    setParams(p);
  };

  /** Prev/Next: a week, a day or a month depending on the view. */
  const step = (dir: 1 | -1) => {
    if (view === 'day') {
      const d = addDays(day, dir);
      return go({ day: d, week: mondayOf(d) });
    }
    if (view === 'month') {
      const anchor = dir > 0 ? addDays(month.start, month.days + 7) : addDays(month.start, -1);
      const first = anchor.slice(0, 8) + '01';
      return go({ week: mondayOf(first), day: first });
    }
    go({ week: addDays(monday, 7 * dir) });
  };

  const geometry: GridGeometry = useMemo(
    () => ({
      days: view === 'day' ? [day] : [0, 1, 2, 3, 4].map((i) => addDays(monday, i)),
      students: students.data ?? [],
      dayStartMin: parseHm(household.data?.dayStart ?? '08:00'),
      dayEndMin: parseHm(household.data?.dayEnd ?? '15:00'),
    }),
    [monday, day, view, students.data, household.data],
  );

  const eyebrow = termWeekLabel(terms.data ?? [], monday) ?? t('week.noTerm');
  const showExternal = (occurrences.data ?? []).some((o) => o.source === 'external');

  return (
    <main className="page" style={{ gap: 16 }}>
      <header className="page-header">
        <div className="titles">
          <span className="eyebrow">{eyebrow}</span>
          <h1>
            {view === 'day' ? longDate(day) : view === 'month' ? monthName(month.month + '-01') : weekTitle(monday)}
          </h1>
        </div>
        <div className="row">
          <Button aria-label={t(`week.prevLabel_${view}`)} onClick={() => step(-1)}>
            {t('week.prev')}
          </Button>
          <Button onClick={() => go({ week: mondayOf(today), day: today })}>{t('week.thisWeek')}</Button>
          <Button aria-label={t(`week.nextLabel_${view}`)} onClick={() => step(1)}>
            {t('week.next')}
          </Button>
          <SegmentedControl
            label={t('week.view')}
            value={view}
            onChange={(v) => go({ view: v })}
            options={[
              { value: 'day', label: t('week.day') },
              { value: 'week', label: t('week.week') },
              { value: 'month', label: t('week.month') },
            ]}
          />
          {ai.isOn('coop_agenda') && <Button onClick={() => setAgenda(true)}>{t('week.coopAgendaAI')}</Button>}
          <Button onClick={() => void shiftForward()}>{t('week.shift')}</Button>
          <Button variant="primary" onClick={() => setAdding(true)}>
            {t('week.addBlock')}
          </Button>
        </div>
      </header>
      <Legend students={students.data ?? []} showExternal={showExternal} />
      {view === 'month' ? (
        <MonthView
          date={month.month + '-01'}
          today={today}
          tz={tz}
          occurrences={occurrences.data ?? []}
          onPick={(d) => go({ view: 'day', day: d, week: mondayOf(d) })}
        />
      ) : (
        <PlannerBoard
          geometry={geometry}
          tz={tz}
          today={today}
          occurrences={occurrences.data ?? []}
          categories={categories.data ?? []}
          conflicts={conflicts.data ?? []}
          rangeKey={rangeKey}
          onCycle={(o) => void cycle(o)}
          onAdopt={(o) => setAdopting(o)}
          requestScope={scope.request}
          aside={
            <aside className="week-aside">
              <Tray
                items={tray.data ?? []}
                students={students.data ?? []}
                days={geometry.days.map((d) => ({ value: d, label: longDate(d) }))}
                onPlace={placeFromTray}
              />
              <RhythmsPanel monday={monday} />
              <PlanWithAi monday={monday} today={today} tz={tz} students={students.data ?? []} />
              <TotalsPanel from={from} to={to} students={students.data ?? []} />
            </aside>
          }
        />
      )}
      {scope.dialog}
      {agenda && (
        <CoopAgendaDialog
          occurrences={occurrences.data ?? []}
          categories={categories.data ?? []}
          tz={tz}
          onClose={() => setAgenda(false)}
        />
      )}
      {adopting && <AdoptDialog occ={adopting} categories={categories.data ?? []} onClose={() => setAdopting(null)} />}
      {adding && (
        <AddBlockDialog
          open
          onClose={() => setAdding(false)}
          students={students.data ?? []}
          categories={categories.data ?? []}
          defaultDate={monday <= today && today <= addDays(monday, 4) ? today : monday}
          dayStart={household.data?.dayStart ?? '08:00'}
          tz={tz}
        />
      )}
    </main>
  );
}
