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
  term: 'Fall term',
  showGrades: false,
  shelf: [
    { title: 'Peter Pan', finishedOn: '2026-09-08', days: 8 },
    { title: 'Black Beauty', finishedOn: '2026-10-20', days: 16 },
  ],
  stickers: 2,
  readingNow: 'Treasure Island',
  streakDays: 9,
  fastestBook: { title: 'Peter Pan', finishedOn: '2026-09-08', days: 8 },
  longestBook: { title: 'Black Beauty', finishedOn: '2026-10-20', days: 16 },
  textbooks: [
    {
      title: 'Prealgebra',
      done: 21,
      total: 83,
      doneThisWeek: 3,
      gettingFaster: false,
      chapters: [
        { n: 1, number: '1', title: 'Whole numbers', state: 'done' },
        { n: 2, number: '2', title: 'Integers', state: 'done' },
        { n: 3, number: '3', title: 'Fractions', state: 'current' },
        { n: 4, number: '4', title: 'Decimals', state: 'todo' },
      ],
    },
  ],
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
  expect(screen.getByText('Fall term')).toBeInTheDocument();
  const shelf = screen.getByRole('region', { name: '2 books finished this term' });
  // Two spines, plus the dashed "+" slot for the next book (hidden from assistive tech).
  expect(within(screen.getByRole('list', { name: 'Books finished this term' })).getAllByRole('listitem')).toHaveLength(
    2,
  );
  expect(shelf.querySelector('.spine-next')).toHaveAttribute('aria-hidden', 'true');
  expect(within(shelf).getByText('Reading now: Treasure Island')).toBeInTheDocument();
  // The streak and bests are tiles inside the shelf card; 9 of the 14 day squares are filled.
  expect(within(shelf).getByText('9 days')).toBeInTheDocument();
  expect(shelf.querySelectorAll('.streak-days span')).toHaveLength(14);
  expect(shelf.querySelectorAll('.streak-days span.on')).toHaveLength(9);
  expect(within(shelf).getByText('16 days, and you finished it')).toBeInTheDocument();
  const book = screen.getByRole('region', { name: 'Prealgebra' });
  expect(within(book).getByText('3 sections done this week')).toBeInTheDocument();
  expect(within(book).getByRole('progressbar', { name: '21 of 83 sections' })).toBeInTheDocument();
  expect(within(book).getByText('21 of 83 sections')).toBeInTheDocument();
  // The current chapter beside the count, and the chapter strip.
  expect(within(book).getByText('Chapter 3 · Fractions')).toBeInTheDocument();
  const strip = within(book).getByRole('list', { name: 'Chapters' });
  expect(within(strip).getAllByRole('listitem')).toHaveLength(4);
  expect(within(strip).getByText('Chapter 3 · Fractions: you are here')).toBeInTheDocument();
  expect(within(strip).getByText('Chapter 1 · Whole numbers: done')).toBeInTheDocument();
  expect(within(book).getByText('Steady work.').closest('.progress-note')).not.toBeNull();
  expect(screen.getByText(/Ask your parent about how your classes are going/)).toBeInTheDocument();
  expect(screen.queryByText(/flag|percentile|June/i)).toBeNull();
  // The tab shows because it is turned on.
  expect(screen.getByRole('link', { name: 'My progress' })).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});

test('class trend tiles when the guardian allows them', async () => {
  const { container } = shell({
    ...view,
    showGrades: true,
    textbooks: [{ ...view.textbooks[0], gettingFaster: true }],
    courses: [
      { title: 'Math 5', direction: 'up' },
      { title: 'Science 5', direction: 'steady' },
    ],
  });
  const tile = (await screen.findByText('Math 5')).closest('li');
  expect(tile).toHaveClass('trend-tile');
  expect(within(tile as HTMLElement).getByText(/going up/)).toHaveClass('trend-up');
  expect(screen.queryByText(/Ask your parent/)).toBeNull();
  expect(screen.getByText('Getting faster.')).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});

test('trends on but none yet: a neutral note, never "ask your parent"', async () => {
  shell({ ...view, showGrades: true, courses: [] });
  expect(await screen.findByText(/Your class trends will show here/)).toBeInTheDocument();
  expect(screen.queryByText(/Ask your parent/)).toBeNull();
});

test('a title with spaces names its card, and chapters show their printed numbers after an unnumbered intro', async () => {
  const { container } = shell({
    ...view,
    textbooks: [
      {
        ...view.textbooks[0],
        title: 'Sample Math 5',
        chapters: [
          { n: 1, number: null, title: 'Getting started', state: 'done' },
          { n: 2, number: '1', title: 'Place value', state: 'done' },
          { n: 3, number: '2', title: 'Fractions', state: 'current' },
        ],
      },
    ],
  });
  const book = await screen.findByRole('region', { name: 'Sample Math 5' });
  expect(within(book).getByText('Chapter 2 · Fractions')).toBeInTheDocument();
  const strip = within(book).getByRole('list', { name: 'Chapters' });
  expect(within(strip).getByText('Chapter 2 · Fractions: you are here')).toBeInTheDocument();
  expect(within(strip).getByText('Chapter 1 · Getting started: done')).toBeInTheDocument();
  expect(within(strip).getByText('Chapter 1 · Place value: done')).toBeInTheDocument();
  expect([...strip.querySelectorAll('[aria-hidden="true"]')].map((s) => s.textContent)).toEqual(['1', '1', '2']);
  expect(await axeViolations(container)).toEqual([]);
});

test('two books with the same title get their own heading ids', async () => {
  shell({ ...view, textbooks: [view.textbooks[0], { ...view.textbooks[0], doneThisWeek: 2 }] });
  const [a, b] = await screen.findAllByRole('region', { name: 'Prealgebra' });
  expect(a.getAttribute('aria-labelledby')).not.toEqual(b.getAttribute('aria-labelledby'));
  expect(within(b).getByText('2 sections done this week')).toBeInTheDocument();
});

test('no term today: no term label, and a book with no chapters has no strip', async () => {
  shell({ ...view, term: null, textbooks: [{ ...view.textbooks[0], chapters: [] }] });
  expect(await screen.findByRole('heading', { level: 1, name: 'My progress' })).toBeInTheDocument();
  expect(screen.queryByText('Fall term')).toBeNull();
  expect(screen.queryByRole('list', { name: 'Chapters' })).toBeNull();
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
