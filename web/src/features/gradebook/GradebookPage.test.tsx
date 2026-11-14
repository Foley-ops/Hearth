import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { ApiError } from '../../api/call';
import { axeViolations } from '../../test/axe';
import { fixtures, mockApi, renderAt, signedInGuardian } from '../../test/render';
import { GradebookPage } from './GradebookPage';
import type { Assignment, Course, Gradebook } from './types';

const course: Course = {
  id: 'm5',
  title: 'Math 5',
  subjectId: null,
  gradeBand: null,
  gradingScheme: 'weighted',
  weights: { Test: 40, Practice: 60 },
  textbookId: null,
  studentIds: ['eli'],
};

function asg(id: string, title: string, category: string, max: number, status: Assignment['status']): Assignment {
  return {
    id,
    courseId: 'm5',
    studentId: 'eli',
    lessonId: null,
    templateKey: null,
    title,
    steps: [],
    answerMode: 'answer',
    gradingMode: 'parent',
    category,
    pointsPossible: max,
    dueDate: '2026-11-12',
    status,
    items: [],
    courseTitle: 'Math 5',
  };
}

test('typing a score updates the course average', async () => {
  const scores: Record<string, number | null> = { t1: 45, p1: null };
  const book = (): Gradebook => {
    const rows = [
      { assignment: asg('t1', 'Fractions test', 'Test', 50, 'graded'), max: 50 },
      { assignment: asg('p1', 'Adding unlike denominators', 'Practice', 20, 'in_progress'), max: 20 },
    ].map(({ assignment, max }) => ({
      assignment,
      grade:
        scores[assignment.id] === null
          ? null
          : { score: scores[assignment.id], maxScore: max, masteryLevel: null, complete: null, feedback: null },
      chip: (scores[assignment.id] === null ? 'in_progress' : 'done') as 'done' | 'in_progress',
    }));
    // Weighted: Test 90%; Practice only if scored.
    const parts: [number, number][] = [[90, 40]];
    if (scores.p1 !== null) parts.push([(scores.p1 / 20) * 100, 60]);
    const w = parts.reduce((a, [, x]) => a + x, 0);
    const pct = Math.round(parts.reduce((a, [p, x]) => a + p * x, 0) / w);
    return { course, rows, average: { percent: pct, letter: null, mastery: null, display: `${pct}%` } };
  };
  const calls = signedInGuardian({
    'term.list': [],
    'course.list': [course],
    'gradebook.course': () => book(),
    'lesson.board': { todo: [], inProgress: [], done: [] },
    'grade.set': (p: { assignmentId: string; score: number | null }) => {
      scores[p.assignmentId] = p.score;
      return {};
    },
  });
  const { container } = renderAt(<GradebookPage />);
  const card = await screen.findByRole('button', { name: /Math 5/ });
  expect(await within(card).findByText('90%')).toBeInTheDocument();
  expect(screen.getByText('Test 40% · Practice 60%')).toBeInTheDocument();
  expect(screen.getByText('Blank scores are excluded, not counted as zero.', { exact: false })).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Eli · 5th' })).toHaveAttribute('aria-pressed', 'true');
  fireEvent.change(screen.getByLabelText('Adding unlike denominators score'), { target: { value: '10' } });
  expect(await within(card).findByText('66%')).toBeInTheDocument();
  expect(calls.find((c) => c.command === 'grade.set')?.payload).toEqual({
    assignmentId: 'p1',
    score: 10,
    maxScore: 20,
  });
  expect(await axeViolations(container)).toEqual([]);
});

const oneRow = (rubricId: string | null = null): Gradebook => ({
  course,
  rows: [{ assignment: { ...asg('p1', 'Section 4.3', 'Practice', 6, 'todo'), rubricId }, grade: null, chip: 'todo' }],
  average: { percent: null, letter: null, mastery: null, display: '–' },
});
const essay = {
  id: 'rb1',
  title: 'Essay rubric',
  criteria: [{ label: 'Ideas', levels: [{ label: 'Strong', points: 2, descriptor: '' }] }],
  createdAt: '2026-11-13T00:00:00Z',
  updatedAt: '2026-11-13T00:00:00Z',
};
const base = {
  'term.list': [],
  'course.list': [course],
  'lesson.board': { todo: [], inProgress: [], done: [] },
  'ai.run': { runId: 'run1' },
  'ai.run.poll': {
    seq: 1,
    done: true,
    result: { draftIds: ['d1'], summary: 'Rubric for Section 4.3', status: 'pending' },
    error: null,
  },
};

