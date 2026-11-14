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

const storyRubric = {
  id: 'rb1',
  title: 'Story rubric',
  criteria: [{ label: 'Ideas', levels: [{ label: 'Strong', points: 4, descriptor: '' }] }],
  createdAt: '2026-11-13T00:00:00Z',
  updatedAt: '2026-11-13T00:00:00Z',
};
const essayRubric = { ...storyRubric, id: 'rb2', title: 'Essay rubric' };
const typed = { ...detail, assignment: { ...detail.assignment, answerMode: 'typed', rubricId: 'rb2' }, answers: [] };
const aiOn = {
  'ai.features': { features: [{ key: 'writing_feedback', label: 'Writing feedback' }], inbox: true },
  'ai.run': { runId: 'run1' },
  'ai.run.poll': {
    seq: 1,
    done: true,
    result: { draftIds: ['d1'], summary: 'Feedback on Section 4.3', status: 'pending' },
    error: null,
  },
};
const reviewMocks = {
  'attachment.list': [],
  'comment.list': [],
  'student.list': fixtures.students,
  'course.list': [course],
};

test('writing feedback (AI): hidden when off or without typed work', async () => {
  const calls = signedInGuardian({
    ...reviewMocks,
    'submission.get': typed,
    'rubric.list': [storyRubric],
    'ai.features': { features: [], inbox: true },
  });
  const off = renderRoutes(routes, '/review/sub1');
  expect(await screen.findByRole('heading', { name: 'Section 4.3' })).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Suggest feedback (AI)' })).toBeNull();
  expect(screen.queryByLabelText('Rubric')).toBeNull();
  expect(calls.some((c) => c.command === 'rubric.list')).toBe(false);
  off.unmount();

  signedInGuardian({
    ...reviewMocks,
    ...aiOn,
    'submission.get': { ...typed, textBody: null },
    'rubric.list': [storyRubric],
  });
  renderRoutes(routes, '/review/sub1');
  expect(await screen.findByRole('heading', { name: 'Section 4.3' })).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Suggest feedback (AI)' })).toBeNull();
});

test('writing feedback (AI): asks with the attached rubric, or the one picked; the score stays empty', async () => {
  const calls = signedInGuardian({
    ...reviewMocks,
    ...aiOn,
    'submission.get': typed,
    'rubric.list': [storyRubric, essayRubric],
  });
  const { container } = renderRoutes(routes, '/review/sub1');
  const button = await screen.findByRole('button', { name: 'Suggest feedback (AI)' });
  expect(screen.getByLabelText('Rubric')).toHaveValue('rb2');
  fireEvent.click(button);
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'writing_feedback', input: { submissionId: 'sub1', rubricId: 'rb2' } },
    }),
  );
  expect(await screen.findByText(/Draft ready: Feedback on Section 4\.3/)).toBeInTheDocument();
  // The grade form never reads the draft: the score field stays empty for typed work.
  expect(screen.getByLabelText('Score')).toHaveValue(null);
  expect(calls.some((c) => c.command === 'grade.set')).toBe(false);
  expect(await axeViolations(container)).toEqual([]);

  fireEvent.change(screen.getByLabelText('Rubric'), { target: { value: 'rb1' } });
  fireEvent.click(screen.getByRole('button', { name: 'Suggest feedback (AI)' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'writing_feedback', input: { submissionId: 'sub1', rubricId: 'rb1' } },
    }),
  );
});

