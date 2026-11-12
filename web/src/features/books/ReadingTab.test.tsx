import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderAt, signedInGuardian } from '../../test/render';
import { ReadingTab } from './ReadingTab';

const book = (id: string, title: string, pages: number | null = null) => ({
  id,
  isbn: null,
  title,
  authors: null,
  publisher: null,
  pages,
  kind: 'reading' as const,
});

test('reading now, finished rows with check status, and logging a session', async () => {
  const calls = signedInGuardian({
    'reading.list': (p: { studentId: string }) =>
      p.studentId === 'eli'
        ? [
            {
              id: 'r1',
              studentId: 'eli',
              bookId: 'b1',
              status: 'reading',
              startedOn: '2026-11-01',
              finishedOn: null,
              rating: null,
              readTogether: false,
              book: book('b1', 'Treasure Island', 304),
              minutes: 140,
              pagesRead: 120,
              chaptersRead: 9,
              daysToFinish: null,
              sessions: [],
              checks: [],
            },
            {
              id: 'r2',
              studentId: 'eli',
              bookId: 'b2',
              status: 'finished',
              startedOn: '2026-10-01',
              finishedOn: '2026-10-12',
              rating: 5,
              readTogether: false,
              book: book('b2', 'The Wind in the Willows'),
              minutes: 300,
              pagesRead: 200,
              chaptersRead: 12,
              daysToFinish: 12,
              sessions: [],
              checks: [{ id: 'k', readingEntryId: 'r2', kind: 'questions', prompt: 'Q', status: 'waiting' }],
            },
          ]
        : [],
    'reading.stats': (p: { studentId: string }) => ({ booksFinished: p.studentId === 'eli' ? 1 : 0 }),
    'reading.logSession': {},
  });
  const { container } = renderAt(<ReadingTab />);
  const eli = await screen.findByRole('region', { name: 'Eli' });
  expect(await within(eli).findByText('Treasure Island')).toBeInTheDocument();
  expect(within(eli).getByText('p. 120 of 304 · started Nov 1')).toBeInTheDocument();
  expect(within(eli).getByText('Oct 1 – Oct 12 · 12 days')).toBeInTheDocument();
  expect(within(eli).getByText('Check waiting')).toBeInTheDocument();
  expect(await within(eli).findByText('1 books this term')).toBeInTheDocument();
  fireEvent.click(within(eli).getByRole('button', { name: 'Log reading' }));
  const dialog = screen.getByRole('dialog', { name: 'Log reading · Treasure Island' });
  fireEvent.change(within(dialog).getByLabelText('Pages'), { target: { value: '15' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Log it' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'reading.logSession')).toBe(true));
  expect(calls.find((c) => c.command === 'reading.logSession')?.payload).toMatchObject({
    entryId: 'r1',
    minutes: 20,
    pages: 15,
  });
  expect(await axeViolations(container)).toEqual([]);
});