test('rubric (AI): hidden when off, with nothing else on the row; when on, it asks for this assignment', async () => {
  signedInGuardian({
    ...base,
    'gradebook.course': oneRow(),
    'rubric.list': [],
    'ai.features': { features: [], inbox: true },
  });
  const off = renderAt(<GradebookPage />);
  const row = (await screen.findByText('Section 4.3')).closest('tr') as HTMLElement;
  expect(within(row).queryByRole('button', { name: 'Rubric (AI)' })).toBeNull();
  expect(within(row).queryByLabelText('Rubric for Section 4.3')).toBeNull();
  off.unmount();

  const calls = signedInGuardian({
    ...base,
    'gradebook.course': oneRow(),
    'rubric.list': [],
    'ai.features': { features: [{ key: 'rubric', label: 'Rubric' }], inbox: true },
  });
  const { container } = renderAt(<GradebookPage />);
  const on = (await screen.findByText('Section 4.3')).closest('tr') as HTMLElement;
  fireEvent.click(await within(on).findByRole('button', { name: 'Rubric (AI)' }));
  await waitFor(() =>
    expect(calls).toContainEqual({ command: 'ai.run', payload: { feature: 'rubric', input: { assignmentId: 'p1' } } }),
  );
  expect(await within(on).findByText(/Draft ready: Rubric for Section 4.3/)).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});

test('a saved rubric can be attached to an assignment, or removed, without AI', async () => {
  const calls = signedInGuardian({
    ...base,
    'gradebook.course': oneRow('rb1'),
    'rubric.list': [essay],
    'rubric.attach': {},
    'ai.features': { features: [], inbox: true },
  });
  const { container } = renderAt(<GradebookPage />);
  const picker = await screen.findByLabelText('Rubric for Section 4.3');
  expect(picker).toHaveValue('rb1');
  expect(within(picker).getByRole('option', { name: 'No rubric' })).toBeInTheDocument();
  fireEvent.change(picker, { target: { value: '' } });
  await waitFor(() =>
    expect(calls).toContainEqual({ command: 'rubric.attach', payload: { assignmentId: 'p1', rubricId: null } }),
  );
  fireEvent.change(picker, { target: { value: 'rb1' } });
  await waitFor(() =>
    expect(calls).toContainEqual({ command: 'rubric.attach', payload: { assignmentId: 'p1', rubricId: 'rb1' } }),
  );
  expect(screen.queryByRole('button', { name: 'Rubric (AI)' })).toBeNull();
  expect(await axeViolations(container)).toEqual([]);
});

test('a co-teacher gets no rubric picker (guardians attach rubrics)', async () => {
  const me = { ...fixtures.me, role: 'coteacher', user: { ...fixtures.me.user, role: 'coteacher' } };
  const calls = mockApi({
    'auth.status': { setupNeeded: false, signedIn: true, me, studentTiles: [], householdName: 'Demo Homeschool' },
    'student.list': fixtures.students,
    ...base,
    'gradebook.course': oneRow('rb1'),
    'rubric.list': [essay],
    'ai.features': { features: [{ key: 'rubric', label: 'Rubric' }], inbox: false },
  });
  renderAt(<GradebookPage />);
  const row = (await screen.findByText('Section 4.3')).closest('tr') as HTMLElement;
  expect(await within(row).findByRole('button', { name: 'Rubric (AI)' })).toBeInTheDocument();
  expect(within(row).queryByLabelText('Rubric for Section 4.3')).toBeNull();
  expect(screen.queryByRole('button', { name: 'New rubric' })).toBeNull();
  expect(calls.some((c) => c.command === 'rubric.list')).toBe(false);
});

