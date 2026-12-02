import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { mockApi, renderAt } from '../../test/render';
import { TargetForm, type TargetRecord } from './TargetForm';

afterEach(() => vi.restoreAllMocks());

const NEED_SOURCE = 'Add where you found this and when you checked it.';
const URL = 'https://admissions.example.edu/homeschool';

function setup(target?: TargetRecord) {
  const onDone = vi.fn();
  const calls = mockApi({
    'household.get': { timezone: 'America/Chicago' },
    'college.save': (p: { target: unknown }) => ({ ...(p.target as object), id: 't1', requirements: [] }),
    'college.delete': { ok: true },
  });
  const view = renderAt(<TargetForm studentId="eli" target={target} onDone={onDone} />);
  return { onDone, calls, ...view };
}

const type = (label: string, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });
const saves = (calls: { command: string; payload: unknown }[]) => calls.filter((c) => c.command === 'college.save');
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const lastSave = (calls: { command: string; payload: unknown }[]): any => saves(calls).at(-1)!.payload;

function fillTarget() {
  type('College name *', 'Sample State University');
  type('Source address *', URL);
  type('Date checked *', '2026-11-30');
}

const C5 = [
  'English',
  'Math',
  'Science',
  'Lab science (of the science units)',
  'Social studies & history',
  'World language',
  'Computer science',
  'Arts',
  'PE & health',
  'Electives',
  'Other',
  'Total academic units',
];

const req = (over: Partial<TargetRecord['requirements'][number]>): TargetRecord['requirements'][number] => ({
  id: 'r',
  targetId: 't1',
  kind: 'area',
  area: null,
  lab: false,
  label: '',
  requiredUnits: null,
  recommendedUnits: null,
  policy: null,
  ready: false,
  note: '',
  sourceUrl: null,
  checkedOn: null,
  position: 0,
  ...over,
});

const stored: TargetRecord = {
  id: 't1',
  studentId: 'eli',
  name: 'Sample State University',
  entryTerm: 'Fall 2028',
  sourceUrl: URL,
  checkedOn: '2026-11-30',
  cdsYear: '2025–26',
  notes: 'Two short essays.',
  position: 0,
  updatedAt: '2026-11-30T12:00:00Z',
  requirements: [
    req({ id: 'r-eng', area: 'english', requiredUnits: 4 }),
    req({ id: 'r-math', area: 'mathematics', requiredUnits: 3, recommendedUnits: 4, position: 1 }),
    req({ id: 'r-alg', kind: 'course', label: 'Algebra II', policy: 'required', position: 2 }),
    req({
      id: 'r-sat',
      kind: 'test',
      label: 'SAT or ACT',
      policy: 'required',
      note: 'sent from the testing agency',
      sourceUrl: 'https://admissions.example.edu/tests',
      checkedOn: '2026-10-01',
      position: 3,
    }),
    req({ id: 'r-tr', kind: 'document', label: 'Transcript', ready: true, position: 4 }),
  ],
};

test('C5 rows in order, lab under Science, total last', async () => {
  const { container } = setup();
  const table = screen.getByRole('table');
  const heads = within(table)
    .getAllByRole('rowheader')
    .map((h) => h.textContent);
  expect(heads).toEqual(C5);
  // The lab row is indented under Science; no other row is.
  const lab = within(table).getByRole('rowheader', { name: 'Lab science (of the science units)' });
  expect(lab).toHaveClass('units-sub');
  expect(container.querySelectorAll('th.units-sub')).toHaveLength(1);
  // Every row has a Required and a Recommended input, starting empty (Hearth fills in nothing).
  for (const row of C5) {
    expect(screen.getByLabelText(`${row} required`)).toHaveValue('');
    expect(screen.getByLabelText(`${row} recommended`)).toHaveValue('');
  }
  expect(
    within(table)
      .getAllByRole('columnheader')
      .map((h) => h.textContent),
  ).toEqual(['Area', 'Required', 'Recommended', 'Source']);
  expect(
    screen.getByText(/If the college lists Social studies and History separately, add them together\./),
  ).toBeInTheDocument();
  // No requirement rows, courses, tests or documents start filled in.
  expect(screen.queryByLabelText('Course 1 name')).toBeNull();
  expect(screen.queryByLabelText('Test 1 name')).toBeNull();
  expect(screen.queryByLabelText('Document 1 name')).toBeNull();
  expect(await axeViolations(container)).toEqual([]);
});

