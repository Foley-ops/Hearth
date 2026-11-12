import { fireEvent, screen, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderAt, signedInGuardian } from '../../test/render';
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
