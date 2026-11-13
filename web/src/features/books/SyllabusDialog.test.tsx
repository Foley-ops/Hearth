import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderAt, signedInGuardian, type Handlers } from '../../test/render';
import { AiAction } from '../../components/ai/AiAction';
import { BooksPage } from './BooksPage';
import type { StructureNode, Textbook } from './types';

const book: Textbook = {
  id: 'tb1',
  bookId: 'b1',
  studentId: 'eli',
  courseId: 'm5',
  series: null,
  seriesPosition: null,
  status: 'in_use',
  startedOn: '2026-08-17',
  finishedOn: null,
  paceUnitsPerWeek: 4,
  book: { id: 'b1', isbn: null, title: 'Prealgebra', authors: null, publisher: null, pages: null, kind: 'textbook' },
  companions: [],
  courseTitle: 'Math 5',
} as unknown as Textbook;

const chapter: StructureNode = {
  id: 'c1',
  textbookId: 'tb1',
  parentId: null,
  kind: 'chapter',
  position: 1,
  number: '1',
  title: null,
  numbering: null,
  problemCount: null,
  pageFrom: null,
  pageTo: null,
  status: 'todo',
  children: [],
};

const term = (id: string, name: string, startDate: string, endDate: string) => ({
  id,
  name,
  startDate,
  endDate,
  schoolDays: 'MO,TU,WE,TH,FR',
  breaks: [],
});

/** An ended term, the one going on now (the default), and a later one. */
const terms = [
  term('fall', 'Last fall', '2025-08-18', '2025-12-19'),
  term('year', 'This year', '2026-08-17', '2099-06-01'),
  term('next', 'Later', '2099-08-01', '2100-05-01'),
];

function books(extra: Handlers, inbox = true) {
  return signedInGuardian({
    'textbook.list': [book],
    'course.list': [{ id: 'm5', title: 'Math 5' }],
    'structure.get': [chapter],
    'textbook.projection': {
      done: 0,
      total: 4,
      unitKind: 'section',
      pace: 4,
      currentChapter: '1',
      projectedFinish: null,
    },
    'answerKey.list': [],
    'household.get': { timezone: 'America/Chicago', dayStart: '08:00', dayEnd: '15:00' },
    'term.list': terms,
    'ai.features': { features: [{ key: 'syllabus', label: 'Syllabus builder' }], inbox },
    'ai.run': { runId: 'r1' },
    'ai.run.poll': {
      seq: 1,
      done: true,
      result: inbox
        ? { draftIds: ['d1', 'd2'], summary: 'Syllabus: Prealgebra · This year (Eli)', status: 'pending' }
        : { status: 'pending', count: 2 },
      error: null,
    },
    ...extra,
  });
}

const run = (calls: { command: string; payload: { input?: unknown } }[]) =>
  calls.find((c) => c.command === 'ai.run')?.payload;

test('"Draft a syllabus (AI)" shows on a textbook card only while the syllabus feature is on', async () => {
  books({ 'ai.features': { features: [{ key: 'weekly_digest', label: 'Weekly digest' }], inbox: true } });
  // Another feature's button shows, so the feature list has loaded.
  const off = renderAt(
    <>
      <BooksPage />
      <AiAction feature="weekly_digest" input={{}} label="Digest (AI)" />
    </>,
    '/books',
  );
  await screen.findByRole('button', { name: 'Digest (AI)' });
  const card = await screen.findByRole('article', { name: 'Prealgebra' });
  await within(card).findByRole('list', { name: 'Chapters' });
  expect(within(card).queryByRole('button', { name: /Draft a syllabus/ })).toBeNull();
  off.unmount();

  books({});
  renderAt(<BooksPage />, '/books');
  const on = await screen.findByRole('article', { name: 'Prealgebra' });
  expect(await within(on).findByRole('button', { name: 'Draft a syllabus (AI): Prealgebra' })).toBeInTheDocument();
});

