import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { fixtures, renderAt, signedInGuardian } from '../../test/render';
import { SubjectBalance } from './SubjectBalance';
import { emptyBalance, schoolYearOf } from './fixtures';
import type { Balance, BalanceEvidence } from './types';

const eli = fixtures.students.find((s) => s.id === 'eli')!;

const YEAR = schoolYearOf(new Date());
const START = Number(YEAR.slice(0, 4));
const PREV = `${START - 1}–${String(START % 100).padStart(2, '0')}`;

function ev(over: Partial<BalanceEvidence> & Pick<BalanceEvidence, 'kind' | 'id' | 'title'>): BalanceEvidence {
  return { courseId: null, subject: null, enrolled: false, on: null, minutes: null, credits: null, ...over };
}

/** Eli's year. Rows are sent largest first, so only the area order can put English first. */
function eliBalance(over: Partial<Balance> = {}): Balance {
  return {
    schoolYear: YEAR,
    rows: [
      {
        area: 'mathematics',
        label: 'Math',
        courses: [{ id: 'c-math', title: 'Math 5', subject: 'Mathematics' }],
        lessonsDone: 38,
        assignmentsDone: 41,
        minutes: 1170,
        credits: 0,
        evidence: [
          ev({
            kind: 'course',
            id: 'c-math',
            title: 'Math 5',
            courseId: 'c-math',
            subject: 'Mathematics',
            enrolled: true,
          }),
          ev({ kind: 'lesson', id: 'l1', title: '4.3 Comparing fractions', courseId: 'c-math', on: `${START}-11-13` }),
          ev({ kind: 'lesson', id: 'l2', title: '4.2 Equivalent fractions', courseId: 'c-math', on: `${START}-11-11` }),
          ev({ kind: 'assignment', id: 'a1', title: 'Chapter 3 quiz', courseId: 'c-math', on: `${START}-11-04` }),
          ev({
            kind: 'time',
            id: 'b1',
            title: 'Math lesson',
            courseId: 'c-math',
            on: `${START}-11-13`,
            minutes: 45,
          }),
        ],
      },
      {
        area: 'social_studies',
        label: 'Social studies & history',
        courses: [{ id: 'c-civ', title: 'Civics block', subject: 'History & civics' }],
        lessonsDone: 12,
        assignmentsDone: 4,
        minutes: 360,
        credits: 0,
        evidence: [
          ev({ kind: 'course', id: 'c-civ', title: 'Civics block', subject: 'History & civics', enrolled: true }),
        ],
      },
      {
        area: 'english',
        label: 'English',
        courses: [{ id: 'c-la', title: 'Language Arts 5', subject: 'Language Arts' }],
        lessonsDone: 3,
        assignmentsDone: 2,
        minutes: 90,
        credits: 0,
        evidence: [
          ev({ kind: 'course', id: 'c-la', title: 'Language Arts 5', subject: 'Language Arts', enrolled: true }),
        ],
      },
    ],
    emptyAreas: ['science', 'world_language', 'computer_science', 'arts', 'pe_health', 'electives', 'other'],
    noArea: {
      subjects: ['Reading'],
      courses: [{ id: 'c-r', title: 'Reading 1', subject: 'Reading', lessonsDone: 2, assignmentsDone: 0, minutes: 0 }],
    },
    unlinkedMinutes: 1860,
    ...over,
  };
}

function mock(current: Balance, earlier: Record<string, Balance> = {}) {
  return signedInGuardian({
    'progress.balance': (p: { studentId: string; schoolYear?: string }) =>
      p.schoolYear ? (earlier[p.schoolYear] ?? emptyBalance(p.schoolYear)) : current,
  });
}

function rowNames(): string[] {
  const table = screen.getByRole('table');
  return within(table)
    .getAllByRole('rowheader')
    .map((h) => h.textContent ?? '');
}

