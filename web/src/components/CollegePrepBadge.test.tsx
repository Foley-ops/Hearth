import { fireEvent, screen, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { CompliancePage } from '../features/compliance/CompliancePage';
import { coverage, status, windows } from '../features/compliance/fixtures';
import type { Coverage } from '../features/compliance/types';
import { GradebookPage } from '../features/gradebook/GradebookPage';
import type { Course, Gradebook } from '../features/gradebook/types';
import { LessonsPage } from '../features/lessons/LessonsPage';
import { CoursesSettings } from '../features/settings/CoursesSettings';
import { StudentGrades } from '../features/student/StudentGrades';
import { StudentShell } from '../features/student/StudentShell';
import { axeViolations } from '../test/axe';
import { mockApi, renderAt, renderRoutes, signedInGuardian, studentStatus } from '../test/render';
import { CollegePrepBadge } from './CollegePrepBadge';

/** Two of Eli's courses: Algebra I carries the college-prep tag, Math 5 doesn't. */
const base: Omit<Course, 'id' | 'title'> = {
  subjectId: 'math',
  gradeBand: null,
  gradingScheme: 'points',
  weights: {},
  textbookId: null,
  studentIds: ['eli'],
  level: null,
};
const algebra: Course = { ...base, id: 'alg', title: 'Algebra I', collegePrep: true };
const math5: Course = { ...base, id: 'm5', title: 'Math 5', collegePrep: false };

function gradebookOf(c: Course): Gradebook {
  return { course: c, rows: [], average: { percent: null, letter: null, mastery: null, display: '–' } };
}

/** The badge's text, read from the DOM (CSS shows it in capitals). */
const BADGE = 'College prep';

function badgesIn(el: HTMLElement): HTMLElement[] {
  return within(el)
    .queryAllByText(BADGE)
    .filter((b) => b.classList.contains('college-prep-badge'));
}

test('the badge is the blue "College prep" pill, and nothing when untagged', () => {
  const { container, rerender } = renderAt(<CollegePrepBadge />);
  const pill = screen.getByText(BADGE);
  expect(pill).toHaveClass('college-prep-badge');
  rerender(<CollegePrepBadge show={false} />);
  expect(container).toBeEmptyDOMElement();
});

test('CoursesSettings: the badge follows a tagged course title only', async () => {
  mockApi({ 'course.list': [math5, algebra], 'subject.list': [] });
  const { container } = renderAt(<CoursesSettings />);
  const alg = (await screen.findByText('Algebra I')).closest('.settings-row') as HTMLElement;
  const m5 = screen.getByText('Math 5').closest('.settings-row') as HTMLElement;
  expect(badgesIn(alg)).toHaveLength(1);
  expect(badgesIn(m5)).toHaveLength(0);
  expect(badgesIn(container as HTMLElement)).toHaveLength(1);
  expect(await axeViolations(container)).toEqual([]);
});

test('GradebookPage: the course list shows the badge on the tagged course only', async () => {
  signedInGuardian({
    'term.list': [],
    'course.list': [math5, algebra],
    'gradebook.course': (p: { courseId: string }) => gradebookOf(p.courseId === 'alg' ? algebra : math5),
    'lesson.board': { todo: [], inProgress: [], done: [] },
  });
  const { container } = renderAt(<GradebookPage />);
  const alg = await screen.findByRole('button', { name: /Algebra I/ });
  const m5 = screen.getByRole('button', { name: /Math 5/ });
  expect(badgesIn(alg)).toHaveLength(1);
  expect(badgesIn(m5)).toHaveLength(0);
  expect(await axeViolations(container)).toEqual([]);
});

test('LessonsPage: the badge follows the tagged course on its lesson cards and when it is chosen', async () => {
  const lesson = (id: string, title: string, c: Course) => ({
    id,
    title,
    status: 'planned',
    unitId: 'u-' + c.id,
    unitTitle: 'Unit 1',
    courseId: c.id,
    courseTitle: c.title,
    studentId: 'eli',
    position: 1,
    estMinutes: 30,
  });
  signedInGuardian({
    'course.list': [math5, algebra],
    'lesson.board': {
      todo: [lesson('l1', 'Linear equations', algebra), lesson('l2', 'Long division', math5)],
      inProgress: [],
      done: [],
    },
  });
  const { container } = renderAt(<LessonsPage />);
  const alg = await screen.findByRole('group', { name: 'Linear equations' });
  const m5 = screen.getByRole('group', { name: 'Long division' });
  expect(badgesIn(alg)).toHaveLength(1);
  expect(badgesIn(m5)).toHaveLength(0);
  // The course select: a badge beside it only while the tagged course is chosen.
  const header = container.querySelector('.page-header') as HTMLElement;
  expect(badgesIn(header)).toHaveLength(0);
  const select = screen.getByLabelText('Course');
  await within(select).findByRole('option', { name: 'Algebra I' });
  fireEvent.change(select, { target: { value: 'alg' } });
  expect(badgesIn(header)).toHaveLength(1);
  fireEvent.change(select, { target: { value: 'm5' } });
  expect(badgesIn(header)).toHaveLength(0);
  expect(await axeViolations(container)).toEqual([]);
});

test('CompliancePage: a coverage cell badges the college-prep titles only', async () => {
  const tagged: Coverage = {
    ...coverage,
    subjects: coverage.subjects.map((s) =>
      s.subject === 'mathematics'
        ? {
            ...s,
            students: [
              { studentId: 'eli', coveredBy: ['Algebra I', 'Math 5'], collegePrep: ['Algebra I'] },
              { studentId: 'june', coveredBy: ['Math 1'], collegePrep: [] },
            ],
          }
        : s,
    ),
  };
  signedInGuardian({
    'compliance.status': status,
    'compliance.coverage': tagged,
    'program.windows': windows('projected', {}),
    'attachment.list': [],
  });
  const { container } = renderAt(<CompliancePage />);
  const table = await screen.findByRole('table');
  const maths = within(table).getByRole('row', { name: /Mathematics/ });
  const [eliCell, juneCell] = within(maths).getAllByRole('cell');
  expect(eliCell).toHaveTextContent(/^Algebra I College prep, Math 5$/);
  expect(badgesIn(eliCell)).toHaveLength(1);
  expect(badgesIn(juneCell)).toHaveLength(0);
  expect(juneCell).toHaveTextContent(/^Math 1$/);
  // No other row has a tagged course.
  expect(badgesIn(table)).toHaveLength(1);
  expect(await axeViolations(container)).toEqual([]);
});

test('StudentGrades: My grades badges the tagged class only', async () => {
  mockApi({
    'auth.status': studentStatus('eli'),
    'course.list': [math5, algebra],
    'gradebook.course': (p: { courseId: string }) => gradebookOf(p.courseId === 'alg' ? algebra : math5),
  });
  const { container } = renderRoutes(
    [{ path: '/student', element: <StudentShell />, children: [{ path: 'grades', element: <StudentGrades /> }] }],
    '/student/grades',
  );
  const alg = await screen.findByRole('region', { name: /Algebra I/ });
  const m5 = screen.getByRole('region', { name: /Math 5/ });
  expect(badgesIn(alg)).toHaveLength(1);
  expect(badgesIn(m5)).toHaveLength(0);
  // The student sees the badge only: never a "Counts toward" chip.
  expect(screen.queryByText(/Counts toward/)).not.toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});