test('writing feedback (AI): with no saved rubric, it says to save one', async () => {
  signedInGuardian({ ...reviewMocks, ...aiOn, 'submission.get': typed, 'rubric.list': [] });
  renderRoutes(routes, '/review/sub1');
  expect(await screen.findByText('Save a rubric to get AI feedback.')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Suggest feedback (AI)' })).toBeNull();
});

const photoWork = { ...detail, textBody: null, answers: [detail.answers[0]] };
const pagePhoto = { id: 'f1', mime: 'image/jpeg', originalName: 'page.jpg' };
const readOn = {
  'ai.features': { features: [{ key: 'photo_answers', label: 'Photo answers' }], inbox: true },
  'ai.run': { runId: 'run2' },
  'ai.run.poll': {
    seq: 1,
    done: true,
    result: { draftIds: ['d2'], summary: 'Read 1 of 1 answers on Section 4.3', status: 'pending' },
    error: null,
  },
};

test('read answers from photos (AI): hidden when off, without readable photos, when all typed or not waiting', async () => {
  const cases: [string, Record<string, unknown>][] = [
    [
      'off',
      { 'ai.features': { features: [], inbox: true }, 'submission.get': photoWork, 'attachment.list': [pagePhoto] },
    ],
    ['no photos', { ...readOn, 'submission.get': photoWork, 'attachment.list': [] }],
    [
      'only HEIC',
      {
        ...readOn,
        'submission.get': photoWork,
        'attachment.list': [{ id: 'f9', mime: 'image/heic', originalName: 'page.heic' }],
      },
    ],
    ['every problem typed', { ...readOn, 'submission.get': detail, 'attachment.list': [pagePhoto] }],
    ['graded', { ...readOn, 'submission.get': { ...photoWork, status: 'graded' }, 'attachment.list': [pagePhoto] }],
  ];
  for (const [why, mocks] of cases) {
    signedInGuardian({ ...reviewMocks, ...mocks });
    const view = renderRoutes(routes, '/review/sub1');
    expect(await screen.findByRole('heading', { name: 'Section 4.3' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Read answers from photos (AI)' }), why).toBeNull();
    view.unmount();
  }
});

test('read answers from photos (AI): asks for this submission; the answers table is unchanged', async () => {
  const calls = signedInGuardian({
    ...reviewMocks,
    ...readOn,
    'submission.get': photoWork,
    'attachment.list': [pagePhoto],
  });
  const { container } = renderRoutes(routes, '/review/sub1');
  fireEvent.click(await screen.findByRole('button', { name: 'Read answers from photos (AI)' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'photo_answers', input: { submissionId: 'sub1' } },
    }),
  );
  expect(await screen.findByText(/Draft ready: Read 1 of 1 answers on Section 4\.3/)).toBeInTheDocument();
  const rows = within(screen.getByRole('table')).getAllByRole('row');
  expect(within(rows[2]).getByText('—')).toBeInTheDocument();
  expect(calls.some((c) => c.command === 'submission.recordAnswers' || c.command === 'grade.set')).toBe(false);
  expect(await axeViolations(container)).toEqual([]);
});

const pages = [
  { id: 'f1', mime: 'image/jpeg', originalName: 'page 1.jpg' },
  { id: 'f2', mime: 'image/png', originalName: 'page 2.png' },
  { id: 'f3', mime: 'image/heic', originalName: 'page 3.heic' },
  { id: 'f4', mime: 'audio/webm', originalName: 'narration.webm' },
];
const transcribeOn = {
  'ai.features': { features: [{ key: 'handwriting', label: 'Handwriting' }], inbox: true },
  'ai.run': { runId: 'run3' },
  'ai.run.poll': {
    seq: 1,
    done: true,
    result: { draftIds: ['d3'], summary: 'Transcription: Section 4.3 (photo 2)', status: 'pending' },
    error: null,
  },
};

test('transcribe (AI): one button per readable photo of turned-in work when on; none when off', async () => {
  const cases: [string, Record<string, unknown>, number][] = [
    ['off', { 'ai.features': { features: [], inbox: true }, 'submission.get': detail }, 0],
    ['not turned in', { ...transcribeOn, 'submission.get': { ...detail, status: 'draft' } }, 0],
    ['on', { ...transcribeOn, 'submission.get': detail }, 2],
    ['graded', { ...transcribeOn, 'submission.get': { ...detail, status: 'graded' } }, 2],
  ];
  for (const [why, mocks, n] of cases) {
    signedInGuardian({ ...reviewMocks, 'attachment.list': pages, ...mocks });
    const view = renderRoutes(routes, '/review/sub1');
    expect(await screen.findByRole('heading', { name: 'Section 4.3' })).toBeInTheDocument();
    await screen.findByRole('button', { name: 'Zoom in on page 1.jpg' });
    if (n > 0) await screen.findAllByRole('button', { name: 'Transcribe (AI)' });
    expect(screen.queryAllByRole('button', { name: 'Transcribe (AI)' }), why).toHaveLength(n);
    view.unmount();
  }
});

test('transcribe (AI): asks for that photo; the work is unchanged', async () => {
  const calls = signedInGuardian({
    ...reviewMocks,
    ...transcribeOn,
    'submission.get': detail,
    'attachment.list': pages,
  });
  const { container } = renderRoutes(routes, '/review/sub1');
  const buttons = await screen.findAllByRole('button', { name: 'Transcribe (AI)' });
  fireEvent.click(buttons[1]);
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'handwriting', input: { attachmentId: 'f2' } },
    }),
  );
  expect(await screen.findByText(/Draft ready: Transcription: Section 4\.3 \(photo 2\)/)).toBeInTheDocument();
  expect(screen.getByText('The ratio is three to four.')).toBeInTheDocument();
  expect(
    calls.some((c) => /^(submission|comment|grade|attachment)\.(save|add|set|upload|return)/.test(c.command)),
  ).toBe(false);
  expect(await axeViolations(container)).toEqual([]);
});