test('rows follow area order, not size', async () => {
  const calls = mock(eliBalance());
  const { container } = renderAt(<SubjectBalance student={eli} />, '/progress');
  expect(await screen.findByRole('heading', { level: 2, name: 'Subject balance' })).toBeInTheDocument();
  expect(screen.getByText('Eli · whole school year (the range above doesn’t apply here)')).toBeInTheDocument();
  await screen.findByRole('table');
  expect(rowNames()).toEqual(['English', 'Math', 'Social studies & history']);
  expect(calls.find((c) => c.command === 'progress.balance')?.payload).toEqual({ studentId: 'eli' });

  const math = screen.getByRole('button', { name: 'Show what counts for Math' }).closest('tr')!;
  const cells = within(math)
    .getAllByRole('cell')
    .map((c) => c.textContent);
  expect(cells).toEqual(['79 done', 'Math 5', '38', '41', '19 h 30 m', '—']);
  expect(screen.getByRole('columnheader', { name: 'Work done (lessons + assignments)' })).toBeInTheDocument();

  // The bar measure changes the bar, never the order.
  fireEvent.click(within(screen.getByRole('group', { name: 'Bar shows' })).getByRole('button', { name: 'Time' }));
  expect(screen.getAllByRole('columnheader', { name: 'Linked time' })).toHaveLength(2);
  expect(rowNames()).toEqual(['English', 'Math', 'Social studies & history']);
  expect(within(math).getAllByRole('cell')[0].textContent).toBe('19 h 30 m');
  // Math has the most time, so its bar is full; English's is a fraction of it.
  const width = (name: string) =>
    (
      screen
        .getByRole('button', { name: `Show what counts for ${name}` })
        .closest('tr')!
        .querySelector('.balance-fill') as HTMLElement
    ).style.width;
  expect(parseFloat(width('Math'))).toBe(100);
  expect(parseFloat(width('English'))).toBeCloseTo((90 / 1170) * 100, 0);
  expect(await axeViolations(container)).toEqual([]);
});

test('lists empty areas', async () => {
  mock(eliBalance());
  renderAt(<SubjectBalance student={eli} />, '/progress');
  expect(
    await screen.findByText(
      `Nothing recorded in ${YEAR} for: Science, World language, Computer science, Arts, PE & health, Electives, Other.`,
    ),
  ).toBeInTheDocument();
});

test('shows the not-linked note', async () => {
  mock(eliBalance());
  const { unmount } = renderAt(<SubjectBalance student={eli} />, '/progress');
  expect(
    await screen.findByText('31 h of learning time isn’t linked to a lesson or assignment, so it isn’t in any area.'),
  ).toBeInTheDocument();
  // The no-area note names the subject and its course and links to Settings → Courses.
  expect(screen.getByText(/^1 subject has no area yet: Reading \(Reading 1\)\./)).toBeInTheDocument();
  expect(screen.getByRole('link', { name: 'Set areas' })).toHaveAttribute('href', '/settings/courses');
  unmount();

  // Each note shows only when it is non-zero.
  mock(eliBalance({ unlinkedMinutes: 0, noArea: { subjects: [], courses: [] } }));
  renderAt(<SubjectBalance student={eli} />, '/progress');
  await screen.findByRole('table');
  expect(screen.queryByText(/isn’t linked to a lesson or assignment/)).toBeNull();
  expect(screen.queryByText(/has no area yet/)).toBeNull();
  expect(screen.queryByRole('link', { name: 'Set areas' })).toBeNull();
});

test('drawer lists the evidence and closes on Esc', async () => {
  mock(eliBalance());
  const { container } = renderAt(<SubjectBalance student={eli} />, '/progress');
  const open = await screen.findByRole('button', { name: 'Show what counts for Math' });
  fireEvent.click(open);
  const drawer = screen.getByRole('complementary', { name: `Math · ${YEAR}` });
  expect(
    within(drawer).getByText(
      `Counted because Math 5’s subject Mathematics is in the area Math. Lessons and assignments done between Aug 1, ${START} and today.`,
    ),
  ).toBeInTheDocument();
  const items = within(drawer)
    .getAllByRole('listitem')
    .map((li) => li.textContent);
  expect(items).toEqual([
    'Math 5 · subject Mathematicsenrolled',
    '4.3 Comparing fractionsNov 13',
    '4.2 Equivalent fractionsNov 11',
    'Chapter 3 quizNov 4',
    'Math lessonNov 13 · 45 m',
  ]);
  for (const g of ['Courses', 'Lessons done · 38', 'Assignments done · 41', 'Linked time · 19 h 30 m']) {
    expect(within(drawer).getByText(g)).toBeInTheDocument();
  }
  expect(within(drawer).getByRole('button', { name: 'Close' })).toHaveFocus();
  expect(await axeViolations(container)).toEqual([]);

  fireEvent.keyDown(document, { key: 'Escape' });
  await waitFor(() => expect(screen.queryByRole('complementary')).toBeNull());
  expect(open).toHaveFocus();

  // The close button closes it too.
  fireEvent.click(screen.getByRole('button', { name: 'Show what counts for English' }));
  const again = screen.getByRole('complementary', { name: `English · ${YEAR}` });
  fireEvent.click(within(again).getByRole('button', { name: 'Close' }));
  expect(screen.queryByRole('complementary')).toBeNull();
});

