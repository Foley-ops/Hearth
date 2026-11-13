import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { mockApi, renderAt, renderRoutes, signedInGuardian, studentStatus } from '../../test/render';
import { StudentProgressOptions } from '../settings/StudentProgressOptions';
import { StudentProgress, type StudentView } from './StudentProgress';
import { StudentShell } from './StudentShell';

const view: StudentView = {
  enabled: true,
  younger: false,
  shelf: [
    { title: 'Peter Pan', finishedOn: '2026-09-08', days: 8 },
    { title: 'Black Beauty', finishedOn: '2026-10-20', days: 16 },
  ],
  stickers: 2,
  readingNow: 'Treasure Island',
  streakDays: 9,
  fastestBook: { title: 'Peter Pan', finishedOn: '2026-09-08', days: 8 },
  longestBook: { title: 'Black Beauty', finishedOn: '2026-10-20', days: 16 },
  textbooks: [{ title: 'Prealgebra', done: 21, total: 83, doneThisWeek: 3, gettingFaster: false }],
  courses: [],
};

function shell(v: StudentView) {
  const calls = mockApi({ 'auth.status': studentStatus('eli'), 'progress.studentView': v });
  const r = renderRoutes(
    [
      {
        path: '/student',
        element: <StudentShell />,
        children: [
          { path: 'progress', element: <StudentProgress /> },
          { path: 'today', element: <p>Today page</p> },
        ],
      },
    ],
    '/student/progress',
  );
  return { ...r, calls };
}

test('growth, not alarms: shelf, streak, bests, textbook; classes until a guardian turns arrows on', async () => {
  const { container } = shell(view);
  expect(await screen.findByRole('heading', { level: 1, name: 'My progress' })).toBeInTheDocument();
  expect(screen.getByRole('heading', { name: '2 books finished this term' })).toBeInTheDocument();
  expect(within(screen.getByRole('list', { name: 'Books finished this term' })).getAllByRole('listitem')).toHaveLength(
    2,
  );
  expect(screen.getByText('Reading now: Treasure Island')).toBeInTheDocument();
  expect(screen.getByText('9 days')).toBeInTheDocument();
  expect(screen.getByText('16 days, and you finished it')).toBeInTheDocument();
  expect(screen.getByText('3 sections done this week')).toBeInTheDocument();
  expect(screen.getByRole('progressbar', { name: '21 of 83 sections' })).toBeInTheDocument();
  expect(screen.getByText(/Ask your parent about how your classes are going/)).toBeInTheDocument();
  expect(screen.queryByText(/flag|percentile|June/i)).toBeNull();
  // The tab shows because it is turned on.
  expect(screen.getByRole('link', { name: 'My progress' })).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});

test('class trend arrows when the guardian allows them', async () => {
  shell({ ...view, courses: [{ title: 'Math 5', direction: 'up' }] });
  expect(await screen.findByText(/Math 5: going up/)).toBeInTheDocument();
});

test('the younger-student page is the shelf and stickers only', async () => {
  shell({ ...view, younger: true, textbooks: [], fastestBook: null, longestBook: null });
  expect(await screen.findByText('2 books finished!')).toBeInTheDocument();
  expect(screen.queryByText('Reading streak')).toBeNull();
  expect(screen.getByRole('list', { name: 'Books finished this term' })).toBeInTheDocument();
});

test('hidden when disabled: no tab, and the page sends the student back to Today', async () => {
  shell({ ...view, enabled: false });
  expect(await screen.findByText('Today page')).toBeInTheDocument();
  expect(screen.queryByRole('link', { name: 'My progress' })).toBeNull();
});

test('Settings → Students: a guardian turns each child’s page on and chooses what it shows', async () => {
  let saved: Record<string, unknown> = { enabled: false, showGrades: false, younger: false };
  const calls = signedInGuardian({
    'progress.studentOptions': () => saved,
    'progress.setStudentOptions': (p: Record<string, unknown>) => {
      saved = { enabled: p.enabled, showGrades: p.showGrades, younger: p.younger };
      return saved;
    },
  });
  const { container } = renderAt(<StudentProgressOptions />);
  const eli = await screen.findByRole('group', { name: 'Eli' });
  expect(within(eli).getByLabelText('Show a trend arrow for each class')).toBeDisabled();
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.click(within(eli).getByLabelText('Let Eli see their progress page'));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'progress.setStudentOptions')?.payload).toEqual({
      studentId: 'eli',
      enabled: true,
      showGrades: false,
      younger: false,
    }),
  );
});
