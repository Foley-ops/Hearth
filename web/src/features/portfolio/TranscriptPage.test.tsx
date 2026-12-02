import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { fixtures, renderRoutes, signedInGuardian } from '../../test/render';
import { TranscriptPage, type TranscriptEntry } from './TranscriptPage';

afterEach(() => vi.restoreAllMocks());

const e = (
  id: string,
  schoolYear: string,
  title: string,
  finalGrade: string,
  credits: number,
  more: Partial<TranscriptEntry> = {},
): TranscriptEntry => ({
  id,
  studentId: 'eli',
  courseId: null,
  schoolYear,
  gradeLabel: 'Grade 5',
  title,
  finalGrade,
  credits,
  notes: '',
  area: null,
  level: null,
  whereTaken: null,
  provider: '',
  countsForHs: false,
  completed: true,
  collegePrep: false,
  isLab: false,
  description: '',
  syllabus: '',
  materials: '',
  ...more,
});

const page = (path = '/transcript/eli') =>
  renderRoutes([{ path: '/transcript/:studentId', element: <TranscriptPage /> }], path);

/** Uploads go over `attachment.upload` in the desktop transport (the browser posts the same fields). */
function asDesktop() {
  const w = window as unknown as { __TAURI_INTERNALS__?: unknown };
  w.__TAURI_INTERNALS__ = {};
  return () => delete w.__TAURI_INTERNALS__;
}

test('years, edits, fill and Build PDF', async () => {
  const calls = signedInGuardian({
    'transcript.list': {
      currentYear: '2026–27',
      entries: [
        e('a', '2025–26', 'Life Science', 'B+', 0.5, { countsForHs: true }),
        e('b', '2026–27', 'Prealgebra', '92%', 0, { completed: false }),
      ],
      creditsByArea: { areas: [], totalEarned: 0.5, totalInProgress: 0, notHighSchool: 1 },
      meta: null,
    },
    'transcript.upsert': e('b', '2026–27', 'Prealgebra', 'A', 1),
    'transcript.fill': [],
    'transcript.pdf': { fileName: 'eli-transcript.pdf', mime: 'application/pdf', dataBase64: 'JVBERg==' },
  });
  vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:x');
  vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {});
  vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
  const { container } = page();
  expect(await screen.findByRole('heading', { name: 'Eli’s transcript' })).toBeInTheDocument();
  // The two record cards, then the school years, newest first.
  const years = screen.getAllByRole('heading', { level: 2 }).map((h) => h.textContent);
  expect(years).toEqual([
    'High-school credits by area',
    'GPA and grading scale',
    '2026–27 · Grade 5',
    '2025–26 · Grade 5',
  ]);
  // Each year's summary sits in its card's head, beside the year heading (Transcript.dc.html).
  const sumOf = (heading: string) =>
    screen.getByRole('heading', { level: 2, name: heading }).parentElement?.querySelector('.year-sum')?.textContent;
  expect(sumOf('2025–26 · Grade 5')).toBe('High school: 0.5 credits earned');
  expect(sumOf('2026–27 · Grade 5')).toBe('No high-school credits');
  const grade = screen.getByLabelText('Final grade for Prealgebra');
  fireEvent.change(grade, { target: { value: 'A' } });
  fireEvent.blur(grade);
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'transcript.upsert',
      payload: expect.objectContaining({ id: 'b', finalGrade: 'A', credits: 0 }),
    }),
  );
  fireEvent.click(screen.getByRole('button', { name: 'Add this year’s courses (2026–27)' }));
  await waitFor(() => expect(calls).toContainEqual({ command: 'transcript.fill', payload: { studentId: 'eli' } }));
  fireEvent.click(screen.getByRole('button', { name: 'Build transcript PDF' }));
  // "High-school courses only" is on by default here: Life Science counts for high school.
  await waitFor(() =>
    expect(calls).toContainEqual({ command: 'transcript.pdf', payload: { studentId: 'eli', hsOnly: true } }),
  );
  expect(await axeViolations(container)).toEqual([]);
});

test('Export record and "High-school courses only" apply to both downloads', async () => {
  const list = (countsForHs: boolean) => ({
    currentYear: '2026–27',
    entries: [e('a', '2025–26', 'Life Science', 'B+', 0.5, { countsForHs })],
    creditsByArea: { areas: [], totalEarned: 0, totalInProgress: 0, notHighSchool: countsForHs ? 0 : 1 },
    meta: null,
  });
  const zip = { fileName: 'eli-high-school-record.zip', mime: 'application/zip', dataBase64: 'UEsFBg==' };
  const calls = signedInGuardian({
    'transcript.list': list(false),
    'transcript.export': zip,
    'transcript.pdf': { fileName: 'eli-transcript.pdf', mime: 'application/pdf', dataBase64: 'JVBERg==' },
  });
  vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:x');
  vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {});
  const saved: string[] = [];
  vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (this: HTMLAnchorElement) {
    saved.push(this.download);
  });
  page();
  await screen.findByRole('heading', { name: 'Eli’s transcript' });
  // No line counts for high school: off by default.
  const hs = screen.getByRole('checkbox', { name: 'High-school courses only' });
  expect(hs).not.toBeChecked();
  fireEvent.click(screen.getByRole('button', { name: 'Export record' }));
  await waitFor(() =>
    expect(calls).toContainEqual({ command: 'transcript.export', payload: { studentId: 'eli', hsOnly: false } }),
  );
  await waitFor(() => expect(saved).toContain('eli-high-school-record.zip'));
  // Ticked, it goes with both the export and the transcript PDF.
  fireEvent.click(hs);
  expect(hs).toBeChecked();
  fireEvent.click(screen.getByRole('button', { name: 'Export record' }));
  await waitFor(() =>
    expect(calls).toContainEqual({ command: 'transcript.export', payload: { studentId: 'eli', hsOnly: true } }),
  );
  fireEvent.click(screen.getByRole('button', { name: 'Build transcript PDF' }));
  await waitFor(() =>
    expect(calls).toContainEqual({ command: 'transcript.pdf', payload: { studentId: 'eli', hsOnly: true } }),
  );
  await waitFor(() => expect(saved).toContain('eli-transcript.pdf'));
  // The buttons sit in the mockup's order: the checkbox, Export record, then Build transcript PDF.
  const order = [
    hs,
    screen.getByRole('button', { name: 'Export record' }),
    screen.getByRole('button', { name: 'Build transcript PDF' }),
  ];
  expect(order[0].compareDocumentPosition(order[1]) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(order[1].compareDocumentPosition(order[2]) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
});