test('the school year select lists earlier years with data', async () => {
  const older = `${START - 3}–${String((START - 2) % 100).padStart(2, '0')}`;
  const calls = mock(eliBalance(), {
    [PREV]: eliBalance({
      schoolYear: PREV,
      rows: [eliBalance().rows[2]],
      emptyAreas: emptyBalance(PREV).emptyAreas.filter((a) => a !== 'english'),
      unlinkedMinutes: 0,
    }),
    [older]: emptyBalance(older),
  });
  renderAt(<SubjectBalance student={eli} />, '/progress');
  const select = await screen.findByRole('combobox', { name: 'School year' });
  await waitFor(() =>
    expect(
      within(select)
        .getAllByRole('option')
        .map((o) => o.textContent),
    ).toEqual([YEAR, PREV]),
  );
  fireEvent.change(select, { target: { value: PREV } });
  await waitFor(() => expect(rowNames()).toEqual(['English']));
  expect(calls.some((c) => c.command === 'progress.balance' && c.payload.schoolYear === PREV)).toBe(true);
  expect(screen.getByText(/^Nothing recorded in .* for: Math, Science/).textContent).toContain(PREV);
});

test('uses no warning colours', async () => {
  mock(eliBalance());
  const { container } = renderAt(<SubjectBalance student={eli} />, '/progress');
  fireEvent.click(await screen.findByRole('button', { name: 'Show what counts for Math' }));
  fireEvent.click(screen.getByRole('button', { name: 'What counts here?' }));
  expect(screen.getByText(/Hearth doesn’t set a target for any area\./)).toBeInTheDocument();
  for (const m of ['Work done', 'Time', 'Credits']) {
    fireEvent.click(within(screen.getByRole('group', { name: 'Bar shows' })).getByRole('button', { name: m }));
  }

  // Red, amber and green: the status tokens, the amber student colour, and their values.
  const banned =
    /--status-(danger|warn|success)|--student-amber|--block-overlap|--kid-recording|--kid-accent|#a3261a|#fde7e4|#fcebd2|#7a4106|#f2a541|#e9b572|#3d2103|#1c5432|#ddf0e4|\bred\b|\borange\b|\bamber\b|\bgreen\b/i;
  const bannedClass = /danger|warn|flag|tone-success|all-clear|severity|alert/i;
  const els = [container, ...container.querySelectorAll('*')];
  expect(els.length).toBeGreaterThan(40);
  for (const el of els) {
    expect(el.getAttribute('class') ?? '', el.outerHTML.slice(0, 80)).not.toMatch(bannedClass);
    expect(el.getAttribute('style') ?? '', el.outerHTML.slice(0, 80)).not.toMatch(banned);
    expect(el.getAttribute('role') ?? '').not.toBe('alert');
  }
  // The section's own stylesheet uses no status colour either.
  const fs = (await import(/* @vite-ignore */ 'node:' + 'fs')) as unknown as {
    readFileSync(p: string, e: string): string;
  };
  // Tests run from web/ (`npm --prefix web test`).
  const cwd = (globalThis as unknown as { process: { cwd(): string } }).process.cwd();
  const css = fs.readFileSync(cwd + '/src/features/progress/SubjectBalance.css', 'utf8');
  expect(css.length).toBeGreaterThan(500);
  expect(css).not.toMatch(banned);
  expect(css).not.toMatch(bannedClass);
  // The bar is the one neutral fill.
  expect(css).toMatch(/\.balance-fill \{[^}]*background: var\(--student-blue-border\)/);
});

