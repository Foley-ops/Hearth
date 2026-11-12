import { fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { mockApi, renderRoutes, studentStatus } from '../../test/render';
import { occ } from '../week/fixtures';
import { StudentShell } from './StudentShell';
import { StudentToday } from './StudentToday';
import { currentBlock } from './YoungToday';

const routes = [
  { path: '/student', element: <StudentShell />, children: [{ path: 'today', element: <StudentToday /> }] },
];

beforeEach(() => {
  // StudentTablet mockup viewport.
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1180 });
  Object.defineProperty(window, 'innerHeight', { configurable: true, value: 820 });
});
afterEach(() => vi.unstubAllGlobals());

const blocks = [
  occ({
    blockId: 'read',
    start: '2026-11-12T14:00:00Z',
    durationMin: 30,
    title: 'Read-aloud',
    together: true,
    status: 'done',
  }),
  occ({
    blockId: 'math',
    start: '2026-11-12T14:30:00Z',
    title: 'Math with a grown-up',
    studentIds: ['june'],
    status: 'now',
    assignmentId: 'a1',
  }),
  occ({ blockId: 'art', start: '2026-11-12T16:00:00Z', title: 'Drawing', studentIds: ['june'] }),
];
const assignment = {
  id: 'a1',
  courseId: 'c1',
  studentId: 'june',
  lessonId: null,
  templateKey: null,
  title: 'Math with a grown-up',
  steps: [
    { id: 's1', label: 'Read the comic pages together' },
    { id: 's2', label: 'Do practice pages 34 to 37' },
  ],
  answerMode: 'photo',
  gradingMode: 'parent',
  category: null,
  pointsPossible: null,
  dueDate: '2026-11-12',
  status: 'todo',
  items: [],
  courseTitle: 'Math 1',
};
const story = {
  id: 'r1',
  studentId: 'june',
  bookId: 'b1',
  status: 'reading',
  startedOn: '2026-11-01',
  finishedOn: null,
  rating: null,
  readTogether: true,
  book: {
    id: 'b1',
    isbn: null,
    title: 'The Tale of Peter Rabbit',
    authors: null,
    publisher: null,
    pages: null,
    kind: 'reading',
  },
  minutes: 0,
  pagesRead: 0,
  chaptersRead: 0,
  daysToFinish: null,
  sessions: [],
};

test('current block is the one now, else the first not done', () => {
  expect(currentBlock(blocks)?.blockId).toBe('math');
  expect(
    currentBlock(
      blocks.map((b) => ({ ...b, status: b.blockId === 'math' ? 'done' : b.status })),
      0,
    )?.blockId,
  ).toBe('art');
});

test('younger student: big tiles, steps read aloud, I did it turns the work in', async () => {
  const spoken: string[] = [];
  vi.stubGlobal('speechSynthesis', { cancel() {}, speak: (u: { text: string }) => spoken.push(u.text) });
  vi.stubGlobal(
    'SpeechSynthesisUtterance',
    class {
      text: string;
      constructor(text: string) {
        this.text = text;
      }
    },
  );
  const calls = mockApi({
    'auth.status': studentStatus('june'),
    'schedule.listRange': blocks,
    'schedule.setStatus': { ok: true },
    'assignment.list': [assignment],
    'reading.list': [story],
    'submission.getOrCreateDraft': { id: 'sub1' },
    'submission.submit': { ok: true },
  });
  const { container } = renderRoutes(routes, '/student/today');
  expect(await screen.findByText('Hi, June!')).toBeInTheDocument();
  expect(container.querySelector('[data-layout="young"]')).not.toBeNull();
  expect(await screen.findByText(/1 of 3 done today/)).toBeInTheDocument();
  expect(await screen.findByText('Do practice pages 34 to 37')).toBeInTheDocument();
  expect(screen.getByText('Math 1')).toBeInTheDocument();

  fireEvent.click(screen.getByRole('button', { name: 'Hear it: today’s plan' }));
  expect(spoken[0]).toContain('2. Do practice pages 34 to 37');

  fireEvent.click(screen.getByRole('button', { name: /Drawing/ }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'schedule.setStatus')?.payload).toMatchObject({
      blockId: 'art',
      status: 'done',
    }),
  );

  fireEvent.click(screen.getByRole('button', { name: 'I did it' }));
  await waitFor(() => expect(calls.find((c) => c.command === 'submission.submit')?.payload).toEqual({ id: 'sub1' }));
  expect(await screen.findByRole('button', { name: 'Great job!' })).toBeInTheDocument();
  expect(screen.getByText('Take a photo')).toBeInTheDocument();
  expect(screen.getByText('The Tale of Peter Rabbit', { selector: '.ttl' })).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});
