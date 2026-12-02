import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { mockApi, renderAt } from '../../test/render';
import { todayIn } from '../../lib/time';
import type { Requirement, TargetRecord } from './TargetForm';
import { TargetGrid, type CollegeListing, type GapCell, type GapState, type TargetGaps } from './TargetGrid';

afterEach(() => vi.restoreAllMocks());

const TZ = 'America/Chicago';
const URL = 'https://admissions.example.edu/homeschool';

// The palette of COLLEGE_PREP §4.4, as the browser reports inline colours.
const rgb = (hex: string) => {
  const n = parseInt(hex.slice(1), 16);
  return `rgb(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255})`;
};
const GREEN = [rgb('#DDF0E4'), rgb('#1C5432')];
const BLUE = [rgb('#E3EAFB'), rgb('#1B3A94')];
const AMBER = [rgb('#FCEBD2'), rgb('#7A4106')];
const GREY = [rgb('#F1F2F5'), rgb('#3C4556')];

const req = (over: Partial<Requirement>): Requirement => ({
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

const target = (over: Partial<TargetRecord> = {}): TargetRecord => ({
  id: 't1',
  studentId: 'rowan',
  name: 'Sample State University',
  entryTerm: 'Fall 2028',
  sourceUrl: URL,
  checkedOn: '2026-11-30',
  cdsYear: '2025–26',
  notes: '',
  position: 0,
  updatedAt: '2026-11-30T12:00:00Z',
  requirements: [],
  ...over,
});

const cell = (over: Partial<GapCell>): GapCell => ({
  requirementId: 'r',
  kind: 'area',
  label: 'English',
  required: true,
  state: 'met',
  text: 'Met · 4 of 4',
  recommended: null,
  ...over,
  evidence: {
    sourceUrl: URL,
    checkedOn: '2026-11-30',
    counted: [],
    notCounted: [],
    results: [],
    sentence: 'Met.',
    ...over.evidence,
  },
});

const gapsOf = (tg: TargetRecord, cells: GapCell[], over: Partial<TargetGaps> = {}): TargetGaps => ({
  targetId: tg.id,
  name: tg.name,
  checkedOn: tg.checkedOn,
  cells,
  notes: null,
  stillToGo: [],
  ...over,
});

function setup(
  targets: TargetRecord[],
  gaps: TargetGaps[],
  more: {
    results?: CollegeListing['results'];
    links?: CollegeListing['links'];
    entries?: { id: string; collegePrep: boolean; courseId?: string | null }[];
  } = {},
) {
  const listing: CollegeListing = {
    targets,
    links: more.links ?? [],
    results: more.results ?? [],
    searchUrl: 'https://duckduckgo.com/?q=',
  };
  const calls = mockApi({
    'household.get': { timezone: TZ },
    'college.gaps': { targets: gaps },
    'transcript.list': { entries: more.entries ?? [] },
    'college.link': (p: object) => ({ id: 'l1', ...p }),
    'college.unlink': { ok: true, removed: 1 },
  });
  const onEdit = vi.fn();
  const view = renderAt(
    <TargetGrid studentId="rowan" name="Rowan" listing={listing} add={<button>Add a target</button>} onEdit={onEdit} />,
  );
  return { calls, onEdit, ...view };
}

/** The cell button of `row` (row header text) in the only target column. */
async function cellOf(row: string) {
  const header = await screen.findByRole('rowheader', { name: row });
  return within(header.closest('tr')!).getByRole('button');
}

const colours = (b: HTMLElement) => [b.style.backgroundColor, b.style.color];

// One case per state of the palette table (COLLEGE_PREP §4.4, UI_SPEC_ADDENDUM_2 §4).
const PALETTE_CASES: [string, GapState, boolean, GapCell['kind'], string, string[]][] = [
  ['met', 'met', true, 'area', 'Met · 4 of 4', GREEN],
  ['recorded', 'recorded', true, 'test', 'Recorded · SAT Oct 4, 2026', GREEN],
  ['ready', 'ready', false, 'document', 'Ready', GREEN],
  ['in_progress', 'in_progress', true, 'area', '3 of 3 with 1 in progress', BLUE],
  ['short', 'short', true, 'area', 'Short 1 · 2 + 1 in progress of 4', AMBER],
  ['required not_linked', 'not_linked', true, 'course', 'Not linked yet', AMBER],
  ['required none_recorded', 'none_recorded', true, 'test', 'Required · none recorded', AMBER],
  ['recommended', 'recommended', false, 'area', 'Recommended · 3 of 4', GREY],
  ['recommended not_linked', 'not_linked', false, 'course', 'Recommended · not linked', GREY],
  ['policy', 'policy', false, 'test', 'Optional', GREY],
  ['not_yet', 'not_yet', false, 'document', 'Not yet', GREY],
  ['check_by_hand', 'check_by_hand', false, 'total', 'Check by hand · 11.5 earned + 3 in progress', GREY],
];

test.each(PALETTE_CASES)('each state has its palette: %s', async (_name, state, required, kind, text, palette) => {
  const tg = target();
  const label = kind === 'total' ? 'Total academic units' : 'Row';
  setup([tg], [gapsOf(tg, [cell({ requirementId: 'r1', kind, label, required, state, text })])]);
  const b = await cellOf(label);
  expect(b).toHaveTextContent(text);
  expect(colours(b)).toEqual(palette);
});

test('recommended is never amber', async () => {
  const tg = target();
  const states: GapState[] = [
    'met',
    'in_progress',
    'short',
    'recommended',
    'not_linked',
    'recorded',
    'none_recorded',
    'policy',
    'ready',
    'not_yet',
    'check_by_hand',
  ];
  // Every state of a row the guardian did not enter as required, and a recommended cell even if
  // flagged required: none is amber.
  const cells = [
    ...states.map((state, i) =>
      cell({ requirementId: `r${i}`, kind: 'course', label: `Row ${i}`, required: false, state, text: `cell ${i}` }),
    ),
    cell({ requirementId: 'rr', kind: 'area', label: 'Arts', required: true, state: 'recommended', text: 'rec' }),
  ];
  const { container } = setup([tg], [gapsOf(tg, cells)]);
  const buttons = await waitFor(() => {
    const b = container.querySelectorAll<HTMLElement>('.gap-cell');
    expect(b.length).toBe(cells.length);
    return [...b];
  });
  for (const b of buttons) {
    expect(colours(b), b.textContent ?? '').not.toEqual(AMBER);
    expect(b.style.backgroundColor).not.toBe(AMBER[0]);
  }
  expect(colours(buttons.at(-1)!)).toEqual(GREY);
  // No red anywhere.
  for (const el of container.querySelectorAll<HTMLElement>('*')) {
    expect(el.getAttribute('style') ?? '').not.toMatch(/#a3261a|#fde7e4|rgb\(163, 38, 26\)|\bred\b/i);
  }
});

test('evidence shows the source link, date checked, counted and not-counted lines', async () => {
  const tg = target({
    requirements: [req({ id: 'r-eng', area: 'english', requiredUnits: 4 })],
  });
  const english = cell({
    requirementId: 'r-eng',
    kind: 'area',
    label: 'English',
    required: true,
    state: 'short',
    text: 'Short 1 · 2 + 1 in progress of 4',
    evidence: {
      sourceUrl: 'https://admissions.example.edu/english',
      checkedOn: '2026-10-02',
      counted: [
        { lineId: 'l9', title: 'English 9', schoolYear: '2024–25', credits: 1, completed: true, via: 'matched' },
        { lineId: 'l10', title: 'English 10', schoolYear: '2025–26', credits: 1, completed: true, via: 'line' },
        { lineId: 'l11', title: 'English 11', schoolYear: '2026–27', credits: 1, completed: false, via: 'course' },
      ],
      notCounted: [
        {
          lineId: 'l8',
          courseId: null,
          title: 'Language Arts 8',
          schoolYear: '2023–24',
          reason: 'not marked as high school',
        },
        {
          lineId: null,
          courseId: 'c-lit',
          title: 'World Literature',
          schoolYear: null,
          reason: 'Linked course, no transcript line yet',
        },
      ],
      results: [],
      sentence: '2 earned + 1 in progress = 3 of 4 required. Short 1.',
    },
  });
  const { container } = setup([tg], [gapsOf(tg, [english])], {
    entries: [
      { id: 'l10', collegePrep: true },
      { id: 'l9', collegePrep: false },
    ],
  });
  const b = await cellOf('English');
  expect(screen.queryByRole('complementary')).toBeNull();
  fireEvent.click(b);
  expect(b).toHaveAttribute('aria-expanded', 'true');
  const drawer = screen.getByRole('complementary', { name: 'English' });
  expect(drawer).toHaveTextContent('Sample State University');
  expect(drawer).toHaveTextContent('Required 4 units (years). Recommended: not listed.');
  // The row's own source, as a plain external link, and its date checked.
  const link = within(drawer).getByRole('link', { name: 'admissions.example.edu/english' });
  expect(link).toHaveAttribute('href', 'https://admissions.example.edu/english');
  expect(link).toHaveAttribute('target', '_blank');
  expect(link).toHaveAttribute('rel', 'noreferrer');
  expect(drawer).toHaveTextContent('checked Oct 2, 2026');
  // Counted: title, year, credits, how it is linked, Completed / In progress.
  const items = within(drawer)
    .getAllByRole('listitem')
    .map((li) => li.textContent);
  expect(items).toEqual([
    'English 9 · 2024–25 · 1 creditCompleted',
    'English 10 · 2025–26 · 1 credit · linked by you College prepCompleted',
    'English 11 · 2026–27 · 1 credit · linked by you, through the courseIn progress',
    'Language Arts 8 · 2023–24: not marked as high school',
    'World Literature: Linked course, no transcript line yet',
  ]);
  expect(within(drawer).getByRole('heading', { name: 'Counted' })).toBeInTheDocument();
  expect(within(drawer).getByRole('heading', { name: 'Not counted' })).toBeInTheDocument();
  expect(drawer).toHaveTextContent('2 earned + 1 in progress = 3 of 4 required. Short 1.');
  // An area cell has no Link a result.
  expect(within(drawer).queryByLabelText('Link a result')).toBeNull();
  expect(await axeViolations(container)).toEqual([]);
  // Esc closes it.
  fireEvent.keyDown(document, { key: 'Escape' });
  expect(screen.queryByRole('complementary')).toBeNull();
  expect(b).toHaveAttribute('aria-expanded', 'false');
});

/** `date` (YYYY-MM-DD) moved back `n` months, the day clamped to the month's last. */
function monthsBefore(date: string, n: number) {
  const [y, m, d] = date.split('-').map(Number);
  const first = new Date(Date.UTC(y, m - 1 - n, 1));
  const last = new Date(Date.UTC(first.getUTCFullYear(), first.getUTCMonth() + 1, 0)).getUTCDate();
  first.setUTCDate(Math.min(d, last));
  return first.toISOString().slice(0, 10);
}

test('stale note at 13 months, not at 11', async () => {
  const today = todayIn(TZ);
  const old = target({ id: 'old', name: 'Example College', checkedOn: monthsBefore(today, 13) });
  const recent = target({ id: 'new', name: 'Sample State University', checkedOn: monthsBefore(today, 11) });
  const exactly = target({ id: 'year', name: 'Third College', checkedOn: monthsBefore(today, 12) });
  const row = (tg: TargetRecord) => gapsOf(tg, [cell({ requirementId: `r-${tg.id}`, label: 'English' })]);
  setup([old, recent, exactly], [row(old), row(recent), row(exactly)]);
  const STALE = 'Checked over a year ago. Colleges change requirements; check the source again.';
  const head = (name: string) => screen.getByRole('columnheader', { name: new RegExp(`^${name}`) });
  await waitFor(() => expect(head('Example College')).toHaveTextContent(STALE));
  expect(head('Sample State University')).not.toHaveTextContent(STALE);
  // "More than 12 months": a year to the day is not stale yet.
  expect(head('Third College')).not.toHaveTextContent(STALE);
  expect(screen.getAllByText(STALE)).toHaveLength(1);
});

test('the column head shows the target, its term, date checked, source and Edit', async () => {
  const tg = target();
  const { onEdit } = setup([tg], [gapsOf(tg, [cell({ requirementId: 'r1' })])]);
  const head = await screen.findByRole('columnheader', { name: /^Sample State University/ });
  expect(head).toHaveTextContent('Fall 2028 · CDS 2025–26');
  expect(head).toHaveTextContent('Checked Nov 30, 2026');
  expect(within(head).getByRole('link', { name: 'source Sample State University' })).toHaveAttribute('href', URL);
  fireEvent.click(within(head).getByRole('button', { name: 'Edit Sample State University' }));
  expect(onEdit).toHaveBeenCalledWith(tg);
});

test('rows are grouped Areas · Courses · Tests · Documents · Notes, areas in area order; an empty cell is —', async () => {
  const a = target({
    requirements: [
      req({ id: 'a-math', area: 'mathematics', requiredUnits: 3 }),
      req({ id: 'a-eng', area: 'english', requiredUnits: 4 }),
      req({ id: 'a-lab', area: 'science', lab: true, requiredUnits: 2 }),
    ],
  });
  const b = target({
    id: 't2',
    name: 'Example College',
    requirements: [req({ id: 'b-sci', targetId: 't2', area: 'science', recommendedUnits: 3 })],
  });
  setup(
    [a, b],
    [
      gapsOf(a, [
        cell({ requirementId: 'a-math', label: 'Math' }),
        cell({ requirementId: 'a-eng', label: 'English' }),
        cell({ requirementId: 'a-lab', label: 'Lab science' }),
        cell({
          requirementId: 'a-c',
          kind: 'course',
          label: 'Algebra II',
          text: 'Not linked yet',
          state: 'not_linked',
        }),
        cell({ requirementId: 'a-d', kind: 'document', label: 'Transcript', text: 'Ready', state: 'ready' }),
      ]),
      gapsOf(
        b,
        [cell({ requirementId: 'b-sci', label: 'Science', state: 'recommended', text: 'Recommended · 2 of 3' })],
        {
          notes: cell({
            requirementId: null,
            kind: 'notes',
            label: 'Notes',
            state: 'check_by_hand',
            text: 'Check by hand',
          }),
        },
      ),
    ],
  );
  await screen.findByRole('rowheader', { name: 'English' });
  expect(screen.getAllByRole('rowheader').map((h) => h.textContent)).toEqual([
    'Areas',
    'English',
    'Math',
    'Science',
    'Lab science',
    'Courses',
    'Algebra II',
    'Documents',
    'Transcript',
    'Notes',
    'Notes',
  ]);
  const science = screen.getByRole('rowheader', { name: 'Science' }).closest('tr')!;
  expect(
    within(science)
      .getAllByRole('cell')
      .map((c) => c.textContent),
  ).toEqual(['—', 'Recommended · 2 of 3']);
});

test('still-to-go line names the target and the amount', async () => {
  const a = target();
  const b = target({ id: 't2', name: 'Example College' });
  setup(
    [a, b],
    [
      gapsOf(a, [cell({ requirementId: 'r1', state: 'short', text: 'Short 1 · 2 + 1 in progress of 4' })], {
        stillToGo: [
          { requirementId: 'r1', label: 'English', amount: 1 },
          { requirementId: 'r2', label: 'Science', amount: 0.5 },
        ],
      }),
      gapsOf(b, [cell({ requirementId: 'r3' })]),
    ],
  );
  expect(
    await screen.findByText(
      'Still to go after in-progress courses, for Sample State University: English 1, Science 0.5.',
    ),
  ).toBeInTheDocument();
  // Facts only, and only for a target with a short required area.
  expect(screen.queryByText(/for Example College/)).toBeNull();
  expect(screen.queryByText(/years? left|can’t fit|won’t fit|per year/i)).toBeNull();
});

test('no still-to-go line when nothing is short', async () => {
  const a = target();
  setup([a], [gapsOf(a, [cell({ requirementId: 'r1' })])]);
  await cellOf('English');
  expect(screen.queryByText(/Still to go/)).toBeNull();
});

test('Link a result lists name and date, never the score, and sends `externalResultId`', async () => {
  const tg = target({ requirements: [req({ id: 'r-test', kind: 'test', label: 'SAT or ACT', policy: 'required' })] });
  // A score sneaking into the listing would still never show.
  const results = [
    { id: 'res-sat', testName: 'SAT', takenOn: '2026-10-04', scaleScore: 1400, percentile: 93 },
    { id: 'res-psat', testName: 'PSAT/NMSQT', takenOn: '2025-10-15', scaleScore: 1210 },
  ];
  const test1 = cell({
    requirementId: 'r-test',
    kind: 'test',
    label: 'SAT or ACT',
    required: true,
    state: 'none_recorded',
    text: 'Required · none recorded',
    evidence: {
      sourceUrl: URL,
      checkedOn: '2026-11-30',
      counted: [],
      notCounted: [],
      results: [],
      sentence: 'No test result is linked to this row yet.',
    },
  });
  const { calls, container } = setup([tg], [gapsOf(tg, [test1])], { results });
  fireEvent.click(await cellOf('SAT or ACT'));
  const drawer = screen.getByRole('complementary', { name: 'SAT or ACT' });
  const select = within(drawer).getByLabelText('Link a result') as HTMLSelectElement;
  expect([...select.options].map((o) => o.textContent)).toEqual([
    'Choose a result…',
    'SAT · Oct 4, 2026',
    'PSAT/NMSQT · Oct 15, 2025',
  ]);
  expect(drawer).toHaveTextContent('Rowan’s results, by test name and date. Scores aren’t shown here.');
  expect(container.textContent).not.toMatch(/1400|1210|93/);
  fireEvent.change(select, { target: { value: 'res-sat' } });
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'college.link',
      payload: { requirementId: 'r-test', externalResultId: 'res-sat' },
    }),
  );
  expect(container.innerHTML).not.toMatch(/1400|1210/);
});