test('with AI off, a guardian writes a rubric by hand and attaches it (S345 drift fix)', async () => {
  let saved = false;
  const calls = signedInGuardian({
    ...base,
    'gradebook.course': () => oneRow(saved ? 'rb2' : null),
    'rubric.list': () => (saved ? [{ ...essay, id: 'rb2', title: 'Proof rubric' }] : []),
    'rubric.save': (p: { criteria: { levels: { points: number }[] }[] }) => {
      if (p.criteria[0].levels[1].points >= p.criteria[0].levels[0].points) {
        return new ApiError('invalid', 'List the levels best first, each worth fewer points than the one before', 422, {
          field: 'criteria[0].levels[1].points',
        });
      }
      saved = true;
      return { ...essay, id: 'rb2', title: 'Proof rubric' };
    },
    'ai.features': { features: [], inbox: true },
  });
  const { container } = renderAt(<GradebookPage />);
  await screen.findByText('Section 4.3');
  expect(screen.queryByLabelText('Rubric for Section 4.3')).toBeNull();
  fireEvent.click(screen.getByRole('button', { name: 'New rubric' }));
  const dialog = await screen.findByRole('dialog', { name: 'New rubric' });
  const type = (label: string, value: string) =>
    fireEvent.change(within(dialog).getByLabelText(label), { target: { value } });
  type('Rubric title', 'Proof rubric');
  type('Criterion 1 name', 'Reasoning');
  fireEvent.click(within(dialog).getByRole('button', { name: 'Remove last level' }));
  fireEvent.click(within(dialog).getByRole('button', { name: 'Remove last level' }));
  expect(within(dialog).getByRole('button', { name: 'Remove last level' })).toBeDisabled();
  expect(within(dialog).getByLabelText('Criterion 1, level 1 points')).toHaveValue(4);
  type('Criterion 1, level 1', 'Complete');
  type('Criterion 1, level 1 description', 'Every step is justified.');
  type('Criterion 1, level 2', 'Partial');
  type('Criterion 1, level 2 points', '4');
  fireEvent.change(within(dialog).getByLabelText('Attach to assignment'), { target: { value: 'p1' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save rubric' }));
  // The server's check is shown at the field it names; nothing is saved.
  const points = within(dialog).getByLabelText('Criterion 1, level 2 points');
  await waitFor(() => expect(points).toHaveAttribute('aria-invalid', 'true'));
  expect(within(dialog).getByRole('alert')).toHaveTextContent(/each worth fewer points/);
  expect(await axeViolations(container)).toEqual([]);
  type('Criterion 1, level 2 points', '1');
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save rubric' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  expect(calls.filter((c) => c.command === 'rubric.save').pop()?.payload).toEqual({
    title: 'Proof rubric',
    criteria: [
      {
        label: 'Reasoning',
        levels: [
          { label: 'Complete', points: 4, descriptor: 'Every step is justified.' },
          { label: 'Partial', points: 1, descriptor: '' },
        ],
      },
    ],
    assignmentId: 'p1',
  });
  // The saved rubric now shows in the row's picker, attached.
  expect(await screen.findByLabelText('Rubric for Section 4.3')).toHaveValue('rb2');
  expect(calls.some((c) => c.command === 'ai.run')).toBe(false);
});

test('vocabulary (AI): hidden when off; when on, it asks for a typed topic in the selected course', async () => {
  signedInGuardian({
    ...base,
    'gradebook.course': oneRow(),
    'rubric.list': [],
    'ai.features': { features: [], inbox: true },
  });
  const off = renderAt(<GradebookPage />);
  await screen.findByText('Section 4.3');
  expect(screen.queryByRole('group', { name: 'AI materials' })).toBeNull();
  expect(screen.queryByLabelText('Topic')).toBeNull();
  expect(screen.queryByRole('button', { name: 'Vocabulary and flashcards (AI)' })).toBeNull();
  off.unmount();

  const calls = signedInGuardian({
    ...base,
    'ai.run.poll': {
      seq: 1,
      done: true,
      result: { draftIds: ['d1', 'd2'], summary: 'Words for cells', status: 'pending' },
      error: null,
    },
    'gradebook.course': oneRow(),
    'rubric.list': [],
    'ai.features': { features: [{ key: 'vocabulary', label: 'Vocabulary' }], inbox: true },
  });
  const { container } = renderAt(<GradebookPage />);
  const group = await screen.findByRole('group', { name: 'AI materials' });
  const button = within(group).getByRole('button', { name: 'Vocabulary and flashcards (AI)' });
  expect(button).toBeDisabled();
  fireEvent.change(within(group).getByLabelText('Topic'), { target: { value: '  Cells ' } });
  expect(button).toBeEnabled();
  fireEvent.click(button);
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'vocabulary', input: { studentId: 'eli', courseId: 'm5', topic: 'Cells' } },
    }),
  );
  expect(await within(group).findByText(/Draft ready: Words for cells/)).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});

