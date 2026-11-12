import { screen } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { mockApi, renderRoutes, studentStatus } from '../../test/render';
import type { Course } from '../gradebook/types';
import { StudentGrades, StudentPortfolio } from './StudentGrades';
import { StudentShell } from './StudentShell';

const routes = [
  {
    path: '/student',
    element: <StudentShell />,
    children: [
      { path: 'grades', element: <StudentGrades /> },
      { path: 'portfolio', element: <StudentPortfolio /> },
    ],
  },
];

const course: Course = {
  id: 'm5',
  title: 'Math 5',
  subjectId: null,
  gradeBand: null,
  gradingScheme: 'points',
  weights: {},
  textbookId: null,
  studentIds: ['eli'],
};
const gradebook = {
  course,
  rows: [
    {
      assignment: { id: 'a1', title: 'Fractions quiz', pointsPossible: 10 },
      grade: { score: 9, maxScore: 10, masteryLevel: null, complete: null, feedback: 'Nice work' },
      chip: 'done',
    },
    { assignment: { id: 'a2', title: 'Not graded yet', pointsPossible: 10 }, grade: null, chip: 'todo' },
  ],
  average: { percent: 90, letter: 'A-', mastery: null, display: '90% A-' },
};

test('grades are shown when permitted', async () => {
  mockApi({ 'auth.status': studentStatus('eli'), 'course.list': [course], 'gradebook.course': gradebook });
  const { container } = renderRoutes(routes, '/student/grades');
  expect(await screen.findByText('Fractions quiz')).toBeInTheDocument();
  expect(screen.getByText('90%')).toBeInTheDocument();
  expect(screen.getByText('90% A-')).toBeInTheDocument();
  expect(screen.getByText('Nice work')).toBeInTheDocument();
  expect(screen.queryByText('Not graded yet')).not.toBeInTheDocument();
  expect(screen.getByRole('link', { name: 'My grades' })).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});

test('grades are hidden, and never fetched, when not permitted', async () => {
  const calls = mockApi({
    'auth.status': studentStatus('eli', { canSeeGrades: false }),
    'course.list': [course],
    'gradebook.course': gradebook,
  });
  renderRoutes(routes, '/student/grades');
  expect(await screen.findByText(/Your grades are hidden for now/)).toBeInTheDocument();
  expect(screen.queryByText('Fractions quiz')).not.toBeInTheDocument();
  expect(screen.queryByRole('link', { name: 'My grades' })).not.toBeInTheDocument();
  expect(calls.some((c) => c.command === 'gradebook.course' || c.command === 'course.list')).toBe(false);
});

test('portfolio shows starred samples read-only', async () => {
  const calls = mockApi({
    'auth.status': studentStatus('eli'),
    'portfolio.list': [
      {
        id: 'p1',
        onDate: '2026-11-09',
        sourceType: 'attachment',
        sourceId: 'f1',
        caption: 'Long division, work shown',
        subjectName: 'Mathematics',
        mime: 'image/jpeg',
      },
    ],
  });
  const { container } = renderRoutes(routes, '/student/portfolio');
  expect(await screen.findByRole('img', { name: 'Long division, work shown' })).toHaveAttribute(
    'src',
    '/api/attachment/f1',
  );
  expect(screen.getByText(/Mathematics/)).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: /star|remove|delete/i })).not.toBeInTheDocument();
  expect(calls.find((c) => c.command === 'portfolio.list')?.payload).toEqual({ studentId: 'eli' });
  expect(await axeViolations(container)).toEqual([]);
});