test('a guardian picks the term, keeps the card’s pace and can ask for weekly blocks; nothing changes until accepted', async () => {
  const calls = books({});
  const { container } = renderAt(<BooksPage />, '/books');
  const card = await screen.findByRole('article', { name: 'Prealgebra' });
  fireEvent.change(within(card).getByLabelText('Pace'), { target: { value: '3' } });
  fireEvent.click(await within(card).findByRole('button', { name: /Draft a syllabus/ }));
  const dialog = await screen.findByRole('dialog', { name: 'Draft a syllabus' });
  const select = await within(dialog).findByLabelText('Term');
  await waitFor(() => expect(select).toHaveValue('year'));
  expect(within(select).queryByRole('option', { name: 'Last fall' })).toBeNull();
  expect(within(dialog).getByText('Pace: 3 sections / week')).toBeInTheDocument();
  fireEvent.click(within(dialog).getByLabelText('Also draft weekly blocks'));
  expect(within(dialog).getByLabelText('Start time')).toHaveValue('08:00');
  expect(within(dialog).getByLabelText('Minutes')).toHaveValue(45);
  fireEvent.change(select, { target: { value: 'next' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Draft the syllabus (AI)' }));
  await waitFor(() =>
    expect(run(calls)).toEqual({
      feature: 'syllabus',
      input: { textbookId: 'tb1', termId: 'next', pace: 3, block: { startTime: '08:00', durationMin: 45 } },
    }),
  );
  expect(await within(dialog).findByRole('link', { name: 'Open the drafts inbox' })).toHaveAttribute(
    'href',
    '/settings/ai?tab=inbox',
  );
  // The run only: no schedule or draft command until a draft is accepted.
  expect(calls.map((c) => c.command).filter((c) => c.startsWith('schedule.') || c.startsWith('draft.'))).toEqual([]);
  expect(await axeViolations(container)).toEqual([]);
});

test('minutes out of range block the run', async () => {
  books({});
  renderAt(<BooksPage />, '/books');
  fireEvent.click(await screen.findByRole('button', { name: /Draft a syllabus/ }));
  const dialog = await screen.findByRole('dialog', { name: 'Draft a syllabus' });
  await waitFor(() => expect(within(dialog).getByLabelText('Term')).toHaveValue('year'));
  fireEvent.click(within(dialog).getByLabelText('Also draft weekly blocks'));
  fireEvent.change(within(dialog).getByLabelText('Minutes'), { target: { value: '300' } });
  expect(within(dialog).getByText('5 to 240 minutes')).toBeInTheDocument();
  expect(within(dialog).getByRole('button', { name: 'Draft the syllabus (AI)' })).toBeDisabled();
});

test('with no term to plan, the dialog asks for one and offers no run', async () => {
  books({ 'term.list': [terms[0]] });
  renderAt(<BooksPage />, '/books');
  fireEvent.click(await screen.findByRole('button', { name: /Draft a syllabus/ }));
  const dialog = await screen.findByRole('dialog', { name: 'Draft a syllabus' });
  expect(await within(dialog).findByText(/Add a term first/)).toBeInTheDocument();
  expect(within(dialog).getByRole('link', { name: 'Terms and breaks' })).toHaveAttribute('href', '/settings/terms');
  expect(within(dialog).queryByRole('button', { name: 'Draft the syllabus (AI)' })).toBeNull();
});

test('a co-teacher (who can’t list terms) asks for the current term; the drafts go to the guardian', async () => {
  const calls = books({ 'term.list': () => Promise.reject(new Error('forbidden')) }, false);
  renderAt(<BooksPage />, '/books');
  fireEvent.click(await screen.findByRole('button', { name: /Draft a syllabus/ }));
  const dialog = await screen.findByRole('dialog', { name: 'Draft a syllabus' });
  expect(within(dialog).getByText(/Planned for the current term/)).toBeInTheDocument();
  expect(within(dialog).queryByLabelText('Term')).toBeNull();
  fireEvent.click(within(dialog).getByRole('button', { name: 'Draft the syllabus (AI)' }));
  await waitFor(() => expect(run(calls)).toEqual({ feature: 'syllabus', input: { textbookId: 'tb1', pace: 4 } }));
  expect(await within(dialog).findByText(/guardian/i)).toBeInTheDocument();
  expect(calls.some((c) => c.command === 'term.list')).toBe(false);
});
