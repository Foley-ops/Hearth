import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { GradebookPage } from '../features/gradebook/GradebookPage';
import type { Course, Gradebook } from '../features/gradebook/types';
import { LessonsPage } from '../features/lessons/LessonsPage';
import { TranscriptPage } from '../features/portfolio/TranscriptPage';
import { CoursesSettings } from '../features/settings/CoursesSettings';
import { StudentGrades } from '../features/student/StudentGrades';
import { StudentShell } from '../features/student/StudentShell';
import { axeViolations } from '../test/axe';
import { fixtures, mockApi, renderAt, renderRoutes, signedInGuardian, studentStatus } from '../test/render';
import type { CourseLink } from './CountsToward';

/** Eli's Algebra I is linked to a row of his target; June has a link on it too; Math 5 has none. */
const base: Omit<Course, 'id' | 'title'> = {
  subjectId: 'math',
  gradeBand: null,
  gradingScheme: 'points',
  weights: {},
  textbookId: null,
  studentIds: ['eli', 'june'],
  level: null,
};
const algebra: Course = { ...base, id: 'alg', title: 'Algebra I', collegePrep: true };
const math5: Course = { ...base, id: 'm5', title: 'Math 5', collegePrep: false };

const LINKS: CourseLink[] = [
  { courseId: 'alg', studentId: 'eli', requirementId: 'r-eli', target: 'Sample State University', row: 'Algebra I' },
  { courseId: 'alg', studentId: 'june', requirementId: 'r-june', target: 'Example College', row: 'Math' },
];
const ELI_CHIP = 'Counts toward: Sample State University · Algebra I';
const JUNE_CHIP = 'Counts toward: Example College · Math';

function gradebookOf(c: Course): Gradebook {
  return { course: c, rows: [], average: { percent: null, letter: null, mastery: null, display: '–' } };
}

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

/** Eli's record: the Algebra I line (from the course) and a past Geometry line linked on its own. */
const record = {
  currentYear: '2026–27',
  entries: [
    ['l-alg', 'Algebra I', 'alg'],
    ['l-geo', 'Geometry', null],
  ].map(([id, title, courseId]) => ({
    id,
    studentId: 'eli',
    courseId,
    schoolYear: '2026–27',
    gradeLabel: '9th grade',
    title,
    finalGrade: '',
    credits: 1,
    notes: '',
    area: 'mathematics',
    level: null,
    whereTaken: null,
    provider: '',
    countsForHs: true,
    completed: false,
    collegePrep: courseId === 'alg',
    isLab: false,
    description: '',
    syllabus: '',
    materials: '',
  })),
  creditsByArea: { areas: [], totalEarned: 0, totalInProgress: 2, notHighSchool: 0 },
  meta: null,
};
const collegeList = {
  targets: [
    {
      id: 't1',
      studentId: 'eli',
      name: 'Sample State University',
      entryTerm: '',
      sourceUrl: 'https://admissions.example.edu',
      checkedOn: '2026-11-30',
      cdsYear: '',
      notes: '',
      position: 0,
      updatedAt: '2026-11-30T12:00:00Z',
      requirements: [
        { id: 'r-eli', kind: 'course', area: null, lab: false, label: 'Algebra I' },
        { id: 'r-math', kind: 'area', area: 'mathematics', lab: false, label: '' },
      ],
    },
  ],
  links: [
    { id: 'k1', requirementId: 'r-eli', courseId: 'alg', transcriptEntryId: null, externalResultId: null },
    { id: 'k2', requirementId: 'r-math', courseId: null, transcriptEntryId: 'l-geo', externalResultId: null },
  ],
  results: [],
  searchUrl: '',
};

/** Every mock the four guardian screens need, including the college answers. */
const handlers = {
  'course.list': [math5, algebra],
  'subject.list': [],
  'term.list': [],
  'gradebook.course': (p: { courseId: string }) => gradebookOf(p.courseId === 'alg' ? algebra : math5),
  'lesson.board': {
    todo: [lesson('l1', 'Linear equations', algebra), lesson('l2', 'Long division', math5)],
    inProgress: [],
    done: [],
  },
  'transcript.list': record,
  'college.courseLinks': LINKS,
  'college.list': collegeList,
};

const chipsIn = (el: HTMLElement) =>
  Array.from(el.querySelectorAll('.counts-toward-chip')).map((c) => c.textContent ?? '');

const coteacherStatus = {
  setupNeeded: false,
  signedIn: true,
  me: { ...fixtures.me, role: 'coteacher', user: { ...fixtures.me.user, role: 'coteacher' } },
  studentTiles: [],
  householdName: 'Demo Homeschool',
};