const sectionWork = { ...detail, assignment: { ...detail.assignment, structureNodeId: 'n1' } };
const patternOn = {
  'ai.features': { features: [{ key: 'misconceptions', label: 'Misconception finder' }], inbox: true },
  'ai.run': { runId: 'run4' },
  'ai.run.poll': {
    seq: 1,
    done: true,
    result: { draftIds: ['d4'], summary: 'Possible patterns: 4.3', status: 'pending' },
    error: null,
  },
};

test('look for a pattern (AI): only with a wrong answer on work from a section, and only when on', async () => {
  const allRight = detail.answers.map((x) => ({ ...x, autoResult: 'correct' }));
  const cases: [string, Record<string, unknown>, boolean][] = [
    ['off', { 'ai.features': { features: [], inbox: true }, 'submission.get': sectionWork }, false],
    ['not from a section', { ...patternOn, 'submission.get': detail }, false],
    ['no wrong answer', { ...patternOn, 'submission.get': { ...sectionWork, answers: allRight } }, false],
    ['on', { ...patternOn, 'submission.get': sectionWork }, true],
  ];
  for (const [why, mocks, shown] of cases) {
    signedInGuardian({ ...reviewMocks, ...mocks });
    const view = renderRoutes(routes, '/review/sub1');
    expect(await screen.findByRole('heading', { name: 'Section 4.3' })).toBeInTheDocument();
    if (shown) await screen.findByRole('button', { name: 'Look for a pattern (AI)' });
    expect(screen.queryByRole('button', { name: 'Look for a pattern (AI)' }) !== null, why).toBe(shown);
    view.unmount();
  }
});

test('look for a pattern (AI): asks for this submission; the answers and grade are unchanged', async () => {
  const calls = signedInGuardian({ ...reviewMocks, ...patternOn, 'submission.get': sectionWork });
  const { container } = renderRoutes(routes, '/review/sub1');
  fireEvent.click(await screen.findByRole('button', { name: 'Look for a pattern (AI)' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'misconceptions', input: { submissionId: 'sub1' } },
    }),
  );
  expect(await screen.findByText(/Draft ready: Possible patterns: 4\.3/)).toBeInTheDocument();
  const rows = within(screen.getByRole('table')).getAllByRole('row');
  expect(within(rows[2]).getByText('Check this')).toBeInTheDocument();
  expect(calls.some((c) => /^(submission|grade|comment)\.(save|set|add|return|record)/.test(c.command))).toBe(false);
  expect(await axeViolations(container)).toEqual([]);
});