test('save sends required and recommended units and leaves out empty rows', async () => {
  const { calls, onDone } = setup();
  fillTarget();
  type('Program or entry term', 'Fall 2028');
  type('Common Data Set year', '2025–26');
  type('English required', '4');
  type('Math required', '3');
  type('Math recommended', '4');
  type('Lab science (of the science units) required', '2');
  type('Arts recommended', '0.5');
  type('Total academic units required', '7.5');
  // A row typed into and emptied again is still empty.
  type('Science required', '2');
  type('Science required', '');
  fireEvent.click(screen.getByRole('button', { name: 'Add a course' }));
  type('Course 1 name', 'Algebra II');
  // A list row left without a name is not sent either.
  fireEvent.click(screen.getByRole('button', { name: 'Add a test' }));
  fireEvent.click(screen.getByRole('button', { name: 'Save target' }));
  await waitFor(() => expect(onDone).toHaveBeenCalled());
  const p = lastSave(calls);
  expect(p.target).toEqual({
    studentId: 'eli',
    name: 'Sample State University',
    entryTerm: 'Fall 2028',
    sourceUrl: URL,
    checkedOn: '2026-11-30',
    cdsYear: '2025–26',
    notes: '',
  });
  expect(p.requirements).toEqual([
    { kind: 'area', area: 'english', lab: false, requiredUnits: 4, recommendedUnits: null },
    { kind: 'area', area: 'mathematics', lab: false, requiredUnits: 3, recommendedUnits: 4 },
    { kind: 'area', area: 'science', lab: true, requiredUnits: 2, recommendedUnits: null },
    { kind: 'area', area: 'arts', lab: false, requiredUnits: null, recommendedUnits: 0.5 },
    { kind: 'total', requiredUnits: 7.5, recommendedUnits: null },
    { kind: 'course', label: 'Algebra II', policy: 'required', note: '' },
  ]);
});

test('editing keeps row ids, and a row emptied is left out', async () => {
  const { calls, onDone } = setup(stored);
  expect(screen.getByRole('heading', { name: 'Edit target · Sample State University' })).toBeInTheDocument();
  expect(screen.getByLabelText('English required')).toHaveValue('4');
  expect(screen.getByLabelText('Math recommended')).toHaveValue('4');
  expect(screen.getByLabelText('Course 1 name')).toHaveValue('Algebra II');
  expect(screen.getByLabelText('Test 1 note')).toHaveValue('sent from the testing agency');
  expect(screen.getByLabelText('Document 1 ready')).toBeChecked();
  type('English required', '');
  type('Test 1 policy', 'optional');
  fireEvent.click(screen.getByRole('button', { name: 'Save target' }));
  await waitFor(() => expect(onDone).toHaveBeenCalled());
  const p = lastSave(calls);
  expect(p.target.id).toBe('t1');
  expect(p.requirements).toEqual([
    { id: 'r-math', kind: 'area', area: 'mathematics', lab: false, requiredUnits: 3, recommendedUnits: 4 },
    { id: 'r-alg', kind: 'course', label: 'Algebra II', policy: 'required', note: '' },
    {
      id: 'r-sat',
      kind: 'test',
      label: 'SAT or ACT',
      policy: 'optional',
      note: 'sent from the testing agency',
      sourceUrl: 'https://admissions.example.edu/tests',
      checkedOn: '2026-10-01',
    },
    { id: 'r-tr', kind: 'document', label: 'Transcript', ready: true },
  ]);
  // Delete target sends the target's id.
  fireEvent.click(screen.getByRole('button', { name: 'Delete target' }));
  await waitFor(() => expect(calls).toContainEqual({ command: 'college.delete', payload: { id: 't1' } }));
});

