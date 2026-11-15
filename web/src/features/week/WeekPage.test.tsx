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

const coopCategory = {
  id: 'c-coop',
  key: 'coop',
  label: 'Co-op',
  kind: 'coop',
  studentId: null,
  colorBg: '#F1EEE8',
  colorFg: '#4A4337',
  complianceSubjectsJson: '[]',
};
const coopSession = {
  ...weekOccurrences[0],
  blockId: 'coop1',
  occurrenceStart: '2026-11-11T15:00:00Z',
  start: '2026-11-11T15:00:00Z',
  end: '2026-11-11T16:30:00Z',
  durationMin: 90,
  title: 'Co-op morning',
  categoryId: 'c-coop',
  together: true,
  studentIds: [],
  notes: 'Mia’s mom can’t come',
};
const agendaOn = {
  'ai.features': { features: [{ key: 'coop_agenda', label: 'Co-op agenda' }], inbox: true },
  'ai.run': { runId: 'run1' },
  'ai.run.poll': {
    seq: 1,
    done: true,
    result: { draftIds: ['d1'], summary: 'Nature journaling co-op', status: 'pending' },
    error: null,
  },
};

test('co-op agenda (AI): the header button shows only when on', async () => {
  for (const [why, features, shown] of [
    ['off', { features: [], inbox: true }, false],
    ['on', agendaOn['ai.features'], true],
  ] as const) {
    const calls = weekApi({ 'ai.features': features });
    const view = renderAt(<WeekPage />, '/week?week=2026-11-09');
    expect(await screen.findByRole('heading', { name: 'Week of Nov 9 – 13, 2026' })).toBeInTheDocument();
    await waitFor(() => expect(calls.some((c) => c.command === 'ai.features')).toBe(true));
    if (shown) await screen.findByRole('button', { name: 'Co-op agenda (AI)' });
    expect(screen.queryByRole('button', { name: 'Co-op agenda (AI)' }) !== null, why).toBe(shown);
    view.unmount();
  }
});

test('co-op agenda (AI): the dialog lists only co-op sessions and asks for the picked one', async () => {
  const calls = weekApi({
    ...agendaOn,
    'category.list': [...categories, coopCategory],
    'schedule.listRange': [...weekOccurrences, coopSession],
  });
  renderAt(<WeekPage />, '/week?week=2026-11-09');
  await screen.findByText('Co-op morning');
  fireEvent.click(await screen.findByRole('button', { name: 'Co-op agenda (AI)' }));
  const dialog = screen.getByRole('dialog', { name: 'Plan a co-op session' });
  const session = within(dialog).getByLabelText('Co-op session');
  const options = within(session)
    .getAllByRole('option')
    .map((o) => o.textContent);
  expect(options).toEqual(['None picked', 'Co-op morning · Wed Nov 11, 9:00–10:30']);
  const go = within(dialog).getByRole('button', { name: 'Co-op agenda (AI)' });
  expect(go).toBeDisabled();
  expect(within(dialog).getByText(/Don't include health or learning details/)).toBeInTheDocument();
  fireEvent.change(session, { target: { value: 'coop1|2026-11-11T15:00:00Z' } });
  expect(within(dialog).getByLabelText('Minutes')).toHaveValue(90);
  fireEvent.change(within(dialog).getByLabelText('Topic'), { target: { value: 'Nature journaling' } });
  fireEvent.change(within(dialog).getByLabelText('Ages'), { target: { value: '6–10' } });
  expect(go).toBeEnabled();
  fireEvent.click(go);
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: {
        feature: 'coop_agenda',
        input: { topic: 'Nature journaling', blockId: 'coop1', minutes: 90, ages: '6–10' },
      },
    }),
  );
  expect(await within(dialog).findByText(/Draft ready: Nature journaling co-op/)).toBeInTheDocument();
  // Too long a session can't be asked for.
  fireEvent.change(within(dialog).getByLabelText('Minutes'), { target: { value: '300' } });
  expect(within(dialog).getByText('Use 15 to 240 minutes')).toBeInTheDocument();
  expect(go).toBeDisabled();
  expect(await axeViolations(dialog)).toEqual([]);
});

test('a tray item placed from the keyboard can be undone from the toast', async () => {
  const calls = weekApi({
    'category.list': categories,
    'schedule.unscheduled': [
      {
        kind: 'lesson',
        id: 'l1',
        title: 'Fractions review',
        studentId: 'eli',
        courseId: 'm5',
        courseTitle: 'Math 5',
        minutes: 45,
        carriedFrom: null,
      },
    ],
    'schedule.createBlock': { id: 'b-new' },
    'schedule.deleteBlock': { ok: true },
  });
  renderAt(<WeekPage />, '/week?week=2026-11-09');
  fireEvent.click(await screen.findByRole('button', { name: 'Schedule… Fractions review' }));
  const dialog = await screen.findByRole('dialog', { name: 'Schedule Fractions review' });
  fireEvent.change(within(dialog).getByLabelText('Day'), { target: { value: '2026-11-10' } });
  fireEvent.change(within(dialog).getByLabelText('Start time'), { target: { value: '10:30' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Place it' }));
  expect(await screen.findByText('Fractions review is on the planner.')).toBeInTheDocument();
  expect(calls.find((c) => c.command === 'schedule.createBlock')?.payload).toMatchObject({
    startAt: '2026-11-10T16:30:00Z',
    lessonId: 'l1',
  });
  fireEvent.click(screen.getByRole('button', { name: 'Undo' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'schedule.deleteBlock')?.payload).toEqual({ id: 'b-new', undo: true }),
  );
});