test('"High-school courses only" is on by default when a line counts for high school; a co-teacher can export', async () => {
  const calls = signedInGuardian({
    'auth.status': {
      setupNeeded: false,
      signedIn: true,
      me: { ...fixtures.me, role: 'coteacher', user: { ...fixtures.me.user, role: 'coteacher' } },
      studentTiles: [],
      householdName: 'Demo Homeschool',
    },
    'transcript.list': {
      currentYear: '2026–27',
      entries: [e('a', '2025–26', 'Algebra I', 'A', 1, { countsForHs: true })],
      creditsByArea: { areas: [], totalEarned: 1, totalInProgress: 0, notHighSchool: 0 },
      meta: null,
    },
    'transcript.export': { fileName: 'eli-high-school-record.zip', mime: 'application/zip', dataBase64: 'UEsFBg==' },
  });
  vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:x');
  vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {});
  vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
  page();
  await waitFor(() => expect(screen.getByRole('checkbox', { name: 'High-school courses only' })).toBeChecked());
  fireEvent.click(screen.getByRole('button', { name: 'Export record' }));
  await waitFor(() =>
    expect(calls).toContainEqual({ command: 'transcript.export', payload: { studentId: 'eli', hsOnly: true } }),
  );
});

test('keeps the title {name}’s transcript', async () => {
  signedInGuardian({ 'transcript.list': { currentYear: '2026–27', entries: [] } });
  const view = page();
  expect(await screen.findByRole('heading', { level: 1, name: 'Eli’s transcript' })).toBeInTheDocument();
  expect(screen.getByText(/›\s*Transcript/)).toBeInTheDocument();
  expect(screen.getByRole('link', { name: 'Portfolio' })).toHaveAttribute('href', '/portfolio/eli');
  view.unmount();
  signedInGuardian({ 'transcript.list': { currentYear: '2026–27', entries: [] } });
  page('/transcript/june');
  expect(await screen.findByRole('heading', { level: 1, name: 'June’s transcript' })).toBeInTheDocument();
  expect(screen.queryByRole('heading', { name: /record/i })).toBeNull();
});

test('shows area, level, where, badges and markers per line', async () => {
  signedInGuardian({
    'transcript.list': {
      currentYear: '2026–27',
      entries: [
        e('c', '2025–26', 'Chemistry', 'B+', 1, {
          area: 'science',
          isLab: true,
          level: 'standard',
          whereTaken: 'coop',
          provider: 'Riverside Co-op',
          countsForHs: true,
          collegePrep: true,
          syllabus: 'Weeks 1–4',
        }),
        e('u', '2025–26', 'US History', '', 1, { area: 'social_studies', whereTaken: 'home', completed: false }),
      ],
      fileCounts: { c: 2 },
    },
  });
  page();
  const row = (await screen.findByRole('button', { name: 'Chemistry' })).closest('tr')!;
  const cells = within(row)
    .getAllByRole('cell')
    .map((c) => c.textContent);
  expect(cells.slice(0, 3)).toEqual(['Science · lab', 'Standard', 'Co-op · Riverside Co-op']);
  expect(within(row).getByText('College prep')).toBeInTheDocument();
  expect(within(row).getByText('Syllabus · 2 files')).toBeInTheDocument();
  expect(within(row).getByRole('checkbox', { name: 'Completed: Chemistry' })).toBeChecked();
  expect(within(row).getByRole('checkbox', { name: 'Counts for high school: Chemistry' })).toBeChecked();
  const us = screen.getByRole('button', { name: 'US History' }).closest('tr')!;
  expect(within(us).queryByText('College prep')).toBeNull();
  expect(
    within(us)
      .getAllByRole('cell')
      .map((c) => c.textContent)
      .slice(0, 3),
  ).toEqual(['Social studies & history', '—', 'Home']);
  expect(within(us).getByRole('checkbox', { name: 'Completed: US History' })).not.toBeChecked();
});

test('filters High school and College prep', async () => {
  signedInGuardian({
    'transcript.list': {
      currentYear: '2026–27',
      entries: [
        e('a', '2025–26', 'Algebra I', 'A', 1, { countsForHs: true, collegePrep: true }),
        e('b', '2025–26', 'English 9', 'A', 1, { countsForHs: true }),
        e('c', '2024–25', 'Life Science', 'A', 0),
      ],
    },
  });
  page();
  await screen.findByRole('button', { name: 'Algebra I' });
  const titles = () =>
    ['Algebra I', 'English 9', 'Life Science'].filter((n) => screen.queryByRole('button', { name: n }));
  expect(titles()).toEqual(['Algebra I', 'English 9', 'Life Science']);
  const filters = screen.getByRole('group', { name: 'Show' });
  expect(within(filters).getByRole('button', { name: 'All' })).toHaveAttribute('aria-pressed', 'true');
  fireEvent.click(within(filters).getByRole('button', { name: 'High school' }));
  expect(within(filters).getByRole('button', { name: 'High school' })).toHaveAttribute('aria-pressed', 'true');
  expect(titles()).toEqual(['Algebra I', 'English 9']);
  // A year with no shown line has no card.
  expect(screen.queryByRole('heading', { name: /2024–25/ })).toBeNull();
  fireEvent.click(within(filters).getByRole('button', { name: 'College prep' }));
  expect(titles()).toEqual(['Algebra I']);
  fireEvent.click(within(filters).getByRole('button', { name: 'All' }));
  expect(titles()).toEqual(['Algebra I', 'English 9', 'Life Science']);
});

