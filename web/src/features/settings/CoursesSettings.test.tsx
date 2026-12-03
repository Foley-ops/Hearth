import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { fixtures, mockApi, renderAt, signedInGuardian } from '../../test/render';
import { CoursesSettings } from './CoursesSettings';

test('creates a weighted course; weights must add to 100', async () => {
  const calls = mockApi({
    'course.list': [],
    'subject.list': [{ id: 'math', name: 'Mathematics' }],
    'student.list': fixtures.students,
    'textbook.list': [],
    'course.create': { id: 'c1' },
  });
  const { container } = renderAt(<CoursesSettings />);
  fireEvent.click(await screen.findByRole('button', { name: 'New course' }));
  const dialog = screen.getByRole('dialog', { name: 'New course' });
  fireEvent.change(within(dialog).getByLabelText('Course title'), { target: { value: 'Math 5' } });
  await within(dialog).findByRole('option', { name: 'Mathematics' });
  fireEvent.change(within(dialog).getByLabelText('Subject'), { target: { value: 'math' } });
  fireEvent.change(within(dialog).getByLabelText('Weight 3 (%)'), { target: { value: '20' } });
  expect(within(dialog).getByRole('alert')).toHaveTextContent('Weights must add up to 100 (now 90)');
  expect(within(dialog).getByRole('button', { name: 'Save' })).toBeDisabled();
  fireEvent.change(within(dialog).getByLabelText('Weight 3 (%)'), { target: { value: '30' } });
  fireEvent.click(await within(dialog).findByLabelText('Eli'));
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'course.create')).toBe(true));
  expect(calls.find((c) => c.command === 'course.create')?.payload).toEqual({
    title: 'Math 5',
    subjectId: 'math',
    gradeBand: null,
    gradingScheme: 'weighted',
    weights: { Test: 40, Practice: 30, Project: 30 },
    textbookId: null,
    studentIds: ['eli'],
    level: null,
    collegePrep: false,
    description: '',
    syllabus: '',
    materials: '',
  });
  expect(await axeViolations(container)).toEqual([]);
});

const SUBJECTS = [
  { id: 'math', householdId: 'h', name: 'Mathematics', complianceSubjectsJson: '["mathematics"]', area: null },
  {
    id: 'hist',
    householdId: 'h',
    name: 'History & civics',
    complianceSubjectsJson: '["good_citizenship"]',
    area: 'social_studies',
  },
];

test("sets a subject's area", async () => {
  const calls = mockApi({
    'course.list': [],
    'subject.list': SUBJECTS,
    'subject.update': { ...SUBJECTS[0], area: 'mathematics' },
  });
  const { container } = renderAt(<CoursesSettings />);
  const card = (await screen.findByRole('heading', { name: 'Subjects' })).closest('section')!;
  expect(card).toHaveTextContent('Areas group your courses on Progress → Subject balance and on the transcript.');
  const math = await within(card).findByRole('combobox', { name: 'Area for Mathematics' });
  const hist = within(card).getByRole('combobox', { name: 'Area for History & civics' });
  expect(math).toHaveValue('');
  expect(hist).toHaveValue('social_studies');
  expect(within(card).getByText('good citizenship')).toBeInTheDocument();
  // The ten areas in order, after "No area".
  expect(
    within(math)
      .getAllByRole('option')
      .map((o) => o.textContent),
  ).toEqual([
    'No area',
    'English',
    'Math',
    'Science',
    'Social studies & history',
    'World language',
    'Computer science',
    'Arts',
    'PE & health',
    'Electives',
    'Other',
  ]);
  fireEvent.change(math, { target: { value: 'mathematics' } });
  await waitFor(() => expect(calls.some((c) => c.command === 'subject.update')).toBe(true));
  expect(calls.find((c) => c.command === 'subject.update')?.payload).toEqual({
    id: 'math',
    name: 'Mathematics',
    complianceSubjects: ['mathematics'],
    area: 'mathematics',
  });
  expect(math).toHaveValue('mathematics');
  // Back to "No area" clears it.
  fireEvent.change(hist, { target: { value: '' } });
  await waitFor(() => expect(calls.filter((c) => c.command === 'subject.update')).toHaveLength(2));
  expect(calls.filter((c) => c.command === 'subject.update')[1]?.payload).toEqual({
    id: 'hist',
    name: 'History & civics',
    complianceSubjects: ['good_citizenship'],
    area: null,
  });
  expect(await axeViolations(container)).toEqual([]);
});

