import { fireEvent, screen, waitFor } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { mockApi, renderRoutes, studentStatus } from '../../test/render';
import type { Assignment } from '../gradebook/types';
import type { SubmissionDetail } from './AssignmentDetail';
import { AssignmentDetail } from './AssignmentDetail';
import { StudentShell } from './StudentShell';
import { entry, helperStatus, renderPortal } from './helpers/fixtures';

export const assignment: Assignment = {
  id: 'a1',
  courseId: 'm5',
  studentId: 'eli',
  lessonId: null,
  templateKey: 'aops-section',
  title: 'Prealgebra 4.3',
  steps: [
    { id: 'read', label: 'Read section 4.3' },
    { id: 'fix', label: 'Fix mistakes after checking' },
  ],
  answerMode: 'answer_photo',
  gradingMode: 'auto',
  category: 'Practice',
  pointsPossible: 2,
  dueDate: '2026-11-12',
  status: 'in_progress',
  items: [
    { id: 'i1', position: 1, label: '4.3.1', answerMode: 'answer_photo', points: 1 },
    { id: 'i2', position: 2, label: '4.3.2', answerMode: 'answer_photo', points: 1 },
  ],
  courseTitle: 'Math 5',
};

export function draft(extra: Partial<SubmissionDetail> = {}): SubmissionDetail {
  return {
    id: 's1',
    assignmentId: 'a1',
    studentId: 'eli',
    textBody: null,
    status: 'draft',
    selfCheck: null,
    stepsDone: [],
    answers: [],
    assignment,
    ...extra,
  };
}

test('answering and turning in sends every answer, then submits', async () => {
  const calls = mockApi({
    'auth.status': studentStatus('eli'),
    'submission.getOrCreateDraft': draft(),
    'attachment.list': [],
    'submission.saveDraft': draft(),
    'submission.submit': draft({ status: 'submitted' }),
  });
  const { container } = renderRoutes(
    [
      {
        path: '/student',
        element: <StudentShell />,
        children: [{ path: 'work/:assignmentId', element: <AssignmentDetail /> }],
      },
    ],
    '/student/work/a1',
  );
  expect(await screen.findByRole('heading', { name: 'Prealgebra 4.3' })).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: /Read section 4.3/ }));
  fireEvent.change(screen.getByLabelText('Answer for 4.3.1'), { target: { value: '7/12' } });
  fireEvent.change(screen.getByLabelText('Answer for 4.3.2'), { target: { value: '3' } });
  expect(screen.getByText('2 of 2 answers · 0 photos')).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Turn in' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'submission.submit')).toBe(true));
  const saves = calls.filter((c) => c.command === 'submission.saveDraft');
  expect(saves.at(-1)?.payload).toEqual({
    id: 's1',
    stepsDone: ['read'],
    answers: [
      { itemId: 'i1', value: '7/12' },
      { itemId: 'i2', value: '3' },
    ],
  });
  expect(calls.find((c) => c.command === 'submission.submit')?.payload).toEqual({ id: 's1' });
  expect(await screen.findByText('Sent to your parent. Answers are checked against their key.')).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});

test('younger layout: dictation shows in the typed editor, the practice quiz never does', async () => {
  const { calls, container } = renderPortal(820, true, {
    'auth.status': studentStatus('eli', { simplifiedMode: true }),
    'helper.status': helperStatus([entry('dictation', { left: 60 }), entry('practice_quiz', { left: 10 })], {
      quizReady: true,
    }),
  });
  expect(await screen.findByRole('button', { name: 'Speak instead of type' })).toBeInTheDocument();
  expect(container.querySelector('[data-layout="young"]')).not.toBeNull();
  expect(calls.find((c) => c.command === 'helper.status')?.payload).toMatchObject({ assignmentId: 'a1' });
  expect(screen.queryByRole('button', { name: 'Practice quiz' })).toBeNull();
  // The hint tutor and writing coach stay off in the younger layout: their status is never asked.
  expect(calls.some((c) => c.command === 'tutor.status')).toBe(false);
});
