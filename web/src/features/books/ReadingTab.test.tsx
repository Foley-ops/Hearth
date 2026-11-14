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

const readingNow = (chaptersRead: number) => ({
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
  chaptersRead,
  daysToFinish: null,
  sessions: [],
  checks: [],
});

test('chapter questions and narration prompts (AI): hidden when off; when on, they ask for the chapter', async () => {
  const handlers = (on: string[]) => ({
    'reading.list': (p: { studentId: string }) => (p.studentId === 'eli' ? [readingNow(2)] : []),
    'reading.stats': { booksFinished: 0 },
    'ai.features': { features: on.map((key) => ({ key, label: key })), inbox: true },
    'ai.run': { runId: 'run1' },
    'ai.run.poll': {
      seq: 1,
      done: true,
      result: { draftIds: ['d1'], summary: 'Chapter 4 questions: Treasure Island', status: 'pending' },
      error: null,
    },
  });

  signedInGuardian(handlers([]));
  const off = renderAt(<ReadingTab />);
  const eliOff = await screen.findByRole('region', { name: 'Eli' });
  expect(await within(eliOff).findByText('Treasure Island')).toBeInTheDocument();
  expect(within(eliOff).queryByLabelText('Chapter of Treasure Island to ask about')).toBeNull();
  expect(within(eliOff).queryByRole('button', { name: 'Chapter questions (AI)' })).toBeNull();
  expect(within(eliOff).queryByRole('button', { name: 'Narration prompts (AI)' })).toBeNull();
  off.unmount();

  const calls = signedInGuardian(handlers(['comprehension_questions', 'narration_prompts']));
  const { container } = renderAt(<ReadingTab />);
  const eli = await screen.findByRole('region', { name: 'Eli' });
  const chapter = await within(eli).findByLabelText('Chapter of Treasure Island to ask about');
  expect(chapter).toHaveValue(2);
  fireEvent.change(chapter, { target: { value: '4' } });
  fireEvent.click(within(eli).getByRole('button', { name: 'Chapter questions (AI)' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'comprehension_questions', input: { entryId: 'r1', chapter: 4 } },
    }),
  );
  expect(await within(eli).findByText(/Draft ready: Chapter 4 questions: Treasure Island/)).toBeInTheDocument();

  fireEvent.change(within(eli).getByLabelText('How Treasure Island is narrated'), { target: { value: 'written' } });
  fireEvent.click(within(eli).getByRole('button', { name: 'Narration prompts (AI)' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'narration_prompts', input: { entryId: 'r1', chapter: 4, mode: 'written' } },
    }),
  );

  // A chapter outside 1–500 can't be asked for.
  fireEvent.change(chapter, { target: { value: '0' } });
  expect(within(eli).getByRole('button', { name: 'Chapter questions (AI)' })).toBeDisabled();
  expect(await axeViolations(container)).toEqual([]);
});

test('only narration on: no questions button, and the chapter defaults to 1 before any chapter is logged', async () => {
  signedInGuardian({
    'reading.list': (p: { studentId: string }) => (p.studentId === 'eli' ? [readingNow(0)] : []),
    'reading.stats': { booksFinished: 0 },
    'ai.features': { features: [{ key: 'narration_prompts', label: 'Narration prompts' }], inbox: true },
  });
  renderAt(<ReadingTab />);
  const eli = await screen.findByRole('region', { name: 'Eli' });
  expect(await within(eli).findByRole('button', { name: 'Narration prompts (AI)' })).toBeInTheDocument();
  expect(within(eli).queryByRole('button', { name: 'Chapter questions (AI)' })).toBeNull();
  expect(within(eli).getByLabelText('Chapter of Treasure Island to ask about')).toHaveValue(1);
});

test('adapt a passage (AI): hidden when off; when on, a dialog sends the passage, level and mode', async () => {
  const handlers = (on: boolean) => ({
    'reading.list': [],
    'reading.stats': { booksFinished: 0 },
    'ai.features': { features: on ? [{ key: 'leveled_text', label: 'Leveled text' }] : [], inbox: true },
    'ai.run': { runId: 'run1' },
    'ai.run.poll': {
      seq: 1,
      done: true,
      result: { draftIds: ['d1'], summary: 'Leveled text: The Lighthouse (easier)', status: 'pending' },
      error: null,
    },
  });

  signedInGuardian(handlers(false));
  const off = renderAt(<ReadingTab />);
  const eliOff = await screen.findByRole('region', { name: 'Eli' });
  expect(await within(eliOff).findByText('Nothing in progress. Add a book to start the log.')).toBeInTheDocument();
  expect(within(eliOff).queryByRole('button', { name: 'Adapt a passage (AI)' })).toBeNull();
  off.unmount();

  const calls = signedInGuardian(handlers(true));
  renderAt(<ReadingTab />);
  const june = await screen.findByRole('region', { name: 'June' });
  fireEvent.click(await within(june).findByRole('button', { name: 'Adapt a passage (AI)' }));
  const dialog = screen.getByRole('dialog', { name: 'Adapt a passage for June' });
  expect(
    within(dialog).getByText(/Don't paste pages from a textbook. Hearth doesn't keep the passage./),
  ).toBeInTheDocument();
  // The level starts from the student's grade label; the passage must be long enough.
  expect(within(dialog).getByLabelText('Reading level')).toHaveValue('1st grade');
  const run = within(dialog).getByRole('button', { name: 'Adapt it (AI)' });
  fireEvent.change(within(dialog).getByLabelText('Passage'), { target: { value: 'Too short.' } });
  expect(run).toBeDisabled();
  const passage = 'The lighthouse stood on a rocky point at the edge of the bay, and its lamp shone all night.';
  fireEvent.change(within(dialog).getByLabelText('Passage'), { target: { value: passage } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Scaffolded' }));
  expect(within(dialog).getByRole('button', { name: 'Scaffolded' })).toHaveAttribute('aria-pressed', 'true');
  fireEvent.click(run);
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'leveled_text', input: { passage, level: '1st grade', mode: 'scaffold' } },
    }),
  );
  expect(await within(dialog).findByText(/Draft ready: Leveled text: The Lighthouse \(easier\)/)).toBeInTheDocument();
  expect(await axeViolations(dialog)).toEqual([]);
  fireEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
  expect(screen.queryByRole('dialog')).toBeNull();
});