test('a new subject starts with no area', async () => {
  const calls = mockApi({
    'course.list': [],
    'subject.list': SUBJECTS,
    'student.list': fixtures.students,
    'textbook.list': [],
    'subject.create': { id: 'latin', householdId: 'h', name: 'Latin', complianceSubjectsJson: '[]', area: null },
    'course.create': { id: 'c1' },
  });
  renderAt(<CoursesSettings />);
  fireEvent.click(await screen.findByRole('button', { name: 'New course' }));
  const dialog = screen.getByRole('dialog', { name: 'New course' });
  fireEvent.change(within(dialog).getByLabelText('Course title'), { target: { value: 'Latin 1' } });
  await within(dialog).findByRole('option', { name: 'Mathematics' });
  expect(within(dialog).queryByLabelText('Area')).toBeNull();
  fireEvent.change(within(dialog).getByLabelText('Subject'), { target: { value: '__new' } });
  fireEvent.change(within(dialog).getByLabelText('New subject name'), { target: { value: 'Latin' } });
  const area = within(dialog).getByLabelText('Area');
  expect(area).toHaveValue('');
  const selected = within(area)
    .getAllByRole('option')
    .filter((o) => (o as HTMLOptionElement).selected);
  expect(selected.map((o) => o.textContent)).toEqual(['No area']);
  fireEvent.change(within(dialog).getByLabelText('Weight 3 (%)'), { target: { value: '30' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'course.create')).toBe(true));
  expect(calls.find((c) => c.command === 'subject.create')?.payload).toEqual({ name: 'Latin', area: null });
  expect(calls.find((c) => c.command === 'course.create')?.payload).toMatchObject({ subjectId: 'latin' });
});

test('a new subject takes the area the guardian picks', async () => {
  const calls = mockApi({
    'course.list': [],
    'subject.list': [],
    'student.list': fixtures.students,
    'textbook.list': [],
    'subject.create': { id: 'latin', householdId: 'h', name: 'Latin', complianceSubjectsJson: '[]', area: null },
    'course.create': { id: 'c1' },
  });
  renderAt(<CoursesSettings />);
  fireEvent.click(await screen.findByRole('button', { name: 'New course' }));
  const dialog = screen.getByRole('dialog', { name: 'New course' });
  fireEvent.change(within(dialog).getByLabelText('Course title'), { target: { value: 'Latin 1' } });
  fireEvent.change(within(dialog).getByLabelText('Subject'), { target: { value: '__new' } });
  fireEvent.change(within(dialog).getByLabelText('New subject name'), { target: { value: 'Latin' } });
  fireEvent.change(within(dialog).getByLabelText('Area'), { target: { value: 'world_language' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'course.create')).toBe(true));
  expect(calls.find((c) => c.command === 'subject.create')?.payload).toEqual({ name: 'Latin', area: 'world_language' });
});

const CHEM = {
  id: 'chem',
  householdId: 'h',
  title: 'Chemistry',
  subjectId: 'sci',
  gradeBand: null,
  gradingScheme: 'points' as const,
  weights: {},
  textbookId: null,
  studentIds: ['eli'],
  collegePrep: false,
  level: null,
};

/** `course.get`: the row with its three record texts, which list rows never carry. */
const CHEM_RECORD = {
  ...CHEM,
  description: 'A full-year introduction to chemistry.',
  syllabus: 'Weeks 1–4: Measurement and matter',
  materials: 'Lab notebook',
};