test('refuses without a source address or date checked', async () => {
  const { calls, onDone } = setup();
  type('College name *', 'Sample State University');
  type('English required', '4');
  // No source address (the date checked defaults to today).
  expect((screen.getByLabelText('Date checked *') as HTMLInputElement).value).toMatch(/^\d{4}-\d{2}-\d{2}$/);
  fireEvent.click(screen.getByRole('button', { name: 'Save target' }));
  expect(await screen.findByRole('alert')).toHaveTextContent(NEED_SOURCE);
  // A source address but no date checked.
  type('Source address *', URL);
  type('Date checked *', '');
  fireEvent.click(screen.getByRole('button', { name: 'Save target' }));
  expect(await screen.findByRole('alert')).toHaveTextContent(NEED_SOURCE);
  // Spaces are not an address.
  type('Source address *', '   ');
  type('Date checked *', '2026-11-30');
  fireEvent.click(screen.getByRole('button', { name: 'Save target' }));
  expect(await screen.findByRole('alert')).toHaveTextContent(NEED_SOURCE);
  expect(saves(calls)).toEqual([]);
  expect(onDone).not.toHaveBeenCalled();
  // With both, it saves.
  type('Source address *', URL);
  fireEvent.click(screen.getByRole('button', { name: 'Save target' }));
  await waitFor(() => expect(saves(calls)).toHaveLength(1));
  expect(onDone).toHaveBeenCalled();
});

test("a row's source defaults to the target's", async () => {
  const { calls, onDone } = setup();
  fillTarget();
  type('English required', '4');
  type('Math required', '3');
  fireEvent.click(screen.getByRole('button', { name: 'Add a course' }));
  type('Course 1 name', 'Algebra II');
  // Each row starts as "Same source".
  expect(screen.getByRole('button', { name: 'Same source: English' })).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Same source: Course 1' })).toBeInTheDocument();
  expect(screen.queryByLabelText('English source address')).toBeNull();
  // Opening a row's source shows the target's address and date to start from.
  fireEvent.click(screen.getByRole('button', { name: 'Same source: English' }));
  expect(screen.getByLabelText('English source address')).toHaveValue(URL);
  expect(screen.getByLabelText('English date checked')).toHaveValue('2026-11-30');
  // The course gets its own source.
  fireEvent.click(screen.getByRole('button', { name: 'Same source: Course 1' }));
  type('Course 1 source address', 'https://admissions.example.edu/courses');
  type('Course 1 date checked', '2026-11-02');
  fireEvent.click(screen.getByRole('button', { name: 'Save target' }));
  await waitFor(() => expect(onDone).toHaveBeenCalled());
  const rows = lastSave(calls).requirements;
  // English was opened but left as the target's, Math never opened: neither carries a source.
  expect(rows[0]).toEqual({ kind: 'area', area: 'english', lab: false, requiredUnits: 4, recommendedUnits: null });
  expect(rows[1]).not.toHaveProperty('sourceUrl');
  expect(rows[1]).not.toHaveProperty('checkedOn');
  expect(rows[2]).toEqual({
    kind: 'course',
    label: 'Algebra II',
    policy: 'required',
    note: '',
    sourceUrl: 'https://admissions.example.edu/courses',
    checkedOn: '2026-11-02',
  });
});

test("a stored row's own source shows open; going back to the target's sends none", async () => {
  const { calls, onDone } = setup(stored);
  expect(screen.getByLabelText('Test 1 source address')).toHaveValue('https://admissions.example.edu/tests');
  expect(screen.getByRole('button', { name: 'Same source: Course 1' })).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Use the target’s source' }));
  expect(screen.queryByLabelText('Test 1 source address')).toBeNull();
  fireEvent.click(screen.getByRole('button', { name: 'Save target' }));
  await waitFor(() => expect(onDone).toHaveBeenCalled());
  const test = lastSave(calls).requirements.find((r: { kind: string }) => r.kind === 'test');
  expect(test).not.toHaveProperty('sourceUrl');
  expect(test).not.toHaveProperty('checkedOn');
});

