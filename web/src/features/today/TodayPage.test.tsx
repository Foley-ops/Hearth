import { fireEvent, screen, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderRoutes, signedInGuardian } from '../../test/render';
import { TodayPage, type TodaySummary } from './TodayPage';

const summary: TodaySummary = {
  date: '2026-11-12',
  term: { name: 'Fall term', day: 58, of: 80 },
  students: [
    {
      studentId: 'eli',
      displayName: 'Eli',
      color: 'blue',
      age: 11,
      gradeLabel: '5th grade',
      done: 5,
      total: 12,
      now: { title: 'Math (independent)', start: '2026-11-12T15:00:00Z', end: '2026-11-12T16:00:00Z' },
      next: { title: 'Writing', start: '2026-11-12T16:00:00Z', end: '2026-11-12T16:45:00Z' },
      dueToday: 2,
      reading: 'Treasure Island',
      readingChapters: 9,
    },
    {
      studentId: 'june',
      displayName: 'June',
      color: 'amber',
      age: 6,
      gradeLabel: '1st grade',
      done: 2,
      total: 6,
      now: null,
      next: null,
      dueToday: 0,
      reading: null,
      readingChapters: 0,
    },
  ],
  needsYou: [
    { kind: 'grade', title: 'Section 4.3', detail: 'Eli · Math 5', target: 'sub1' },
    { kind: 'overlap', title: 'Dentist overlaps Phonics', detail: 'June', target: '2026-11-12T19:30:00Z' },
  ],
  compliance: {
    jurisdiction: 'Texas',
    compliant: true,
    openRequired: 0,
    recommended: 'Keep attendance and a portfolio of work samples',
  },
  comingUp: [
    { title: 'Dentist', who: 'June', when: '2026-11-12T19:30:00Z', source: 'calendar' },
    { title: 'Thanksgiving week', who: 'Everyone', when: '2026-11-23T06:00:00Z', source: 'break' },
  ],
  reading: [
    { studentId: 'eli', booksFinished: 6, avgDaysPerBook: 11, lastFinished: 'The Wind in the Willows' },
    { studentId: 'june', booksFinished: 14, avgDaysPerBook: null, lastFinished: null },
  ],
};

const routes = [
  { path: '/today', element: <TodayPage /> },
  { path: '/review/:id', element: <p>review page</p> },
];

test('Today: header, student cards, needs you, compliance, coming up, reading', async () => {
  signedInGuardian({ 'today.summary': summary });
  const { container } = renderRoutes(routes, '/today');
  expect(await screen.findByRole('heading', { name: 'Thursday, November 12', level: 1 })).toBeInTheDocument();
  expect(screen.getByText('Fall term · day 58 of 80')).toBeInTheDocument();
  expect(screen.getByRole('link', { name: 'Open week planner' })).toHaveAttribute('href', '/week');

  const eli = screen.getByRole('region', { name: 'Eli today' });
  expect(within(eli).getByText('5 of 12 done')).toBeInTheDocument();
  expect(within(eli).getByText('Math (independent)')).toBeInTheDocument();
  expect(within(eli).getByText('9:00–10:00')).toBeInTheDocument();
  expect(within(eli).getByText('Treasure Island')).toBeInTheDocument();
  expect(within(screen.getByRole('region', { name: 'June today' })).getAllByText('Nothing scheduled')).toHaveLength(2);

  expect(screen.getByText('2 open')).toBeInTheDocument();
  expect(screen.getByText('No required filings due')).toBeInTheDocument();
  expect(screen.getByText('Today 1:30 · other calendar')).toBeInTheDocument();
  expect(screen.getByText(/Mon Nov 23 12:00 · break/)).toBeInTheDocument();
  expect(screen.getByText('books · June')).toBeInTheDocument();
  expect(screen.getByText('avg 11 days per book')).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);

  fireEvent.click(screen.getByRole('button', { name: 'Grade: Section 4.3' }));
  expect(await screen.findByText('review page')).toBeInTheDocument();
});

test('all caught up', async () => {
  signedInGuardian({ 'today.summary': { ...summary, needsYou: [] } });
  renderRoutes(routes, '/today');
  expect(await screen.findByText('All caught up.')).toBeInTheDocument();
});

test('a student’s top progress flag shows in Needs you and opens their Progress page', async () => {
  const progress = {
    kind: 'progress',
    title: 'Section 4.2 took about 2.3 times as long as usual',
    detail: 'Eli',
    target: 'eli',
  };
  signedInGuardian({ 'today.summary': { ...summary, needsYou: [progress] } });
  renderRoutes(
    [
      { path: '/today', element: <TodayPage /> },
      { path: '/progress', element: <p>Progress page</p> },
    ],
    '/today',
  );
  expect(await screen.findByText('Section 4.2 took about 2.3 times as long as usual')).toBeInTheDocument();
  expect(screen.getByText('Worth a look')).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Look: Section 4.2 took about 2.3 times as long as usual' }));
  expect(await screen.findByText('Progress page')).toBeInTheDocument();
});