function courseMocks(extra: Record<string, unknown> = {}) {
  return mockApi({
    'course.list': [CHEM],
    'course.get': CHEM_RECORD,
    'course.update': { ...CHEM, collegePrep: true, level: 'honors' },
    'subject.list': [{ id: 'sci', name: 'Science' }],
    'student.list': fixtures.students,
    'textbook.list': [],
    'attachment.list': [],
    ...extra,
  });
}

test('saves level, college prep, description, syllabus and materials', async () => {
  const calls = courseMocks();
  const { container } = renderAt(<CoursesSettings />);
  fireEvent.click(await screen.findByRole('button', { name: 'Edit Chemistry' }));
  const dialog = screen.getByRole('dialog', { name: 'Edit Chemistry' });
  // The texts are loaded with course.get when the dialog opens.
  await waitFor(() => expect(calls.find((c) => c.command === 'course.get')?.payload).toEqual({ id: 'chem' }));
  fireEvent.click(within(dialog).getByText('Record'));
  const description = within(dialog).getByLabelText('Description');
  await waitFor(() => expect(description).toHaveValue('A full-year introduction to chemistry.'));
  expect(within(dialog).getByLabelText('Syllabus')).toHaveValue('Weeks 1–4: Measurement and matter');
  expect(within(dialog).getByLabelText('Materials and booklist')).toHaveValue('Lab notebook');
  // Character counters against each limit.
  expect(within(dialog).getByText('38 / 4,000')).toBeInTheDocument();
  expect(within(dialog).getByText('33 / 20,000')).toBeInTheDocument();
  expect(within(dialog).getByText('12 / 4,000')).toBeInTheDocument();
  expect(within(dialog).getByText('Save Word files as PDF first.')).toBeInTheDocument();

  // Level: "Not set" then the six levels; nothing is chosen for the guardian.
  const level = within(dialog).getByLabelText('Level');
  expect(level).toHaveValue('');
  expect(
    within(level)
      .getAllByRole('option')
      .map((o) => o.textContent),
  ).toEqual(['Not set', 'Standard', 'Honors', 'AP', 'IB', 'College', 'Other']);
  fireEvent.change(level, { target: { value: 'honors' } });
  const prep = within(dialog).getByLabelText('College prep');
  expect(prep).not.toBeChecked();
  fireEvent.click(prep);
  fireEvent.change(description, { target: { value: 'Chemistry with 18 labs.' } });
  expect(within(dialog).getByText('23 / 4,000')).toBeInTheDocument();
  fireEvent.change(within(dialog).getByLabelText('Syllabus'), {
    target: { value: 'Weeks 1–4: Matter\nWeeks 5–9: Atoms' },
  });
  fireEvent.change(within(dialog).getByLabelText('Materials and booklist'), {
    target: { value: 'Lab notebook\nGoggles' },
  });
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'course.update')).toBe(true));
  expect(calls.find((c) => c.command === 'course.update')?.payload).toEqual({
    id: 'chem',
    title: 'Chemistry',
    subjectId: 'sci',
    gradeBand: null,
    gradingScheme: 'points',
    weights: {},
    textbookId: null,
    studentIds: ['eli'],
    level: 'honors',
    collegePrep: true,
    description: 'Chemistry with 18 labs.',
    syllabus: 'Weeks 1–4: Matter\nWeeks 5–9: Atoms',
    materials: 'Lab notebook\nGoggles',
  });
});

test('an edit saved before course.get answers keeps the stored texts', async () => {
  // course.get never answers: the texts are not sent, so the stored ones are kept.
  const calls = courseMocks({ 'course.get': () => new Promise(() => {}) });
  renderAt(<CoursesSettings />);
  fireEvent.click(await screen.findByRole('button', { name: 'Edit Chemistry' }));
  const dialog = screen.getByRole('dialog', { name: 'Edit Chemistry' });
  expect(within(dialog).getByLabelText('Description')).toBeDisabled();
  fireEvent.click(within(dialog).getByLabelText('College prep'));
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'course.update')).toBe(true));
  const payload = calls.find((c) => c.command === 'course.update')?.payload as Record<string, unknown>;
  expect(payload.collegePrep).toBe(true);
  for (const k of ['description', 'syllabus', 'materials']) expect(payload).not.toHaveProperty(k);
});