const AREA_RANGE = 'Units are between 0 and 8, in steps of 0.5.';
const TOTAL_RANGE = 'Units are between 0 and 40, in steps of 0.5.';

test('units above 8 are refused inline', async () => {
  const { calls } = setup();
  fillTarget();
  const english = screen.getByLabelText('English required');
  type('English required', '9');
  expect(english).toHaveAttribute('aria-invalid', 'true');
  const cell = english.closest('td')!;
  expect(within(cell).getByText(AREA_RANGE)).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Save target' }));
  // Nothing is sent while a row holds more than 8.
  await new Promise((r) => setTimeout(r, 0));
  expect(saves(calls)).toEqual([]);
  for (const bad of ['8.5', '-1', 'four', '16']) {
    type('English required', bad);
    expect(english).toHaveAttribute('aria-invalid', 'true');
    expect(within(cell).getByText(AREA_RANGE)).toBeInTheDocument();
  }
  // The Lab science row is an area row: 8 at most.
  const lab = screen.getByLabelText('Lab science (of the science units) required');
  type('Lab science (of the science units) required', '8.5');
  expect(lab).toHaveAttribute('aria-invalid', 'true');
  expect(within(lab.closest('td')!).getByText(AREA_RANGE)).toBeInTheDocument();
  type('Lab science (of the science units) required', '');
  // The Recommended column of an area row is held to 8 as well.
  const englishRec = screen.getByLabelText('English recommended');
  type('English recommended', '8.5');
  expect(englishRec).toHaveAttribute('aria-invalid', 'true');
  expect(within(englishRec.closest('td')!).getByText(AREA_RANGE)).toBeInTheDocument();
  type('English recommended', '');
  type('English required', '8');
  expect(english).not.toHaveAttribute('aria-invalid');
  expect(within(cell).queryByText(AREA_RANGE)).toBeNull();
  fireEvent.click(screen.getByRole('button', { name: 'Save target' }));
  await waitFor(() => expect(saves(calls)).toHaveLength(1));
  expect(lastSave(calls).requirements).toEqual([
    { kind: 'area', area: 'english', lab: false, requiredUnits: 8, recommendedUnits: null },
  ]);
});

test('the total row takes 0 to 40 and says so', async () => {
  const { calls } = setup();
  fillTarget();
  const label = 'Total academic units required';
  const total = screen.getByLabelText(label);
  const cell = total.closest('td')!;
  type(label, '40.5');
  expect(total).toHaveAttribute('aria-invalid', 'true');
  expect(within(cell).getByText(TOTAL_RANGE)).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Save target' }));
  await new Promise((r) => setTimeout(r, 0));
  expect(saves(calls)).toEqual([]);
  for (const ok of ['16', '40']) {
    type(label, ok);
    expect(total).not.toHaveAttribute('aria-invalid');
    expect(within(cell).queryByText(TOTAL_RANGE)).toBeNull();
  }
  // The Recommended column of the total row takes 0 to 40 too.
  const recLabel = 'Total academic units recommended';
  const rec = screen.getByLabelText(recLabel);
  const recCell = rec.closest('td')!;
  type(recLabel, '40.5');
  expect(rec).toHaveAttribute('aria-invalid', 'true');
  expect(within(recCell).getByText(TOTAL_RANGE)).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Save target' }));
  await new Promise((r) => setTimeout(r, 0));
  expect(saves(calls)).toEqual([]);
  type(recLabel, '23.5');
  expect(rec).not.toHaveAttribute('aria-invalid');
  expect(within(recCell).queryByText(TOTAL_RANGE)).toBeNull();
  fireEvent.click(screen.getByRole('button', { name: 'Save target' }));
  await waitFor(() => expect(saves(calls)).toHaveLength(1));
  expect(lastSave(calls).requirements).toEqual([{ kind: 'total', requiredUnits: 40, recommendedUnits: 23.5 }]);
});