test('a linked result shows by name and date with Unlink, and leaves the select', async () => {
  const tg = target({ requirements: [req({ id: 'r-test', kind: 'test', label: 'SAT or ACT', policy: 'required' })] });
  const results = [
    { id: 'res-sat', testName: 'SAT', takenOn: '2026-10-04' },
    { id: 'res-psat', testName: 'PSAT/NMSQT', takenOn: '2025-10-15' },
  ];
  const linked = cell({
    requirementId: 'r-test',
    kind: 'test',
    label: 'SAT or ACT',
    state: 'recorded',
    text: 'Recorded · SAT Oct 4, 2026',
    evidence: {
      sourceUrl: URL,
      checkedOn: '2026-11-30',
      counted: [],
      notCounted: [],
      results: [results[0]],
      sentence: 'Linked: SAT Oct 4, 2026.',
    },
  });
  const { calls } = setup([tg], [gapsOf(tg, [linked])], { results });
  fireEvent.click(await cellOf('SAT or ACT'));
  const drawer = screen.getByRole('complementary', { name: 'SAT or ACT' });
  const select = within(drawer).getByLabelText('Link a result') as HTMLSelectElement;
  expect([...select.options].map((o) => o.textContent)).toEqual(['Choose a result…', 'PSAT/NMSQT · Oct 15, 2025']);
  fireEvent.click(within(drawer).getByRole('button', { name: 'Unlink SAT · Oct 4, 2026' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'college.unlink',
      payload: { requirementId: 'r-test', externalResultId: 'res-sat' },
    }),
  );
});