test('the Completed tick saves', async () => {
  const calls = signedInGuardian({
    'transcript.list': {
      currentYear: '2026–27',
      entries: [e('a', '2026–27', 'Algebra II', 'B+', 1, { countsForHs: true, syllabus: 'Units 1–9' })],
    },
    'transcript.upsert': (p: TranscriptEntry) => p,
  });
  page();
  const tick = await screen.findByRole('checkbox', { name: 'Completed: Algebra II' });
  expect(tick).toBeChecked();
  fireEvent.click(tick);
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'transcript.upsert')?.payload).toMatchObject({
      id: 'a',
      completed: false,
      countsForHs: true,
      syllabus: 'Units 1–9',
      finalGrade: 'B+',
      credits: 1,
    }),
  );
  fireEvent.click(screen.getByRole('checkbox', { name: 'Counts for high school: Algebra II' }));
  await waitFor(() =>
    expect(calls.filter((c) => c.command === 'transcript.upsert')[1]?.payload).toMatchObject({
      id: 'a',
      countsForHs: false,
    }),
  );
});

test('adds a past course with a syllabus and a file', async () => {
  const done = asDesktop();
  try {
    const calls = signedInGuardian({
      'transcript.list': { currentYear: '2026–27', entries: [] },
      'transcript.upsert': (p: Partial<TranscriptEntry>) => ({ ...e('new1', '2024–25', 'Chemistry', '', 0), ...p }),
      'attachment.upload': (p: { name: string }) => ({
        id: 'f1',
        mime: 'application/pdf',
        bytes: 8,
        originalName: p.name,
      }),
    });
    const { container } = page();
    fireEvent.click(await screen.findByRole('button', { name: 'Add a past course' }));
    const dialog = screen.getByRole('dialog', { name: 'Add a past course' });
    // Completed is ticked by default.
    expect(within(dialog).getByRole('checkbox', { name: 'Completed' })).toBeChecked();
    // Lab science shows only for Science.
    expect(within(dialog).queryByRole('checkbox', { name: 'Lab science' })).toBeNull();
    fireEvent.change(within(dialog).getByLabelText('Course'), { target: { value: 'Chemistry' } });
    fireEvent.change(within(dialog).getByLabelText('School year'), { target: { value: '2024–25' } });
    fireEvent.change(within(dialog).getByLabelText('Area'), { target: { value: 'science' } });
    fireEvent.click(within(dialog).getByRole('checkbox', { name: 'Lab science' }));
    fireEvent.click(within(dialog).getByRole('checkbox', { name: 'Counts for high school' }));
    fireEvent.change(within(dialog).getByLabelText('Where taken'), { target: { value: 'coop' } });
    fireEvent.change(within(dialog).getByLabelText('Provider'), { target: { value: 'Riverside Co-op' } });
    fireEvent.change(within(dialog).getByLabelText('Credits'), { target: { value: '1' } });
    fireEvent.change(within(dialog).getByLabelText('Syllabus'), { target: { value: 'Weeks 1–4: matter' } });
    fireEvent.change(within(dialog).getByLabelText('Add a file (PDF, image or text)'), {
      target: { files: [new File(['%PDF-1.4'], 'lab-reports.pdf', { type: 'application/pdf' })] },
    });
    expect(await within(dialog).findByText('lab-reports.pdf')).toBeInTheDocument();
    expect(calls.some((c) => c.command === 'attachment.upload')).toBe(false);
    expect(await axeViolations(container.ownerDocument.body)).toEqual([]);
    fireEvent.click(within(dialog).getByRole('button', { name: 'Add to transcript' }));
    await waitFor(() => expect(calls.some((c) => c.command === 'attachment.upload')).toBe(true));
    const upsertAt = calls.findIndex((c) => c.command === 'transcript.upsert');
    const uploadAt = calls.findIndex((c) => c.command === 'attachment.upload');
    expect(upsertAt).toBeGreaterThan(-1);
    expect(upsertAt).toBeLessThan(uploadAt);
    const sent = calls[upsertAt].payload;
    expect(sent).toMatchObject({
      studentId: 'eli',
      courseId: null,
      schoolYear: '2024–25',
      title: 'Chemistry',
      area: 'science',
      isLab: true,
      whereTaken: 'coop',
      provider: 'Riverside Co-op',
      credits: 1,
      completed: true,
      countsForHs: true,
      collegePrep: false,
      syllabus: 'Weeks 1–4: matter',
    });
    expect(sent.id).toBeUndefined();
    // A past year with no line on the record carries no grade label, never the current one.
    expect(sent.gradeLabel).toBe('');
    expect(calls[uploadAt].payload).toMatchObject({
      ownerType: 'transcript_entry',
      ownerId: 'new1',
      name: 'lab-reports.pdf',
      dataBase64: btoa('%PDF-1.4'),
    });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  } finally {
    done();
  }
});

test('a past course takes the grade label of its year on the record, never the current one', async () => {
  const calls = signedInGuardian({
    'transcript.list': {
      currentYear: '2026–27',
      entries: [
        e('n', '2026–27', 'Algebra II', '', 1, { gradeLabel: '11th grade', completed: false }),
        e('o', '2024–25', 'English 9', 'A', 1, { gradeLabel: '9th grade' }),
        e('p', '2023–24', 'Life Science', 'A', 0.5, { gradeLabel: '' }),
      ],
    },
    'transcript.upsert': (p: Partial<TranscriptEntry>) => ({ ...e('new', '2024–25', 'X', '', 0), ...p }),
  });
  page();
  // A year whose lines carry no label is headed by the year alone, with no dangling " · ".
  expect(await screen.findByRole('heading', { level: 2, name: '2023–24' })).toBeInTheDocument();
  expect(screen.getByRole('heading', { level: 2, name: '2024–25 · 9th grade' })).toBeInTheDocument();
  const add = async (year: string) => {
    fireEvent.click(screen.getByRole('button', { name: 'Add a past course' }));
    const dialog = screen.getByRole('dialog', { name: 'Add a past course' });
    fireEvent.change(within(dialog).getByLabelText('Course'), { target: { value: `Course ${year}` } });
    fireEvent.change(within(dialog).getByLabelText('School year'), { target: { value: year } });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Add to transcript' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    return calls.filter((c) => c.command === 'transcript.upsert').at(-1)!.payload;
  };
  // Typed with a hyphen, as the server stores it with a dash.
  expect(await add('2024-25')).toMatchObject({ schoolYear: '2024-25', gradeLabel: '9th grade' });
  expect(await add('2022–23')).toMatchObject({ schoolYear: '2022–23', gradeLabel: '' });
  expect(await add('2023–24')).toMatchObject({ schoolYear: '2023–24', gradeLabel: '' });
  // The current year is unchanged: the server gives it the student's grade label.
  expect(await add('2026–27')).not.toHaveProperty('gradeLabel');
});

