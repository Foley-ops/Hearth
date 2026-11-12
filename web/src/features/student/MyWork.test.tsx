import { screen, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { mockApi, renderRoutes, studentStatus } from '../../test/render';
import type { Assignment } from '../gradebook/types';
import { groupWork, MyWork } from './MyWork';
import { StudentShell } from './StudentShell';

const a = (id: string, title: string, dueDate: string, status: Assignment['status'] = 'todo'): Assignment => ({
  id,
  courseId: 'm5',
  studentId: 'eli',
  lessonId: null,
  templateKey: null,
  title,
  steps: [],
  answerMode: 'answer',
  gradingMode: 'auto',
  category: null,
  pointsPossible: null,
  dueDate,
  status,
  items: [],
  courseTitle: 'Math 5',
});

test('groups overdue, due today and this week', () => {
  const g = groupWork(
    [
      a('1', 'Old', '2026-11-10'),
      a('2', 'Done old', '2026-11-10', 'graded'),
      a('3', 'Today', '2026-11-12'),
      a('4', 'Fri', '2026-11-13'),
      a('5', 'Next week', '2026-11-17'),
    ],
    '2026-11-12',
  );
  expect(g.overdue.map((x) => x.id)).toEqual(['1']);
  expect(g.today.map((x) => x.id)).toEqual(['3']);
  expect(g.week.map((x) => x.id)).toEqual(['4']);
});

test('My work lists due today and this week with links', async () => {
  const today = new Date().toLocaleDateString('en-CA', { timeZone: 'America/Chicago' });
  mockApi({ 'auth.status': studentStatus('eli'), 'assignment.list': [a('x', 'Prealgebra 4.3', today, 'in_progress')] });
  const { container } = renderRoutes(
    [{ path: '/student', element: <StudentShell />, children: [{ path: 'work', element: <MyWork /> }] }],
    '/student/work',
  );
  const due = await screen.findByRole('region', { name: 'Due today' });
  const link = await within(due).findByRole('link', { name: /Prealgebra 4.3/ });
  expect(link).toHaveAttribute('href', '/student/work/x');
  expect(within(link).getByText('In progress')).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});