test('shows the College prep badge on tagged courses in the table and the drawer', async () => {
  const b = eliBalance();
  const math = b.rows[0];
  const algebra = { id: 'c-alg', title: 'Algebra I', subject: 'Mathematics', collegePrep: true };
  math.courses = [algebra, { ...math.courses[0], collegePrep: false }];
  math.evidence = [
    ev({ kind: 'course', id: 'c-alg', title: 'Algebra I', courseId: 'c-alg', subject: 'Mathematics', enrolled: true }),
    ...math.evidence,
  ];
  mock(b);
  const { container } = renderAt(<SubjectBalance student={eli} />, '/progress');
  const badges = (el: HTMLElement) =>
    within(el)
      .queryAllByText('College prep')
      .filter((x) => x.classList.contains('college-prep-badge'));
  const mathRow = (await screen.findByRole('button', { name: 'Show what counts for Math' })).closest('tr')!;
  const coursesCell = within(mathRow).getAllByRole('cell')[1];
  expect(coursesCell).toHaveTextContent(/^Algebra I College prep, Math 5$/);
  expect(badges(coursesCell)).toHaveLength(1);
  // Untagged courses carry no badge.
  const english = screen.getByRole('button', { name: 'Show what counts for English' }).closest('tr')!;
  expect(badges(english)).toHaveLength(0);
  expect(badges(screen.getByRole('table'))).toHaveLength(1);

  fireEvent.click(screen.getByRole('button', { name: 'Show what counts for Math' }));
  const drawer = screen.getByRole('complementary', { name: `Math · ${YEAR}` });
  const items = within(drawer).getAllByRole('listitem');
  expect(items[0]).toHaveTextContent(/^Algebra I · subject Mathematics College prepenrolled$/);
  expect(badges(items[0])).toHaveLength(1);
  expect(items[1]).toHaveTextContent(/^Math 5 · subject Mathematicsenrolled$/);
  expect(badges(items[1])).toHaveLength(0);
  expect(badges(drawer)).toHaveLength(1);
  // No course is linked to a target here (no `college.courseLinks` answer): no "Counts toward" chips.
  expect(within(drawer).queryByText(/Counts toward/)).toBeNull();
  expect(await axeViolations(container)).toEqual([]);
});

test('the drawer shows Counts toward chips on its courses for a guardian; the table carries the badge only', async () => {
  const b = eliBalance();
  const math = b.rows[0];
  math.courses = [{ id: 'c-alg', title: 'Algebra I', subject: 'Mathematics', collegePrep: true }, ...math.courses];
  math.evidence = [
    ev({ kind: 'course', id: 'c-alg', title: 'Algebra I', courseId: 'c-alg', subject: 'Mathematics', enrolled: true }),
    ...math.evidence,
  ];
  const calls = signedInGuardian({
    'progress.balance': (p: { schoolYear?: string }) => (p.schoolYear ? emptyBalance(p.schoolYear) : b),
    'college.courseLinks': [
      { courseId: 'c-alg', studentId: 'eli', requirementId: 'r1', target: 'Sample State University', row: 'Math' },
      // June's link on the same course is not Eli's: not shown on his balance.
      { courseId: 'c-alg', studentId: 'june', requirementId: 'r2', target: 'Example College', row: 'Math' },
    ],
  });
  const { container } = renderAt(<SubjectBalance student={eli} />, '/progress');
  const mathRow = (await screen.findByRole('button', { name: 'Show what counts for Math' })).closest('tr')!;
  await waitFor(() => expect(calls).toContainEqual({ command: 'college.courseLinks', payload: {} }));
  fireEvent.click(screen.getByRole('button', { name: 'Show what counts for Math' }));
  const drawer = screen.getByRole('complementary', { name: `Math · ${YEAR}` });
  const items = within(drawer).getAllByRole('listitem');
  expect(await within(items[0]).findByText('Counts toward: Sample State University · Math')).toHaveClass(
    'counts-toward-chip',
  );
  expect(within(drawer).queryByText(/Example College/)).toBeNull();
  expect(within(items[1]).queryByText(/Counts toward/)).toBeNull();
  // The table's Courses column is a comma-separated summary: the badge only.
  expect(within(mathRow).queryByText(/Counts toward/)).toBeNull();
  expect(await axeViolations(container)).toEqual([]);
});
