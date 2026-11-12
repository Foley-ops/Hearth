import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { mockApi, renderRoutes, studentStatus } from '../../test/render';
import { StudentBooks } from './StudentBooks';
import { StudentShell } from './StudentShell';

const routes = [
  { path: '/student', element: <StudentShell />, children: [{ path: 'books', element: <StudentBooks /> }] },
];

const book = (id: string, title: string, kind = 'reading') => ({
  id,
  isbn: null,
  title,
  authors: null,
  publisher: null,
  pages: null,
  kind,
});
const entry = (id: string, title: string, status: string, finishedOn: string | null = null) => ({
  id,
  studentId: 'eli',
  bookId: 'b' + id,
  status,
  startedOn: '2026-10-28',
  finishedOn,
  rating: null,
  readTogether: false,
  book: book('b' + id, title),
  minutes: 140,
  pagesRead: 0,
  chaptersRead: 11,
  daysToFinish: null,
  sessions: [],
});

test('reading now with a reading log, finished list, read-only textbook progress', async () => {
  const calls = mockApi({
    'auth.status': studentStatus('eli'),
    'reading.list': [
      entry('r1', 'Treasure Island', 'reading'),
      entry('r2', 'Charlotte’s Web', 'finished', '2026-10-20'),
    ],
    'textbook.list': [
      {
        id: 't1',
        bookId: 'bt',
        studentId: 'eli',
        courseId: 'c1',
        series: null,
        seriesPosition: null,
        status: 'in_use',
        startedOn: '2026-09-01',
        finishedOn: null,
        paceUnitsPerWeek: 3,
        book: book('bt', 'Prealgebra', 'textbook'),
        companions: [],
        courseTitle: 'Math 5',
      },
    ],
    'textbook.projection': {
      done: 4,
      total: 15,
      unitKind: 'chapter',
      pace: 1,
      currentChapter: '5',
      projectedFinish: null,
    },
    'reading.logSession': { id: 's1' },
  });
  const { container } = renderRoutes(routes, '/student/books');
  expect(await screen.findByText('Treasure Island')).toBeInTheDocument();
  expect(screen.getByText('11 chapters · 140 min so far')).toBeInTheDocument();
  expect(screen.getByText('Charlotte’s Web')).toBeInTheDocument();
  expect(calls.find((c) => c.command === 'reading.list')?.payload).toEqual({ studentId: 'eli' });
  expect(calls.find((c) => c.command === 'textbook.list')?.payload).toEqual({ studentId: 'eli' });

  const tb = await screen.findByRole('progressbar', { name: 'Progress in Prealgebra' });
  expect(tb).toHaveAttribute('aria-valuenow', '27');
  expect(screen.getByText(/4 of 15 chapters done · now on 5/)).toBeInTheDocument();
  // Textbook progress is read-only for students.
  expect(screen.queryByRole('button', { name: /finish|status|edit/i })).not.toBeInTheDocument();

  const form = screen.getByRole('form', { name: 'Log reading for Treasure Island' });
  fireEvent.change(within(form).getByLabelText('Minutes'), { target: { value: '25' } });
  fireEvent.click(within(form).getByRole('button', { name: 'Log reading' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'reading.logSession')?.payload).toMatchObject({
      entryId: 'r1',
      minutes: 25,
      chapters: 1,
    }),
  );
  expect(await screen.findByText('Logged!')).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});