test('word problems (AI): with only word_problems on, the AI materials row asks for the typed topic', async () => {
  const calls = signedInGuardian({
    ...base,
    'gradebook.course': oneRow(),
    'rubric.list': [],
    'ai.features': { features: [{ key: 'word_problems', label: 'Word problems' }], inbox: true },
  });
  const { container } = renderAt(<GradebookPage />);
  const group = await screen.findByRole('group', { name: 'AI materials' });
  expect(within(group).queryByRole('button', { name: 'Vocabulary and flashcards (AI)' })).toBeNull();
  const button = within(group).getByRole('button', { name: 'Word problems (AI)' });
  expect(button).toBeDisabled();
  fireEvent.change(within(group).getByLabelText('Topic'), { target: { value: 'Adding fractions ' } });
  fireEvent.click(button);
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'word_problems', input: { studentId: 'eli', courseId: 'm5', topic: 'Adding fractions' } },
    }),
  );
  expect(await axeViolations(container)).toEqual([]);
});

test('printable worksheet (AI): only on practice Hearth wrote or you typed, never on work from a book', async () => {
  const item = (id: string, label: string) => ({
    id,
    assignmentId: id,
    position: 1,
    label,
    answerMode: 'answer',
    points: 1,
  });
  const row = (a: Assignment) => ({ assignment: a, grade: null, chip: 'todo' as const });
  const book: Gradebook = {
    course,
    rows: [
      row({ ...asg('typed', 'Typed practice', 'Practice', 3, 'todo'), items: [item('i1', 'Find 1/2 + 1/4.')] }),
      row({
        ...asg('pages', 'Section 4.3', 'Practice', 6, 'todo'),
        templateKey: 'aops-section',
        items: [item('i2', '4.3.1')],
      }),
      row({ ...asg('node', 'From the book', 'Practice', 6, 'todo'), structureNodeId: 'n1', items: [item('i3', '1')] }),
      row(asg('empty', 'Nothing yet', 'Practice', 0, 'todo')),
    ],
    average: { percent: null, letter: null, mastery: null, display: '–' },
  };
  signedInGuardian({
    ...base,
    'gradebook.course': book,
    'rubric.list': [],
    'ai.features': { features: [], inbox: true },
  });
  const off = renderAt(<GradebookPage />);
  await screen.findByText('Typed practice');
  expect(screen.queryByRole('button', { name: 'Printable worksheet (AI)' })).toBeNull();
  off.unmount();

  const calls = signedInGuardian({
    ...base,
    'gradebook.course': book,
    'rubric.list': [],
    'ai.features': { features: [{ key: 'worksheet', label: 'Worksheet' }], inbox: true },
  });
  const { container } = renderAt(<GradebookPage />);
  const tr = (title: string) => screen.getByText(title).closest('tr') as HTMLElement;
  await screen.findByText('Typed practice');
  const button = await within(tr('Typed practice')).findByRole('button', { name: 'Printable worksheet (AI)' });
  expect(screen.getAllByRole('button', { name: 'Printable worksheet (AI)' })).toHaveLength(1);
  for (const title of ['Section 4.3', 'From the book', 'Nothing yet']) {
    expect(within(tr(title)).queryByRole('button', { name: 'Printable worksheet (AI)' })).toBeNull();
  }
  fireEvent.click(button);
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'worksheet', input: { assignmentId: 'typed' } },
    }),
  );
  expect(await axeViolations(container)).toEqual([]);
});

test('report comments (AI): hidden when off; when on, it asks for the selected student', async () => {
  signedInGuardian({
    ...base,
    'gradebook.course': oneRow(),
    'rubric.list': [],
    'ai.features': { features: [], inbox: true },
  });
  const off = renderAt(<GradebookPage />);
  expect(await screen.findByText('Section 4.3')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Report comments (AI)' })).toBeNull();
  off.unmount();

  const calls = signedInGuardian({
    ...base,
    'gradebook.course': oneRow(),
    'rubric.list': [],
    'ai.features': { features: [{ key: 'report_comments', label: 'Report comments' }], inbox: true },
  });
  const { container } = renderAt(<GradebookPage />);
  fireEvent.click(await screen.findByRole('button', { name: 'June · 1st' }));
  fireEvent.click(await screen.findByRole('button', { name: 'Report comments (AI)' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'report_comments', input: { studentId: 'june' } },
    }),
  );
  expect(calls.some((c) => c.command === 'grade.set')).toBe(false);
  expect(await axeViolations(container)).toEqual([]);
});