test('uploads a course file', async () => {
  // The desktop transport sends the bytes as `attachment.upload` (the browser posts the same fields),
  // and the file opens from the app's own file protocol (S387; Tauri's Windows address form here).
  const w = window as unknown as { __TAURI_INTERNALS__?: unknown };
  w.__TAURI_INTERNALS__ = {
    convertFileSrc: (path: string, protocol: string) => `http://${protocol}.localhost/${encodeURIComponent(path)}`,
  };
  try {
    let files: { id: string; mime: string; bytes: number; originalName: string }[] = [];
    const calls = courseMocks({
      'attachment.list': () => files,
      'attachment.upload': (p: { name: string }) => {
        files = [{ id: 'f1', mime: 'application/pdf', bytes: 2048, originalName: p.name }];
        return files[0];
      },
      'attachment.delete': () => {
        files = [];
        return { ok: true };
      },
    });
    const { container } = renderAt(<CoursesSettings />);
    fireEvent.click(await screen.findByRole('button', { name: 'Edit Chemistry' }));
    const dialog = screen.getByRole('dialog', { name: 'Edit Chemistry' });
    fireEvent.click(within(dialog).getByText('Record'));
    await waitFor(() =>
      expect(calls.find((c) => c.command === 'attachment.list')?.payload).toEqual({
        ownerType: 'course',
        ownerId: 'chem',
      }),
    );
    const input = within(dialog).getByLabelText('Add a file (PDF, image or text)');
    fireEvent.change(input, {
      target: { files: [new File(['%PDF-1.4'], 'syllabus.pdf', { type: 'application/pdf' })] },
    });
    expect(await within(dialog).findByRole('link', { name: 'syllabus.pdf' })).toHaveAttribute(
      'href',
      'http://hearth-file.localhost/f1',
    );
    expect(calls.find((c) => c.command === 'attachment.upload')?.payload).toMatchObject({
      ownerType: 'course',
      ownerId: 'chem',
      name: 'syllabus.pdf',
      mime: 'application/pdf',
      dataBase64: btoa('%PDF-1.4'),
    });
    expect(within(dialog).getByText(/2 KB/)).toBeInTheDocument();
    expect(await axeViolations(container)).toEqual([]);
    fireEvent.click(within(dialog).getByRole('button', { name: 'Remove syllabus.pdf' }));
    await waitFor(() => expect(within(dialog).queryByRole('link', { name: 'syllabus.pdf' })).not.toBeInTheDocument());
    expect(calls.find((c) => c.command === 'attachment.delete')?.payload).toEqual({ id: 'f1' });
  } finally {
    delete w.__TAURI_INTERNALS__;
  }
});

test('a new course has no Files until it is saved', async () => {
  courseMocks({ 'course.list': [] });
  renderAt(<CoursesSettings />);
  fireEvent.click(await screen.findByRole('button', { name: 'New course' }));
  const dialog = screen.getByRole('dialog', { name: 'New course' });
  expect(within(dialog).getByLabelText('Description')).toBeEnabled();
  expect(within(dialog).queryByLabelText('Add a file (PDF, image or text)')).toBeNull();
});

/** Eli's target: a Science area row, a Lab science row and a "Chemistry" course row; a test row can't link. */
const ELI_TARGET = {
  id: 't1',
  studentId: 'eli',
  name: 'Sample State University',
  requirements: [
    { id: 'r-sci', kind: 'area', area: 'science', lab: false, label: '' },
    { id: 'r-lab', kind: 'area', area: 'science', lab: true, label: '' },
    { id: 'r-chem', kind: 'course', area: null, lab: false, label: 'Chemistry' },
    { id: 'r-test', kind: 'test', area: null, lab: false, label: 'SAT or ACT' },
  ],
};