test('chips show on Settings → Courses, Gradebook, Lessons and the record for a guardian', async () => {
  // Settings → Courses: every child's link on the course, after the badge.
  let calls = signedInGuardian(handlers);
  let view = renderAt(<CoursesSettings />);
  const algRow = (await screen.findByText('Algebra I')).closest('.settings-row') as HTMLElement;
  await waitFor(() => expect(chipsIn(algRow)).toEqual([ELI_CHIP, JUNE_CHIP]));
  const badge = within(algRow).getByText('College prep');
  expect(badge.compareDocumentPosition(within(algRow).getByText(ELI_CHIP)) & Node.DOCUMENT_POSITION_FOLLOWING).toBe(
    Node.DOCUMENT_POSITION_FOLLOWING,
  );
  expect(chipsIn(screen.getByText('Math 5').closest('.settings-row') as HTMLElement)).toEqual([]);
  expect(calls).toContainEqual({ command: 'college.courseLinks', payload: {} });
  expect(await axeViolations(view.container)).toEqual([]);
  view.unmount();

  // Gradebook: the chosen child's (Eli's) links only, next to the course.
  calls = signedInGuardian(handlers);
  view = renderAt(<GradebookPage />);
  const alg = await screen.findByRole('button', { name: /Algebra I/ });
  await waitFor(() => expect(chipsIn(alg)).toEqual([ELI_CHIP]));
  expect(calls).toContainEqual({ command: 'college.courseLinks', payload: {} });
  expect(chipsIn(screen.getByRole('button', { name: /Math 5/ }))).toEqual([]);
  expect(await axeViolations(view.container)).toEqual([]);
  view.unmount();

  // Lessons: on the course's lesson cards, and beside the course select while it is chosen.
  calls = signedInGuardian(handlers);
  view = renderAt(<LessonsPage />);
  const card = await screen.findByRole('group', { name: 'Linear equations' });
  await waitFor(() => expect(chipsIn(card)).toEqual([ELI_CHIP]));
  expect(chipsIn(screen.getByRole('group', { name: 'Long division' }))).toEqual([]);
  expect(calls).toContainEqual({ command: 'college.courseLinks', payload: {} });
  const header = view.container.querySelector('.page-header') as HTMLElement;
  expect(chipsIn(header)).toEqual([]);
  const select = screen.getByLabelText('Course');
  await within(select).findByRole('option', { name: 'Algebra I' });
  fireEvent.change(select, { target: { value: 'alg' } });
  expect(chipsIn(header)).toEqual([ELI_CHIP]);
  fireEvent.change(select, { target: { value: 'm5' } });
  expect(chipsIn(header)).toEqual([]);
  expect(await axeViolations(view.container)).toEqual([]);
  view.unmount();

  // The record: a line's chips come from `college.list` (through its course, or its own link).
  calls = signedInGuardian(handlers);
  view = renderRoutes([{ path: '/transcript/:studentId', element: <TranscriptPage /> }], '/transcript/eli');
  const line = (await screen.findByRole('button', { name: 'Algebra I' })).closest('tr') as HTMLElement;
  await waitFor(() => expect(chipsIn(line)).toEqual([ELI_CHIP]));
  const geo = screen.getByRole('button', { name: 'Geometry' }).closest('tr') as HTMLElement;
  expect(chipsIn(geo)).toEqual(['Counts toward: Sample State University · Math']);
  expect(calls).toContainEqual({ command: 'college.list', payload: { studentId: 'eli' } });
  expect(await axeViolations(view.container)).toEqual([]);
});

test('no chips and no `college.courseLinks` call for a co-teacher', async () => {
  const screens: [string, () => ReturnType<typeof renderAt>, () => Promise<unknown>][] = [
    ['Settings → Courses', () => renderAt(<CoursesSettings />), () => screen.findByText('Algebra I')],
    ['Gradebook', () => renderAt(<GradebookPage />), () => screen.findByRole('button', { name: /Algebra I/ })],
    ['Lessons', () => renderAt(<LessonsPage />), () => screen.findByRole('group', { name: 'Linear equations' })],
    [
      'the record',
      () => renderRoutes([{ path: '/transcript/:studentId', element: <TranscriptPage /> }], '/transcript/eli'),
      () => screen.findByRole('button', { name: 'Algebra I' }),
    ],
  ];
  for (const [name, render, ready] of screens) {
    const calls = signedInGuardian({ ...handlers, 'auth.status': coteacherStatus });
    const view = render();
    await ready();
    await waitFor(() => expect(calls.some((c) => c.command === 'auth.status')).toBe(true));
    // Let the session and any query settle before asserting nothing came.
    await new Promise((r) => setTimeout(r, 50));
    expect(screen.getAllByText('College prep').length, name).toBeGreaterThan(0);
    expect(screen.queryByText(/Counts toward/), name).toBeNull();
    expect(
      calls.filter((c) => c.command.startsWith('college.')),
      name,
    ).toEqual([]);
    view.unmount();
  }
});

test('My grades shows the badge and never a chip', async () => {
  const calls = mockApi({
    ...handlers,
    'auth.status': studentStatus('eli'),
  });
  const { container } = renderRoutes(
    [{ path: '/student', element: <StudentShell />, children: [{ path: 'grades', element: <StudentGrades /> }] }],
    '/student/grades',
  );
  const alg = await screen.findByRole('region', { name: /Algebra I/ });
  expect(within(alg).getByText('College prep')).toHaveClass('college-prep-badge');
  await new Promise((r) => setTimeout(r, 50));
  expect(screen.queryByText(/Counts toward/)).toBeNull();
  expect(container.querySelector('.counts-toward-chip')).toBeNull();
  expect(calls.filter((c) => c.command.startsWith('college.'))).toEqual([]);
  expect(await axeViolations(container)).toEqual([]);
});