test('with no results the drawer says so', async () => {
  const tg = target({ requirements: [req({ id: 'r-test', kind: 'test', label: 'SAT or ACT', policy: 'required' })] });
  setup(
    [tg],
    [gapsOf(tg, [cell({ requirementId: 'r-test', kind: 'test', label: 'SAT or ACT', state: 'none_recorded' })])],
  );
  fireEvent.click(await cellOf('SAT or ACT'));
  const drawer = screen.getByRole('complementary', { name: 'SAT or ACT' });
  expect(drawer).toHaveTextContent('No results recorded for Rowan yet.');
  expect(within(drawer).queryByLabelText('Link a result')).toBeNull();
});

test('counted lines in the evidence carry their Counts toward chips: the line’s and its course’s', async () => {
  const tg = target({
    requirements: [
      req({ id: 'r-eng', area: 'english', requiredUnits: 4 }),
      req({ id: 'r-lit', kind: 'course', label: 'British Literature', policy: 'recommended', position: 1 }),
    ],
  });
  const english = cell({
    requirementId: 'r-eng',
    label: 'English',
    state: 'in_progress',
    text: '2 of 2 with 1 in progress',
    evidence: {
      sourceUrl: URL,
      checkedOn: '2026-11-30',
      counted: [
        { lineId: 'l10', title: 'English 10', schoolYear: '2025–26', credits: 1, completed: true, via: 'line' },
        { lineId: 'l11', title: 'English 11', schoolYear: '2026–27', credits: 1, completed: false, via: 'course' },
        { lineId: 'l9', title: 'English 9', schoolYear: '2024–25', credits: 1, completed: true, via: 'matched' },
      ],
      notCounted: [],
      results: [],
      sentence: '2 earned + 1 in progress = 3 of 4 required.',
    },
  });
  const link = (id: string, requirementId: string, over: Partial<CollegeListing['links'][number]>) => ({
    id,
    requirementId,
    courseId: null,
    transcriptEntryId: null,
    externalResultId: null,
    ...over,
  });
  const { container } = setup([tg], [gapsOf(tg, [english])], {
    entries: [
      { id: 'l10', collegePrep: false, courseId: null },
      { id: 'l11', collegePrep: false, courseId: 'c-eng11' },
      { id: 'l9', collegePrep: false, courseId: null },
    ],
    links: [
      link('k1', 'r-eng', { transcriptEntryId: 'l10' }),
      link('k2', 'r-eng', { courseId: 'c-eng11' }),
      link('k3', 'r-lit', { courseId: 'c-eng11' }),
    ],
  });
  fireEvent.click(await cellOf('English'));
  const drawer = screen.getByRole('complementary', { name: 'English' });
  const items = within(drawer).getAllByRole('listitem');
  const chips = (li: HTMLElement) => Array.from(li.querySelectorAll('.counts-toward-chip')).map((c) => c.textContent);
  expect(chips(items[0])).toEqual(['Counts toward: Sample State University · English']);
  expect(chips(items[1])).toEqual([
    'Counts toward: Sample State University · English',
    'Counts toward: Sample State University · British Literature',
  ]);
  expect(chips(items[2])).toEqual([]);
  expect(await axeViolations(container)).toEqual([]);
});