test('the course dialog links a course', async () => {
  const chem = { ...CHEM, studentIds: ['eli', 'june'] };
  const calls = signedInGuardian({
    'course.list': [chem],
    'course.get': { ...CHEM_RECORD, studentIds: ['eli', 'june'] },
    'subject.list': [{ id: 'sci', name: 'Science' }],
    'textbook.list': [],
    'attachment.list': [],
    'college.courseLinks': [
      {
        courseId: 'chem',
        studentId: 'eli',
        requirementId: 'r-lab',
        target: 'Sample State University',
        row: 'Lab science',
      },
    ],
    'college.list': (p: { studentId: string }) =>
      p.studentId === 'eli'
        ? {
            targets: [ELI_TARGET],
            links: [
              { id: 'l1', requirementId: 'r-lab', courseId: 'chem', transcriptEntryId: null, externalResultId: null },
            ],
            results: [],
            searchUrl: '',
          }
        : { targets: [], links: [], results: [], searchUrl: '' },
    'college.link': { id: 'l2', requirementId: 'r-chem', courseId: 'chem' },
    'college.unlink': { ok: true, removed: 1 },
  });
  const { container } = renderAt(<CoursesSettings />);
  // The course row carries its chip.
  const row = (await screen.findByText('Chemistry')).closest('.settings-row') as HTMLElement;
  expect(await within(row).findByText('Counts toward: Sample State University · Lab science')).toHaveClass(
    'counts-toward-chip',
  );
  fireEvent.click(screen.getByRole('button', { name: 'Edit Chemistry' }));
  const dialog = screen.getByRole('dialog', { name: 'Edit Chemistry' });
  // The target rows of the enrolled children, "<child> · <target> · <row>"; the linked one is a chip.
  const select = await within(dialog).findByLabelText('Counts toward');
  await waitFor(() => expect(calls).toContainEqual({ command: 'college.list', payload: { studentId: 'june' } }));
  expect(
    within(select)
      .getAllByRole('option')
      .map((o) => o.textContent),
  ).toEqual([
    'Add a requirement…',
    'Eli · Sample State University · Science',
    'Eli · Sample State University · Chemistry',
  ]);
  expect(within(dialog).getByText('Eli · Sample State University · Lab science')).toBeInTheDocument();
  fireEvent.change(select, { target: { value: 'r-chem' } });
  await waitFor(() =>
    expect(calls).toContainEqual({ command: 'college.link', payload: { requirementId: 'r-chem', courseId: 'chem' } }),
  );
  fireEvent.click(within(dialog).getByRole('button', { name: 'Remove Eli · Sample State University · Lab science' }));
  await waitFor(() =>
    expect(calls).toContainEqual({ command: 'college.unlink', payload: { requirementId: 'r-lab', courseId: 'chem' } }),
  );
  expect(await axeViolations(container)).toEqual([]);
});

test('a course whose children have no target, and a new course, show no Counts toward', async () => {
  const calls = signedInGuardian({
    'course.list': [CHEM],
    'course.get': CHEM_RECORD,
    'subject.list': [{ id: 'sci', name: 'Science' }],
    'textbook.list': [],
    'attachment.list': [],
    'college.courseLinks': [],
    'college.list': { targets: [], links: [], results: [], searchUrl: '' },
  });
  renderAt(<CoursesSettings />);
  fireEvent.click(await screen.findByRole('button', { name: 'Edit Chemistry' }));
  const dialog = screen.getByRole('dialog', { name: 'Edit Chemistry' });
  expect(await within(dialog).findByText('Lab notebook', { exact: false, selector: 'textarea' })).toBeTruthy();
  await waitFor(() => expect(calls).toContainEqual({ command: 'college.list', payload: { studentId: 'eli' } }));
  await new Promise((r) => setTimeout(r, 30));
  expect(within(dialog).queryByLabelText('Counts toward')).toBeNull();
  fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
  fireEvent.click(screen.getByRole('button', { name: 'New course' }));
  expect(within(screen.getByRole('dialog', { name: 'New course' })).queryByLabelText('Counts toward')).toBeNull();
});
