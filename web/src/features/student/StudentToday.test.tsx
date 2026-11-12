import { fireEvent, screen, waitFor } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { mockApi, renderRoutes } from '../../test/render';
import { occ } from '../week/fixtures';
import { StudentShell } from './StudentShell';
import { studentStatus } from './StudentShell.test';
import { isNow, StudentToday } from './StudentToday';

const routes = [
  { path: '/student', element: <StudentShell />, children: [{ path: 'today', element: <StudentToday /> }] },
];

test('isNow uses status or the clock', () => {
  const o = occ({ blockId: 'b', start: '2026-11-12T15:00:00Z', title: 'x', durationMin: 60 });
  expect(isNow(o, Date.parse('2026-11-12T15:30:00Z'))).toBe(true);
  expect(isNow(o, Date.parse('2026-11-12T17:00:00Z'))).toBe(false);
  expect(isNow({ ...o, status: 'now' }, 0)).toBe(true);
});

test('own and together blocks with times; checking off own blocks', async () => {
  const blocks = [
    occ({
      blockId: 'read',
      start: '2026-11-12T14:00:00Z',
      durationMin: 30,
      title: 'Read-aloud & history',
      together: true,
      status: 'done',
    }),
    occ({
      blockId: 'math',
      start: '2026-11-12T14:30:00Z',
      title: 'Math (independent)',
      studentIds: ['eli'],
      status: 'now',
    }),
  ];
  const calls = mockApi({
    'auth.status': studentStatus('eli'),
    'schedule.listRange': blocks,
    'schedule.setStatus': { ok: true },
  });
  const { container } = renderRoutes(routes, '/student/today');
  expect(await screen.findByText('Math (independent)')).toBeInTheDocument();
  expect(screen.getByText('8:30–9:30')).toBeInTheDocument();
  expect(screen.getByText('Now')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Mark Read-aloud & history done' })).not.toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Mark Math (independent) done' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'schedule.setStatus')).toBe(true));
  expect(calls.find((c) => c.command === 'schedule.setStatus')?.payload).toEqual({
    blockId: 'math',
    occurrenceStart: '2026-11-12T14:30:00Z',
    status: 'done',
  });
  expect(await axeViolations(container)).toEqual([]);
});

test('no check-off when the guardian turned self-marking off', async () => {
  mockApi({
    'auth.status': studentStatus('eli', { canSelfMark: false }),
    'schedule.listRange': [occ({ blockId: 'm', start: '2026-11-12T14:30:00Z', title: 'Math', studentIds: ['eli'] })],
  });
  renderRoutes(routes, '/student/today');
  expect(await screen.findByText('Math')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Mark Math done' })).not.toBeInTheDocument();
});