test('units are plain decimals in steps of 0.5', async () => {
  const { calls } = setup();
  fillTarget();
  const english = screen.getByLabelText('English required');
  // Not a half step, or not plain decimal digits: hex, exponent, signs, infinity.
  for (const bad of ['2.3', '0.1', '3.75', '0x8', '1e0', '5e-1', '+4', '-0', 'Infinity', '4.5.0', '4,5', '4 5']) {
    type('English required', bad);
    expect(english, bad).toHaveAttribute('aria-invalid', 'true');
    fireEvent.click(screen.getByRole('button', { name: 'Save target' }));
    await new Promise((r) => setTimeout(r, 0));
    expect(saves(calls), bad).toEqual([]);
  }
  for (const ok of ['0', '0.5', '.5', '3.0', '4.50', ' 2.5 ', '8']) {
    type('English required', ok);
    expect(english, ok).not.toHaveAttribute('aria-invalid');
  }
  // Spaces alone are an empty row, which is not saved.
  type('English required', '   ');
  expect(english).not.toHaveAttribute('aria-invalid');
  type('Math required', '2.5');
  type('Math recommended', '3.0');
  fireEvent.click(screen.getByRole('button', { name: 'Save target' }));
  await waitFor(() => expect(saves(calls)).toHaveLength(1));
  expect(lastSave(calls).requirements).toEqual([
    { kind: 'area', area: 'mathematics', lab: false, requiredUnits: 2.5, recommendedUnits: 3 },
  ]);
});

test('name shortcuts only fill in a row’s name', async () => {
  const { calls, onDone } = setup();
  fillTarget();
  const label = screen.getByText('Name shortcuts (they only fill in a row’s name)');
  const group = screen.getByRole('group', { name: 'Name shortcuts (they only fill in a row’s name)' });
  // The chips sit under the label, in the Documents asked for list.
  expect(label.compareDocumentPosition(within(group).getByRole('button', { name: 'Diploma' }))).toBe(
    Node.DOCUMENT_POSITION_FOLLOWING,
  );
  const docs = screen.getByRole('heading', { name: 'Documents asked for' }).parentElement!;
  expect(docs).toContainElement(group);
  expect(
    within(group)
      .getAllByRole('button')
      .map((b) => b.textContent),
  ).toEqual([
    '+ Transcript',
    '+ Course descriptions',
    '+ School profile',
    '+ Counselor letter',
    '+ Portfolio',
    '+ Reading list',
    '+ Transcripts from outside courses',
    '+ Diploma',
  ]);
  const before = calls.length;
  fireEvent.click(within(group).getByRole('button', { name: 'Diploma' }));
  // A new document row with that name and Ready unticked; nothing else changes, nothing is sent.
  expect(screen.getByLabelText('Document 1 name')).toHaveValue('Diploma');
  expect(screen.getByLabelText('Document 1 ready')).not.toBeChecked();
  expect(screen.queryByLabelText('Document 2 name')).toBeNull();
  expect(screen.queryByLabelText('Course 1 name')).toBeNull();
  expect(screen.queryByLabelText('Test 1 name')).toBeNull();
  for (const row of C5) expect(screen.getByLabelText(`${row} required`)).toHaveValue('');
  expect(screen.getByLabelText('Notes')).toHaveValue('');
  expect(calls.length).toBe(before);
  // The chip used is gone; the rest stay.
  expect(within(group).queryByRole('button', { name: 'Diploma' })).toBeNull();
  expect(within(group).getAllByRole('button')).toHaveLength(7);
  // The name is the guardian's to change.
  type('Document 1 name', 'Diploma (home school)');
  fireEvent.click(screen.getByRole('button', { name: 'Save target' }));
  await waitFor(() => expect(onDone).toHaveBeenCalled());
  expect(lastSave(calls).requirements).toEqual([{ kind: 'document', label: 'Diploma (home school)', ready: false }]);
});