test('a co-teacher sees the record read-only; a guardian can edit it', async () => {
  const coteacher = {
    setupNeeded: false,
    signedIn: true,
    me: { ...fixtures.me, role: 'coteacher', user: { ...fixtures.me.user, role: 'coteacher' } },
    studentTiles: [],
    householdName: 'Demo Homeschool',
  };
  for (const role of ['coteacher', 'guardian'] as const) {
    const edits = role === 'guardian';
    const calls = signedInGuardian({
      ...(edits ? {} : { 'auth.status': coteacher }),
      'transcript.list': {
        currentYear: '2026–27',
        entries: [
          // Science taken at a co-op, so the drawer also shows Provider and Lab science.
          e('g', '2025–26', 'Chemistry', 'B+', 1.5, {
            countsForHs: true,
            syllabus: 'Proofs',
            area: 'science',
            whereTaken: 'coop',
            provider: 'Hill Co-op',
          }),
        ],
        fileCounts: { g: 1 },
      },
      'attachment.list': [{ id: 'f', mime: 'application/pdf', bytes: 1, originalName: 'proofs.pdf' }],
    });
    const view = page();
    const row = (await screen.findByRole('button', { name: 'Chemistry' })).closest('tr')!;
    await waitFor(() => expect(calls.some((c) => c.command === 'auth.status')).toBe(true));
    // The PDF and the record export are any adult's (matrix: transcript.pdf / .export A A D D).
    expect(screen.getByRole('button', { name: 'Build transcript PDF' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Export record' })).toBeInTheDocument();
    if (edits) {
      expect(await screen.findByRole('button', { name: 'Add a past course' })).toBeInTheDocument();
      expect(screen.getByRole('button', { name: 'Add this year’s courses (2026–27)' })).toBeInTheDocument();
      expect(within(row).getByLabelText('Final grade for Chemistry')).toHaveValue('B+');
      expect(within(row).getByLabelText('Credits for Chemistry')).toHaveValue(1.5);
      expect(within(row).getByRole('checkbox', { name: 'Completed: Chemistry' })).toBeEnabled();
      expect(within(row).getByRole('checkbox', { name: 'Counts for high school: Chemistry' })).toBeEnabled();
    } else {
      expect(screen.queryByRole('button', { name: 'Add a past course' })).toBeNull();
      expect(screen.queryByRole('button', { name: /Add this year’s courses/ })).toBeNull();
      // Values as text, the ticks read-only.
      expect(within(row).queryByRole('textbox')).toBeNull();
      expect(within(row).queryByRole('spinbutton')).toBeNull();
      const cells = within(row)
        .getAllByRole('cell')
        .map((c) => c.textContent);
      expect(cells.slice(3, 5)).toEqual(['B+', '1.5']);
      expect(within(row).getByRole('checkbox', { name: 'Completed: Chemistry' })).toBeDisabled();
      expect(within(row).getByRole('checkbox', { name: 'Counts for high school: Chemistry' })).toBeDisabled();
    }
    fireEvent.click(within(row).getByRole('button', { name: 'Chemistry' }));
    const drawer = screen.getByRole('complementary', { name: 'Chemistry' });
    const own = await within(drawer).findByRole('group', { name: 'Files' });
    expect(await within(own).findByRole('link', { name: 'proofs.pdf' })).toBeInTheDocument();
    // Every field of the record: Area, Level, Where taken, Provider, Credits, Final grade, the four
    // ticks (Completed, Counts for high school, College prep, Lab science), Description, Syllabus,
    // Materials and Notes.
    const controls = Array.from(drawer.querySelectorAll('input:not([type=file]), select, textarea'));
    expect(controls).toHaveLength(14);
    expect(within(drawer).getByLabelText('Provider')).toHaveValue('Hill Co-op');
    expect(within(drawer).getByRole('checkbox', { name: 'Lab science' })).toBeInTheDocument();
    for (const el of controls) {
      if (edits) expect(el).toBeEnabled();
      else expect(el).toBeDisabled();
    }
    if (edits) {
      expect(within(drawer).getByRole('button', { name: 'Save' })).toBeInTheDocument();
      expect(within(drawer).getByRole('button', { name: 'Delete line' })).toBeInTheDocument();
      expect(within(own).getByLabelText('Add a file (PDF, image or text)')).toBeInTheDocument();
      expect(within(own).getByRole('button', { name: 'Remove proofs.pdf' })).toBeInTheDocument();
      expect(within(drawer).getByLabelText('Syllabus')).toBeEnabled();
    } else {
      expect(within(drawer).queryByRole('button', { name: 'Save' })).toBeNull();
      expect(within(drawer).queryByRole('button', { name: 'Delete line' })).toBeNull();
      expect(within(own).queryByLabelText('Add a file (PDF, image or text)')).toBeNull();
      expect(within(own).queryByRole('button', { name: /Remove/ })).toBeNull();
      expect(within(drawer).getByLabelText('Syllabus')).toHaveValue('Proofs');
      expect(within(drawer).getByLabelText('Syllabus')).toBeDisabled();
      expect(within(drawer).getByLabelText('Credits')).toBeDisabled();
      expect(within(drawer).getByRole('checkbox', { name: 'Completed' })).toBeDisabled();
      expect(calls.some((c) => /^transcript\.(upsert|fill|delete)$/.test(c.command))).toBe(false);
      expect(await axeViolations(view.container)).toEqual([]);
    }
    view.unmount();
  }
});

test('the drawer lists course files under From the course', async () => {
  const calls = signedInGuardian({
    'transcript.list': {
      currentYear: '2026–27',
      entries: [
        e('m', '2026–27', 'Math 5', '', 0, {
          courseId: 'math5',
          completed: false,
          description: 'Fractions and decimals.',
        }),
      ],
      fileCounts: { m: 2 },
    },
    'attachment.list': (p: { ownerType: string; ownerId: string }) =>
      p.ownerType === 'course' && p.ownerId === 'math5'
        ? [{ id: 'cf', mime: 'application/pdf', bytes: 2048, originalName: 'math5-syllabus.pdf' }]
        : p.ownerType === 'transcript_entry' && p.ownerId === 'm'
          ? [{ id: 'lf', mime: 'application/pdf', bytes: 512, originalName: 'final-exam.pdf' }]
          : [],
  });
  const { container } = page();
  fireEvent.click(await screen.findByRole('button', { name: 'Math 5' }));
  const drawer = screen.getByRole('complementary', { name: 'Math 5' });
  expect(within(drawer).getByText('2026–27 · added from the gradebook')).toBeInTheDocument();
  expect(within(drawer).getByLabelText('Description')).toHaveValue('Fractions and decimals.');
  const fromCourse = await within(drawer).findByRole('group', { name: 'From the course' });
  expect(within(fromCourse).getByRole('link', { name: 'math5-syllabus.pdf' })).toHaveAttribute(
    'href',
    '/api/attachment/cf',
  );
  expect(within(fromCourse).queryByRole('button', { name: /Remove/ })).toBeNull();
  const own = within(drawer).getByRole('group', { name: 'Files' });
  expect(await within(own).findByRole('link', { name: 'final-exam.pdf' })).toBeInTheDocument();
  expect(within(own).queryByRole('link', { name: 'math5-syllabus.pdf' })).toBeNull();
  expect(within(fromCourse).queryByRole('link', { name: 'final-exam.pdf' })).toBeNull();
  expect(calls.filter((c) => c.command === 'attachment.list').map((c) => c.payload)).toEqual(
    expect.arrayContaining([
      { ownerType: 'transcript_entry', ownerId: 'm' },
      { ownerType: 'course', ownerId: 'math5' },
    ]),
  );
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.keyDown(document, { key: 'Escape' });
  expect(screen.queryByRole('complementary', { name: 'Math 5' })).toBeNull();
});

test('a past line shows no From the course; the drawer saves and deletes the line', async () => {
  const calls = signedInGuardian({
    'transcript.list': {
      currentYear: '2026–27',
      entries: [e('p', '2024–25', 'Geometry', 'B+', 1, { countsForHs: true, syllabus: 'Proofs' })],
    },
    'attachment.list': (p: { ownerType: string }) =>
      p.ownerType === 'course' ? [{ id: 'x', mime: 'application/pdf', bytes: 1, originalName: 'nope.pdf' }] : [],
    'transcript.upsert': (p: TranscriptEntry) => p,
    'transcript.delete': { ok: true },
  });
  page();
  fireEvent.click(await screen.findByRole('button', { name: 'Geometry' }));
  const drawer = screen.getByRole('complementary', { name: 'Geometry' });
  expect(within(drawer).getByText('2024–25 · past course, entered by you')).toBeInTheDocument();
  expect(within(drawer).queryByRole('group', { name: 'From the course' })).toBeNull();
  expect(calls.some((c) => c.command === 'attachment.list' && c.payload.ownerType === 'course')).toBe(false);
  fireEvent.change(within(drawer).getByLabelText('Level'), { target: { value: 'honors' } });
  fireEvent.change(within(drawer).getByLabelText('Materials and booklist'), { target: { value: 'Compass' } });
  fireEvent.click(within(drawer).getByRole('checkbox', { name: 'College prep' }));
  fireEvent.click(within(drawer).getByRole('button', { name: 'Save' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'transcript.upsert')?.payload).toMatchObject({
      id: 'p',
      level: 'honors',
      materials: 'Compass',
      collegePrep: true,
      syllabus: 'Proofs',
      countsForHs: true,
      credits: 1,
      finalGrade: 'B+',
    }),
  );
  fireEvent.click(within(drawer).getByRole('button', { name: 'Delete line' }));
  await waitFor(() => expect(calls).toContainEqual({ command: 'transcript.delete', payload: { id: 'p' } }));
  await waitFor(() => expect(screen.queryByRole('complementary', { name: 'Geometry' })).toBeNull());
});

test('course descriptions (AI): hidden when off; when on, it asks for this student and school year', async () => {
  for (const [why, features] of [
    ['off', []],
    ['on', [{ key: 'course_descriptions', label: 'Course descriptions' }]],
  ] as const) {
    const calls = signedInGuardian({
      'transcript.list': { currentYear: '2026–27', entries: [e('b', '2026–27', 'Prealgebra', '92%', 1)] },
      'ai.features': { features, inbox: true },
      'ai.run': { runId: 'run1' },
      'ai.run.poll': {
        seq: 1,
        done: true,
        result: { draftIds: ['d1'], summary: 'Course descriptions: Eli · 2026–27', status: 'pending' },
        error: null,
      },
    });
    const view = page();
    expect(await screen.findByRole('heading', { name: 'Eli’s transcript' })).toBeInTheDocument();
    await waitFor(() => expect(calls.some((c) => c.command === 'ai.features')).toBe(true));
    if (why === 'off') {
      expect(screen.queryByRole('button', { name: 'Course descriptions (AI)' })).toBeNull();
    } else {
      fireEvent.click(await screen.findByRole('button', { name: 'Course descriptions (AI)' }));
      await waitFor(() =>
        expect(calls).toContainEqual({
          command: 'ai.run',
          payload: { feature: 'course_descriptions', input: { studentId: 'eli', schoolYear: '2026–27' } },
        }),
      );
      expect(await screen.findByText(/Draft ready: Course descriptions: Eli · 2026–27/)).toBeInTheDocument();
      expect(calls.some((c) => c.command === 'transcript.upsert')).toBe(false);
      expect(await axeViolations(view.container)).toEqual([]);
    }
    view.unmount();
  }
});

test('shows credits by area and the GPA note', async () => {
  const calls = signedInGuardian({
    'transcript.list': {
      currentYear: '2026–27',
      entries: [e('a', '2025–26', 'Algebra I', '93', 1, { countsForHs: true, area: 'mathematics' })],
      creditsByArea: {
        areas: [
          { area: 'english', earned: 2, inProgress: 1, labEarned: null, labInProgress: null },
          { area: 'mathematics', earned: 2, inProgress: 0, labEarned: null, labInProgress: null },
          // The lab part differs from the area's totals, so each figure is shown from its own field.
          { area: 'science', earned: 3, inProgress: 1.5, labEarned: 1, labInProgress: 0.5 },
          { area: null, earned: 0.5, inProgress: 0, labEarned: null, labInProgress: null },
        ],
        totalEarned: 7.5,
        totalInProgress: 2.5,
        notHighSchool: 3,
      },
      meta: null,
    },
    'transcript.setMeta': (p: Record<string, string>) => p,
  });
  const { container } = page();
  const card = (await screen.findByRole('heading', { name: 'High-school credits by area' })).closest('section')!;
  const rows = within(card)
    .getAllByRole('listitem')
    .map((li) => li.textContent);
  // Areas in vocabulary order as the server sends them, No area last; facts only.
  expect(rows).toEqual([
    'English2 +1 in progress',
    'Math2',
    'Science3 +1.5 in progress · of which lab 1 +0.5 in progress',
    'No area0.5',
  ]);
  expect(within(card).getByText('Total: 7.5 earned')).toBeInTheDocument();
  expect(within(card).getByText('+ 2.5 in progress')).toBeInTheDocument();
  expect(within(card).getByText('3 lines aren’t marked as high school and aren’t counted.')).toBeInTheDocument();
  expect(card.querySelector('progress, meter, [role="progressbar"], [role="meter"]')).toBeNull();
  expect(within(card).queryByText(/target|required|short/i)).toBeNull();

  // No GPA entered: the fields are empty and Hearth fills in nothing from the final grades.
  const gpaCard = screen.getByRole('heading', { name: 'GPA and grading scale' }).closest('section')!;
  const gpa = within(gpaCard).getByLabelText('GPA');
  expect(gpa).toHaveValue('');
  expect(within(gpaCard).getByLabelText('Scale')).toHaveValue('');
  expect(within(gpaCard).getByLabelText('Grading scale')).toHaveValue('');
  expect(
    within(gpaCard).getByText('Hearth prints these exactly as you type them. It doesn’t calculate a GPA.'),
  ).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);

  // Typed text is sent exactly, untrimmed, when a field loses focus.
  fireEvent.change(gpa, { target: { value: ' 3.71 ' } });
  fireEvent.blur(gpa);
  fireEvent.change(within(gpaCard).getByLabelText('Scale'), { target: { value: 'unweighted, 4.0 scale' } });
  fireEvent.blur(within(gpaCard).getByLabelText('Scale'));
  await waitFor(() =>
    expect(calls.filter((c) => c.command === 'transcript.setMeta').at(-1)?.payload).toEqual({
      studentId: 'eli',
      gpa: ' 3.71 ',
      gpaScale: 'unweighted, 4.0 scale',
      gradingScale: '',
    }),
  );
  // An unchanged field saves nothing.
  const sent = calls.filter((c) => c.command === 'transcript.setMeta').length;
  fireEvent.blur(within(gpaCard).getByLabelText('Grading scale'));
  expect(calls.filter((c) => c.command === 'transcript.setMeta')).toHaveLength(sent);
});

test('a stored GPA shows as typed and is read-only for a co-teacher', async () => {
  const meta = { gpa: '3.71', gpaScale: 'unweighted, 4.0 scale', gradingScale: 'A 90–100 · B 80–89' };
  const calls = signedInGuardian({
    'auth.status': {
      setupNeeded: false,
      signedIn: true,
      me: { ...fixtures.me, role: 'coteacher', user: { ...fixtures.me.user, role: 'coteacher' } },
      studentTiles: [],
      householdName: 'Demo Homeschool',
    },
    'transcript.list': {
      currentYear: '2026–27',
      entries: [],
      creditsByArea: { areas: [], totalEarned: 0, totalInProgress: 0, notHighSchool: 0 },
      meta,
    },
  });
  page();
  const gpa = await screen.findByLabelText('GPA');
  expect(gpa).toHaveValue('3.71');
  expect(screen.getByLabelText('Scale')).toHaveValue('unweighted, 4.0 scale');
  expect(screen.getByLabelText('Grading scale')).toHaveValue('A 90–100 · B 80–89');
  expect(gpa).toHaveAttribute('readonly');
  expect(screen.getByText('Total: 0 earned')).toBeInTheDocument();
  expect(screen.queryByText(/aren’t marked as high school/)).toBeNull();
  fireEvent.change(gpa, { target: { value: '4.0' } });
  fireEvent.blur(gpa);
  expect(calls.some((c) => c.command === 'transcript.setMeta')).toBe(false);
});

const coteacherStatus = {
  setupNeeded: false,
  signedIn: true,
  me: { ...fixtures.me, role: 'coteacher', user: { ...fixtures.me.user, role: 'coteacher' } },
  studentTiles: [],
  householdName: 'Demo Homeschool',
};
const oneLine = {
  currentYear: '2026–27',
  entries: [e('a', '2025–26', 'Algebra I', 'A', 1, { countsForHs: true })],
  creditsByArea: { areas: [], totalEarned: 1, totalInProgress: 0, notHighSchool: 0 },
  meta: null,
};
const noTargets = { targets: [], links: [], results: [], searchUrl: 'https://duckduckgo.com/?q=' };
/** `college.gaps` for targets with no rows. */
const gapsFor = (targets: { id: string; name: string; checkedOn?: string }[]) => ({
  targets: targets.map((x) => ({
    targetId: x.id,
    name: x.name,
    checkedOn: x.checkedOn ?? '2026-11-30',
    stale: false,
    cells: [],
    notes: null,
    stillToGo: [],
  })),
});

test('the College targets tab shows for guardians only', async () => {
  // A co-teacher: the Record with no tab bar, even at ?tab=targets, and no college.* call.
  const co = signedInGuardian({ 'auth.status': coteacherStatus, 'transcript.list': oneLine });
  const view = page('/transcript/eli?tab=targets');
  expect(await screen.findByRole('button', { name: 'Algebra I' })).toBeInTheDocument();
  await waitFor(() => expect(co.some((c) => c.command === 'auth.status')).toBe(true));
  // Let the session settle so the role is known before asserting.
  await new Promise((r) => setTimeout(r, 50));
  expect(screen.queryByRole('tablist')).toBeNull();
  expect(screen.queryByRole('tab', { name: 'College targets' })).toBeNull();
  expect(screen.queryByRole('heading', { name: 'Find a college’s requirements' })).toBeNull();
  expect(co.filter((c) => c.command.startsWith('college.'))).toEqual([]);
  view.unmount();
  // A guardian: Record (selected by default) · College targets. The Record reads `college.list` for its
  // "Counts toward" chips (COLLEGE_PREP §4.5); the gap view (`college.gaps`) waits for the tab.
  const calls = signedInGuardian({ 'transcript.list': oneLine, 'college.list': noTargets });
  const { container } = page();
  const tablist = await screen.findByRole('tablist', { name: 'Record sections' });
  expect(
    within(tablist)
      .getAllByRole('tab')
      .map((x) => x.textContent),
  ).toEqual(['Record', 'College targets']);
  expect(within(tablist).getByRole('tab', { name: 'Record' })).toHaveAttribute('aria-selected', 'true');
  expect(await screen.findByRole('button', { name: 'Algebra I' })).toBeInTheDocument();
  await waitFor(() => expect(calls).toContainEqual({ command: 'college.list', payload: { studentId: 'eli' } }));
  expect(calls.filter((c) => c.command.startsWith('college.') && c.command !== 'college.list')).toEqual([]);
  fireEvent.click(within(tablist).getByRole('tab', { name: 'College targets' }));
  expect(await screen.findByRole('heading', { name: 'Find a college’s requirements' })).toBeInTheDocument();
  expect(screen.getByRole('tab', { name: 'College targets' })).toHaveAttribute('aria-selected', 'true');
  expect(screen.queryByRole('button', { name: 'Algebra I' })).toBeNull();
  expect(calls).toContainEqual({ command: 'college.list', payload: { studentId: 'eli' } });
  expect(await axeViolations(container)).toEqual([]);
  // Back to the Record.
  fireEvent.click(screen.getByRole('tab', { name: 'Record' }));
  expect(await screen.findByRole('button', { name: 'Algebra I' })).toBeInTheDocument();
  expect(screen.queryByRole('heading', { name: 'Find a college’s requirements' })).toBeNull();
});

test('?tab=targets opens the tab', async () => {
  const calls = signedInGuardian({ 'transcript.list': oneLine, 'college.list': noTargets });
  const { router } = page('/transcript/eli?tab=targets');
  expect(await screen.findByRole('heading', { name: 'Find a college’s requirements' })).toBeInTheDocument();
  expect(screen.getByRole('tab', { name: 'College targets' })).toHaveAttribute('aria-selected', 'true');
  expect(screen.getByRole('tab', { name: 'Record' })).toHaveAttribute('aria-selected', 'false');
  expect(screen.getByRole('heading', { level: 1, name: 'Eli’s transcript' })).toBeInTheDocument();
  expect(calls).toContainEqual({ command: 'college.list', payload: { studentId: 'eli' } });
  // Choosing Record drops the parameter; choosing College targets puts it back.
  fireEvent.click(screen.getByRole('tab', { name: 'Record' }));
  await waitFor(() => expect(router.state.location.search).toBe(''));
  fireEvent.click(screen.getByRole('tab', { name: 'College targets' }));
  await waitFor(() => expect(router.state.location.search).toBe('?tab=targets'));
});

test('with no target the tab shows the helper and Add a target only', async () => {
  signedInGuardian({ 'transcript.list': oneLine, 'college.list': noTargets });
  page('/transcript/eli?tab=targets');
  const panel = await screen.findByRole('tabpanel');
  const helper = await within(panel).findByRole('region', { name: 'Find a college’s requirements' });
  // The helper is open while there is no target.
  expect(within(helper).getByLabelText('College name')).toBeInTheDocument();
  expect(within(helper).getByRole('button', { name: 'Hide' })).toHaveAttribute('aria-expanded', 'true');
  // Besides the helper, only Add a target: no grid, no targets card, no record content.
  const outside = within(panel)
    .getAllByRole('button')
    .filter((b) => !helper.contains(b))
    .map((b) => b.textContent);
  expect(outside).toEqual(['Add a target']);
  expect(
    within(panel)
      .getAllByRole('heading')
      .map((h) => h.textContent),
  ).toEqual(['Find a college’s requirements']);
  expect(within(panel).queryByRole('table')).toBeNull();
  expect(within(panel).queryByRole('link')).toBeNull();
  // The record's header actions belong to the Record tab.
  expect(screen.queryByRole('button', { name: 'Build transcript PDF' })).toBeNull();
  expect(screen.queryByRole('button', { name: 'Export record' })).toBeNull();
});

test('once a target exists the helper starts collapsed and the targets grid has Add a target', async () => {
  const one = { id: 't1', name: 'Sample State University', checkedOn: '2026-11-30', sourceUrl: '', requirements: [] };
  const calls = signedInGuardian({
    'transcript.list': oneLine,
    'household.get': { timezone: 'America/Chicago' },
    'college.list': { ...noTargets, targets: [one] },
    'college.gaps': gapsFor([one]),
  });
  page('/transcript/eli?tab=targets');
  expect(await screen.findByRole('heading', { name: 'Eli’s targets' })).toBeInTheDocument();
  expect(await screen.findByRole('columnheader', { name: /^Sample State University/ })).toBeInTheDocument();
  expect(calls).toContainEqual({ command: 'college.gaps', payload: { studentId: 'eli' } });
  expect(screen.getByRole('button', { name: 'Show' })).toHaveAttribute('aria-expanded', 'false');
  expect(screen.queryByLabelText('College name')).toBeNull();
  expect(screen.getByRole('button', { name: 'Add a target' })).toBeInTheDocument();
});

test('Add a target and Edit open the target form in place of the card; Cancel goes back', async () => {
  const target = {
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
    requirements: [],
  };
  signedInGuardian({
    'transcript.list': oneLine,
    'household.get': { timezone: 'America/Chicago' },
    'college.list': { ...noTargets, targets: [target] },
    'college.gaps': gapsFor([target]),
  });
  page('/transcript/eli?tab=targets');
  expect(await screen.findByRole('heading', { name: 'Eli’s targets' })).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Add a target' }));
  const form = screen.getByRole('region', { name: 'Add a target' });
  expect(within(form).getByLabelText('College name *')).toHaveValue('');
  expect(screen.queryByRole('heading', { name: 'Eli’s targets' })).toBeNull();
  // The helper stays, collapsed.
  expect(screen.getByRole('button', { name: 'Show' })).toHaveAttribute('aria-expanded', 'false');
  fireEvent.click(within(form).getByRole('button', { name: 'Cancel' }));
  expect(await screen.findByRole('heading', { name: 'Eli’s targets' })).toBeInTheDocument();
  fireEvent.click(await screen.findByRole('button', { name: 'Edit Sample State University' }));
  const edit = screen.getByRole('region', { name: 'Edit target · Sample State University' });
  expect(within(edit).getByLabelText('College name *')).toHaveValue('Sample State University');
  expect(within(edit).getByLabelText('Source address *')).toHaveValue('https://admissions.example.edu');
});

/** A target of Eli's with an area, a lab, a course, a test and a total row (only the first three link). */
const towardTarget = {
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
    ['r-math', 'area', 'mathematics', false, ''],
    ['r-lab', 'area', 'science', true, ''],
    ['r-alg', 'course', null, false, 'Algebra II'],
    ['r-test', 'test', null, false, 'SAT or ACT'],
    ['r-total', 'total', null, false, ''],
  ].map(([id, kind, area, lab, label], position) => ({
    id,
    targetId: 't1',
    kind,
    area,
    lab,
    label,
    requiredUnits: kind === 'area' || kind === 'total' ? 2 : null,
    recommendedUnits: null,
    policy: kind === 'course' || kind === 'test' ? 'required' : null,
    ready: false,
    note: '',
    sourceUrl: null,
    checkedOn: null,
    position,
  })),
};

test('the drawer links a line', async () => {
  const calls = signedInGuardian({
    'transcript.list': {
      currentYear: '2026–27',
      entries: [
        e('alg', '2026–27', 'Algebra II', '', 1, { courseId: 'c-alg', countsForHs: true, completed: false }),
        e('chem', '2025–26', 'Chemistry', 'B+', 1, { countsForHs: true, area: 'science', isLab: true }),
      ],
      creditsByArea: { areas: [], totalEarned: 1, totalInProgress: 1, notHighSchool: 0 },
      meta: null,
    },
    'college.list': {
      ...noTargets,
      targets: [towardTarget],
      links: [
        { id: 'l1', requirementId: 'r-alg', courseId: 'c-alg', transcriptEntryId: null, externalResultId: null },
        { id: 'l2', requirementId: 'r-lab', courseId: null, transcriptEntryId: 'chem', externalResultId: null },
      ],
    },
    'attachment.list': [],
    'college.link': { id: 'l3', requirementId: 'r-math', transcriptEntryId: 'alg' },
    'college.unlink': { ok: true, removed: 1 },
  });
  const { container } = page();
  // The record lines carry their chips: through the course for Algebra II, the line's own for Chemistry.
  const algRow = (await screen.findByRole('button', { name: 'Algebra II' })).closest('tr') as HTMLElement;
  expect(await within(algRow).findByText('Counts toward: Sample State University · Algebra II')).toHaveClass(
    'counts-toward-chip',
  );
  const chemRow = screen.getByRole('button', { name: 'Chemistry' }).closest('tr') as HTMLElement;
  expect(within(chemRow).getByText('Counts toward: Sample State University · Lab science')).toBeInTheDocument();
  // The Algebra II drawer: the course's link is a fixed chip; the select offers the area and course rows.
  fireEvent.click(screen.getByRole('button', { name: 'Algebra II' }));
  const drawer = screen.getByRole('complementary', { name: 'Algebra II' });
  expect(within(drawer).getByText('Sample State University · Algebra II · through the course')).toBeInTheDocument();
  const select = within(drawer).getByLabelText('Counts toward');
  expect(
    within(select)
      .getAllByRole('option')
      .map((o) => o.textContent),
  ).toEqual([
    'Add a requirement…',
    'Sample State University · Math',
    'Sample State University · Lab science',
    'Sample State University · Algebra II',
  ]);
  fireEvent.change(select, { target: { value: 'r-math' } });
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'college.link',
      payload: { requirementId: 'r-math', transcriptEntryId: 'alg' },
    }),
  );
  expect(await axeViolations(container)).toEqual([]);
  // Chemistry's own link is a chosen row: × unlinks the line.
  fireEvent.click(screen.getByRole('button', { name: 'Chemistry' }));
  const chem = screen.getByRole('complementary', { name: 'Chemistry' });
  expect(within(chem).queryByText(/through the course/)).toBeNull();
  fireEvent.click(within(chem).getByRole('button', { name: 'Remove Sample State University · Lab science' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'college.unlink',
      payload: { requirementId: 'r-lab', transcriptEntryId: 'chem' },
    }),
  );
});

test('with no target the drawer has no Counts toward', async () => {
  signedInGuardian({
    'transcript.list': oneLine,
    'college.list': noTargets,
    'attachment.list': [],
  });
  page();
  fireEvent.click(await screen.findByRole('button', { name: 'Algebra I' }));
  const drawer = screen.getByRole('complementary', { name: 'Algebra I' });
  expect(within(drawer).getByRole('button', { name: 'Save' })).toBeInTheDocument();
  expect(within(drawer).queryByLabelText('Counts toward')).toBeNull();
  expect(screen.queryByText(/Counts toward/)).toBeNull();
});
