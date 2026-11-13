import { fireEvent, screen, waitFor } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { mockApi, renderRoutes, studentStatus } from '../../test/render';
import { MyWork } from './MyWork';
import { StudentAssessment, type AttemptView, type Delivery } from './StudentAssessment';
import { StudentShell } from './StudentShell';

const attempt: AttemptView = {
  id: 'at1',
  assessmentId: 'a1',
  title: 'Sample Math Check',
  studentId: 'eli',
  status: 'in_progress',
  currentSection: 's1',
  path: [],
  demo: true,
  notice: null,
  startedAt: '2026-11-12T15:00:00Z',
  finishedAt: null,
};

const delivery: Delivery = {
  attempt,
  section: {
    id: 's1',
    title: 'Counting',
    number: 1,
    items: [
      {
        id: 'q1',
        kind: 'multiple_choice',
        prompt: 'Which number comes after 7?',
        choices: ['6', '8'],
        passage: null,
        answered: false,
        response: null,
      },
      {
        id: 'q2',
        kind: 'numeric',
        prompt: 'What comes after 12?',
        choices: [],
        passage: null,
        answered: false,
        response: null,
      },
      {
        id: 'q3',
        kind: 'read_aloud',
        prompt: 'Read this out loud.',
        choices: [],
        passage: 'Sam has a red kite.',
        answered: false,
        response: null,
      },
    ],
  },
};

const routes = [
  {
    path: '/student',
    element: <StudentShell />,
    children: [
      { path: 'work', element: <MyWork /> },
      { path: 'assessments/:attemptId', element: <StudentAssessment /> },
    ],
  },
];

test('answers a section item by item, labeled as a demo', async () => {
  const calls = mockApi({
    'auth.status': studentStatus('eli'),
    'assessment.current': delivery,
    'assessment.respond': (p: { itemId: string }) => ({
      ...delivery,
      section: {
        ...delivery.section!,
        items: delivery.section!.items.map((i) => (i.id === p.itemId ? { ...i, answered: true } : i)),
      },
    }),
  });
  const { container } = renderRoutes(routes, '/student/assessments/at1');
  expect(await screen.findByRole('heading', { name: 'Sample Math Check' })).toBeInTheDocument();
  expect(screen.getByText('Demo only, not for placement')).toBeInTheDocument();
  expect(screen.getByText('Part 1')).toBeInTheDocument();
  expect(screen.getByText('Sam has a red kite.')).toBeInTheDocument();
  fireEvent.click(screen.getByRole('radio', { name: '8' }));
  fireEvent.click(screen.getByRole('button', { name: 'Save answer Question 1' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'assessment.respond',
      payload: { attemptId: 'at1', itemId: 'q1', response: { choice: 1 } },
    }),
  );
  expect(await screen.findByText('Saved')).toBeInTheDocument();
  fireEvent.change(screen.getByLabelText('What comes after 12?'), { target: { value: '13' } });
  fireEvent.click(screen.getByRole('button', { name: 'Save answer Question 2' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'assessment.respond',
      payload: { attemptId: 'at1', itemId: 'q2', response: { value: 13 } },
    }),
  );
  expect(await axeViolations(container)).toEqual([]);
});

test('waiting for the parent, and the check shows on My Work', async () => {
  const waiting = { ...attempt, status: 'awaiting_scoring' as const, currentSection: 's2' };
  mockApi({
    'auth.status': studentStatus('eli'),
    'assessment.current': { attempt: waiting, section: null },
    'assessment.attempts': [waiting],
    'assignment.list': [],
  });
  renderRoutes(routes, '/student/assessments/at1');
  expect(await screen.findByText('Your parent will look at this part next.')).toBeInTheDocument();
  renderRoutes(routes, '/student/work');
  expect(await screen.findByRole('link', { name: 'Sample Math Check' })).toHaveAttribute(
    'href',
    '/student/assessments/at1',
  );
});
