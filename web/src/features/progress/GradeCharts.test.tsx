import { fireEvent, render, screen, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { fixtures } from '../../test/render';
import { emptySummary, flag } from './fixtures';
import { GradeCharts } from './GradeCharts';
import type { CourseCharts, GradedItem, Summary } from './types';

const eli = fixtures.students.find((s) => s.id === 'eli')!;

function item(n: number, kind: GradedItem['kind'], percent: number, mapped = false): GradedItem {
  return {
    assignmentId: `a${n}`,
    courseId: 'math',
    title: `Item ${n}`,
    kind,
    percent,
    mapped,
    on: `2026-09-${String(n).padStart(2, '0')}`,
  };
}

function course(
  id: string,
  title: string,
  items: GradedItem[],
  c2Mean: CourseCharts['c2Mean'] = { practice: 89.4, practiceN: 6, test: 68.2, testN: 3 },
): CourseCharts {
  return {
    courseId: id,
    title,
    c1: {
      courseId: id,
      items,
      ewma: items.map((i) => i.percent),
      baseline: { mean: 88, sd: 5, low: 78, high: 98, items: 8 },
    },
    c2: [
      { weekStart: '2026-10-26', practice: 90, test: 70, mapped: false },
      { weekStart: '2026-11-02', practice: 92, test: null, mapped: false },
    ],
    c2Mean,
    c3: { courseId: id, assistedPct: 90, assistedN: 10, unassistedPct: 55, unassistedN: 12 },
  };
}

function summary(tutorUsed = false): Summary {
  const s = emptySummary();
  s.courses = [
    course('math', 'Math 5', [
      item(1, 'practice', 90),
      item(2, 'test', 95),
      item(3, 'test', 88),
      item(4, 'test', 81),
      item(5, 'test', 70),
      item(6, 'project', 75, true),
    ]),
    course('sci', 'Science', [item(1, 'practice', 80)], { practice: 80, practiceN: 1, test: null, testN: 0 }),
  ];
  s.courses[1].c2 = [{ weekStart: '2026-11-02', practice: 80, test: null, mapped: false }];
  s.flags.shown = [
    flag({
      rule: 'consecutive_declines',
      metric: 'C1',
      subject: 'math',
      title: 'Test grades in Math 5 dropped 3 times in a row',
      numbers: { kind: 'Test', percents: [95, 88, 81, 70] },
    }),
  ];
  s.tutorUsed = tutorUsed;
  return s;
}

test('C1: marks by kind with the trend and the usual range; the declines flagged; mastery labeled', async () => {
  const { container } = render(<GradeCharts s={summary()} student={eli} />);
  const fig = screen.getByRole('figure', { name: 'Test grades in Math 5 dropped 3 times in a row' });
  const table = within(fig).getByRole('table');
  expect(within(table).getAllByRole('rowheader', { name: /\(flagged\)/ })).toHaveLength(4);
  expect(
    within(table).getByRole('rowheader', { name: /Item 6 \(mastery level, shown as percent\)/ }),
  ).toBeInTheDocument();
  expect(within(fig).getByText(/mastery levels are shown as percent/)).toBeInTheDocument();
  expect(container.querySelector('rect.dot')).not.toBeNull(); // tests are squares
  expect(container.querySelector('path.dot')).not.toBeNull(); // projects are diamonds
  // The legend shows each kind's shape, as the chart does.
  const legend = [...fig.querySelectorAll('.hchart-legend .legend svg > *')];
  expect(legend.slice(0, 3).map((m) => m.tagName)).toEqual(['circle', 'rect', 'path']);
  expect(container.querySelector('rect.band')).not.toBeNull();
  expect(await axeViolations(container)).toEqual([]);
});

test('C2: the title and sentence state the finding; C3 hidden until the tutor has been used', () => {
  const { unmount } = render(<GradeCharts s={summary()} student={eli} />);
  const fig = screen.getByRole('figure', { name: 'Practice 89% vs quizzes 68%' });
  expect(within(fig).getByRole('columnheader', { name: 'Quiz / test (%)' })).toBeInTheDocument();
  expect(within(fig).getByText(/A gap of 21 points\. Short spaced review quizzes/)).toBeInTheDocument();
  // No shown week holds a mastery level, so the note does not mention them (C1's note still does).
  expect(within(fig).getByText(/Average accuracy per week, last 8 weeks/)).toBeInTheDocument();
  expect(within(fig).queryByText(/mastery levels counted as percent/)).not.toBeInTheDocument();
  expect(screen.queryByRole('figure', { name: 'Right on the first try, with and without hints' })).toBeNull();
  unmount();
  render(<GradeCharts s={summary(true)} student={eli} />);
  const c3 = screen.getByRole('figure', { name: 'Right on the first try, with and without hints' });
  expect(within(c3).getByRole('rowheader', { name: 'Math 5' })).toBeInTheDocument();
});

test('the course picker switches C1 and C2', () => {
  render(<GradeCharts s={summary()} student={eli} />);
  fireEvent.change(screen.getByLabelText('Course'), { target: { value: 'sci' } });
  expect(screen.getByRole('figure', { name: 'Science grades over time' })).toBeInTheDocument();
  const c2 = screen.getByRole('figure', { name: 'Practice only so far' });
  expect(
    within(c2).getByText(/No quizzes yet in Science\. The comparison appears once there are a few\./),
  ).toBeInTheDocument();
});

test('C2: a practice/test gap flag titles the chart; quizzes level with practice say so', () => {
  const s = summary();
  // The flag's 4-week window shows a 25-point gap while the 8-week means are level: the note follows the flag.
  s.courses[0].c2Mean = { practice: 90, practiceN: 6, test: 90, testN: 3 };
  s.flags.shown.push(
    flag({
      rule: 'practice_test_gap',
      metric: 'C2',
      subject: 'math',
      title: 'Tests in Math 5 lag behind practice',
      numbers: { practice: 90, tests: 65, gap: 25 },
    }),
  );
  const { unmount } = render(<GradeCharts s={s} student={eli} />);
  const gapFig = screen.getByRole('figure', { name: 'Tests in Math 5 lag behind practice' });
  expect(within(gapFig).getByText(/A gap of 25 points\./)).toBeInTheDocument();
  expect(within(gapFig).queryByText(/Quizzes are keeping up with practice\./)).not.toBeInTheDocument();
  unmount();
  const level = summary();
  level.courses[0].c2Mean = { practice: 80, practiceN: 6, test: 82, testN: 3 };
  render(<GradeCharts s={level} student={eli} />);
  const fig = screen.getByRole('figure', { name: 'Practice 80% vs quizzes 82%' });
  expect(within(fig).getByText(/Quizzes are keeping up with practice\./)).toBeInTheDocument();
});

test('C2: a shown week with mastery levels says the lines count them as percent', () => {
  const s = summary();
  s.courses[0].c2[1].mapped = true;
  render(<GradeCharts s={s} student={eli} />);
  const fig = screen.getByRole('figure', { name: 'Practice 89% vs quizzes 68%' });
  expect(
    within(fig).getByText(/Average accuracy per week, last 8 weeks · mastery levels counted as percent/),
  ).toBeInTheDocument();
  // The finding sentence still follows the note.
  expect(within(fig).getByText(/A gap of 21 points\./)).toBeInTheDocument();
});

test('C2: practice graded only by mastery level states no percent and no gap', () => {
  // The lines still draw the mapped levels, but the summary's means leave them out (practice null).
  const s = summary();
  s.courses[0].c2Mean = { practice: null, practiceN: 0, test: 70, testN: 2 };
  for (const w of s.courses[0].c2) w.mapped = true;
  render(<GradeCharts s={s} student={eli} />);
  const fig = screen.getByRole('figure', { name: 'Practice and tests in Math 5' });
  expect(within(fig).queryByText(/A gap of/)).not.toBeInTheDocument();
  expect(within(fig).queryByText(/Quizzes are keeping up with practice\./)).not.toBeInTheDocument();
  expect(screen.queryByRole('figure', { name: /^Practice \d+% vs quizzes/ })).not.toBeInTheDocument();
  expect(within(fig).getByText(/mastery levels counted as percent/)).toBeInTheDocument();
});

test('C2: quizzes graded only by mastery level are drawn, so the card never says there are none', () => {
  // The quiz line still draws the mapped levels, but the summary's test mean leaves them out (test null).
  const s = summary();
  s.courses[0].c2Mean = { practice: 90, practiceN: 6, test: null, testN: 0 };
  s.courses[0].c2[0].mapped = true; // the week with the quiz
  render(<GradeCharts s={s} student={eli} />);
  const fig = screen.getByRole('figure', { name: 'Practice and tests in Math 5' });
  expect(within(fig).queryByText(/No quizzes yet/)).not.toBeInTheDocument();
  expect(within(fig).queryByText(/A gap of/)).not.toBeInTheDocument();
  expect(screen.queryByRole('figure', { name: 'Practice only so far' })).not.toBeInTheDocument();
  expect(within(fig).getByText(/mastery levels counted as percent/)).toBeInTheDocument();
});

test('no grades yet', () => {
  render(<GradeCharts s={emptySummary()} student={eli} />);
  expect(screen.getByText('No grades in this range yet.')).toBeInTheDocument();
});
