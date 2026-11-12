import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { fixtures, renderRoutes, signedInGuardian } from '../../test/render';
import type { Course } from '../gradebook/types';
import { ReviewPage } from './ReviewPage';

afterEach(() => vi.restoreAllMocks());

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
const item = (id: string, label: string) => ({ id, position: 0, label, answerMode: 'answer_photo', points: 1 });
const detail = {
  id: 'sub1',
  assignmentId: 'a1',
  studentId: 'eli',
  textBody: '<p>The ratio is three to four.</p>',
  status: 'submitted',
  selfCheck: null,
  stepsDone: [],
  answers: [
    { id: 'x1', assignmentItemId: 'i1', value: '3/4', autoResult: 'correct', fixed: false },
    { id: 'x2', assignmentItemId: 'i2', value: '0.5', autoResult: 'incorrect', fixed: false },
  ],
  assignment: {
    id: 'a1',
    courseId: 'm5',
    studentId: 'eli',
    lessonId: null,
    templateKey: 'aops_section',
    title: 'Section 4.3',
    steps: [],
    answerMode: 'answer_photo',
    gradingMode: 'auto',
    category: 'Practice',
    pointsPossible: 2,
    dueDate: '2026-11-12',
    status: 'submitted',
    items: [item('i1', '4.3.1'), item('i2', '4.3.2')],
    courseTitle: 'Math 5',
  },
};

function setup() {
  return signedInGuardian({
    'submission.get': detail,
    'attachment.list': [
      { id: 'f1', mime: 'image/jpeg', originalName: '4.3.1 · page.jpg' },
      { id: 'f2', mime: 'audio/webm', originalName: 'narration.webm' },
    ],
    'comment.list': [],
    'comment.add': { id: 'c1' },
    'student.list': fixtures.students,
    'course.list': [course],
    'grade.set': { ok: true },
    'submission.return': { ok: true },
  });
}

const routes = [
  { path: '/review/:submissionId', element: <ReviewPage /> },
  { path: '/gradebook', element: <p>gradebook</p> },
];

test('answers with auto-check, zoomable photo, audio, inline comment, grade by scheme', async () => {
  const calls = setup();
  const { container } = renderRoutes(routes, '/review/sub1');
  expect(await screen.findByRole('heading', { name: 'Section 4.3' })).toBeInTheDocument();
  const rows = within(screen.getByRole('table')).getAllByRole('row');
  expect(within(rows[1]).getByText('Correct')).toBeInTheDocument();
  expect(within(rows[2]).getByText('Check this')).toBeInTheDocument();

  fireEvent.click(await screen.findByRole('button', { name: 'Zoom in on 4.3.1 · page.jpg' }));
  expect(within(screen.getByRole('dialog')).getByRole('img')).toHaveAttribute('src', '/api/attachment/f1');
  fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' });
  expect(container.querySelector('audio')).toHaveAttribute('src', '/api/attachment/f2');

  vi.spyOn(window, 'getSelection').mockReturnValue({ toString: () => 'three to four' } as Selection);
  fireEvent.mouseUp(screen.getByText('The ratio is three to four.'));
  expect(screen.getByText('On “three to four”')).toBeInTheDocument();
  fireEvent.change(screen.getByLabelText('Comment'), { target: { value: 'Write it as a fraction too.' } });
  fireEvent.click(screen.getByRole('button', { name: 'Add comment' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'comment.add')?.payload).toEqual({
      targetType: 'submission',
      targetId: 'sub1',
      body: 'Write it as a fraction too.',
      anchor: { quote: 'three to four' },
    }),
  );

  // Points course: score prefilled from the auto-check (1 of 2 correct).
  expect(screen.getByLabelText('Score')).toHaveValue(1);
  expect(screen.getByLabelText('Out of')).toHaveValue(2);
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.click(screen.getByRole('button', { name: 'Save grade' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'grade.set')?.payload).toMatchObject({
      assignmentId: 'a1',
      score: 1,
      maxScore: 2,
      masteryLevel: null,
    }),
  );
  expect(await screen.findByText('gradebook')).toBeInTheDocument();
});

test('mastery courses grade by level; return for revision sends feedback', async () => {
  const calls = signedInGuardian({
    'submission.get': detail,
    'attachment.list': [],
    'comment.list': [],
    'student.list': fixtures.students,
    'course.list': [{ ...course, gradingScheme: 'mastery4' }],
    'submission.return': { ok: true },
  });
  renderRoutes(routes, '/review/sub1');
  expect(await screen.findByRole('button', { name: 'Level 3' })).toBeInTheDocument();
  expect(screen.queryByLabelText('Score')).not.toBeInTheDocument();
  fireEvent.change(screen.getByLabelText('What should be fixed?'), { target: { value: 'Redo 4.3.2' } });
  fireEvent.click(screen.getByRole('button', { name: 'Return for revision' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'submission.return')?.payload).toEqual({
      id: 'sub1',
      feedback: 'Redo 4.3.2',
    }),
  );
});
