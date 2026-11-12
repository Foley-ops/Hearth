import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { categories, weekOccurrences } from './fixtures';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderAt, signedInGuardian } from '../../test/render';
import { WeekPage } from './WeekPage';

export const household = {
  id: 'h1',
  name: 'Demo Homeschool',
  timezone: 'America/Chicago',
  dayStart: '08:00',
  dayEnd: '15:00',
};

export const terms = [
  {
    id: 't1',
    name: 'Fall term',
    startDate: '2026-08-17',
    endDate: '2026-12-18',
    schoolDays: 'MO,TU,WE,TH,FR',
    breaks: [],
  },
];

export function weekApi(extra: Record<string, unknown> = {}) {
  return signedInGuardian({
    'household.get': household,
    'term.list': terms,
    'category.list': [],
    'schedule.listRange': [],
    'schedule.conflicts': [],
    'schedule.totals': {
      done: 0,
      total: 0,
      students: [],
      togetherMin: 0,
      lifeMin: 0,
      mealMin: 0,
      otherMin: 0,
    },
    'rhythm.list': [],
    'schedule.unscheduled': [],
    'lesson.list': [],
    'assignment.list': [],
    ...extra,
  });
}

test('tapping the pill cycles Plan → Now → Done', async () => {
  const occurrences = weekOccurrences.map((o) => ({ ...o }));
  const calls = weekApi({
    'schedule.listRange': () => occurrences,
    'category.list': categories,
    'schedule.setStatus': (p: { blockId: string; status: 'now' | 'done' | 'planned' }) => {
      const o = occurrences.find((x) => x.blockId === p.blockId)!;
      o.status = p.status;
      return { ok: true };
    },
  });
  renderAt(<WeekPage />, '/week?week=2026-11-09');
  fireEvent.click(await screen.findByRole('button', { name: 'Phonics & reading: Plan. Change status' }));
  expect(await screen.findByRole('button', { name: 'Phonics & reading: Now. Change status' })).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Phonics & reading: Now. Change status' }));
  expect(await screen.findByRole('button', { name: 'Phonics & reading: Done. Change status' })).toBeInTheDocument();
  const sent = calls.filter((c) => c.command === 'schedule.setStatus').map((c) => c.payload.status);
  expect(sent).toEqual(['now', 'done']);
  expect(calls.find((c) => c.command === 'schedule.setStatus')?.payload).toEqual({
    blockId: 'phonics',
    occurrenceStart: '2026-11-12T14:30:00Z',
    status: 'now',
  });
});

test('Shift unfinished forward calls the API and summarizes the moves', async () => {
  const calls = weekApi({
    'schedule.shiftForward': (p: { studentId: string }) => ({
      moves:
        p.studentId === 'eli'
          ? [
              {
                blockId: 'b1',
                occurrenceStart: '2026-11-13T15:00:00Z',
                recurring: false,
                title: '4.3',
                from: '2026-11-12T15:00:00Z',
                to: '2026-11-13T15:00:00Z',
              },
            ]
          : [],
    }),
    'schedule.moveOccurrence': {},
  });
  renderAt(<WeekPage />, '/week?week=2026-11-09');
  await screen.findByText('Fall term · week 13');
  await screen.findAllByText('June');
  fireEvent.click(screen.getByRole('button', { name: 'Shift unfinished forward' }));
  expect(await screen.findByText('Shifted 1 unfinished items forward.')).toBeInTheDocument();
  expect(calls.filter((c) => c.command === 'schedule.shiftForward').map((c) => c.payload.studentId)).toEqual([
    'eli',
    'june',
  ]);
  fireEvent.click(screen.getByRole('button', { name: 'Undo' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'schedule.moveOccurrence')).toBe(true));
  expect(calls.find((c) => c.command === 'schedule.moveOccurrence')?.payload).toEqual({
    blockId: 'b1',
    occurrenceStart: '2026-11-13T15:00:00Z',
    newStart: '2026-11-12T15:00:00Z',
    scope: 'all',
  });
});

test('Day view shows one day; Month view shows counts and opens a day', async () => {
  weekApi({ 'schedule.listRange': weekOccurrences, 'category.list': categories });
  const { container } = renderAt(<WeekPage />, '/week?week=2026-11-09&view=day&day=2026-11-12');
  expect(await screen.findByRole('heading', { name: 'Thursday, November 12' })).toBeInTheDocument();
  expect(await screen.findByText('Math (independent)')).toBeInTheDocument();
  expect(container.querySelectorAll('[data-cell^="2026-11-12:0:"]')).toHaveLength(14);
  expect(container.querySelectorAll('[data-cell^="2026-11-13:0:"]')).toHaveLength(0);
  fireEvent.click(screen.getByRole('button', { name: 'Month' }));
  expect(await screen.findByRole('heading', { name: 'November 2026' })).toBeInTheDocument();
  expect(await screen.findByText('4 blocks · 1 done')).toBeInTheDocument();
  const tenth = screen.getAllByRole('button').find((b) => b.textContent?.startsWith('10 Tuesday, November 10'));
  fireEvent.click(tenth!);
  expect(await screen.findByRole('heading', { name: 'Tuesday, November 10' })).toBeInTheDocument();
});

test('renders header, lanes for two students and 14 rows for 8:00–15:00', async () => {
  weekApi();
  const { container } = renderAt(<WeekPage />, '/week?week=2026-11-09');
  expect(await screen.findByRole('heading', { name: 'Week of Nov 9 – 13, 2026' })).toBeInTheDocument();
  expect(await screen.findByText('Fall term · week 13')).toBeInTheDocument();
  const grid = screen.getByRole('region', { name: 'Week grid' });
  expect(await within(grid).findAllByText('Eli')).toHaveLength(5);
  expect(within(grid).getAllByText('June')).toHaveLength(5);
  const firstColumnCells = container.querySelectorAll('[data-cell^="2026-11-09:0:"]');
  expect(firstColumnCells).toHaveLength(14);
  expect(within(grid).getByText('8:00')).toBeInTheDocument();
  expect(within(grid).getByText('2:00')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Week' })).toHaveAttribute('aria-pressed', 'true');
  expect(screen.getByText(/Drag a block to move it/)).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});
