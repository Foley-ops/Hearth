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

function course(id: string, title: string, items: GradedItem[]): CourseCharts {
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
      { weekStart: '2026-10-26', practice: 90, test: 70 },
      { weekStart: '2026-11-02', practice: 92, test: null },
    ],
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
    course('sci', 'Science', [item(1, 'practice', 80)]),
  ];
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
  expect(container.querySelector('path.dot')).not.toBeNull(); // projects are triangles
  expect(container.querySelector('rect.band')).not.toBeNull();
  expect(await axeViolations(container)).toEqual([]);
});

test('C2: practice and tests per week; C3 hidden until the tutor has been used', () => {
  const { unmount } = render(<GradeCharts s={summary()} student={eli} />);
  const fig = screen.getByRole('figure', { name: 'Practice and tests in Math 5' });
  expect(within(fig).getByRole('columnheader', { name: 'Quiz / test (%)' })).toBeInTheDocument();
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
  expect(screen.getByRole('figure', { name: 'Practice and tests in Science' })).toBeInTheDocument();
});

test('no grades yet', () => {
  render(<GradeCharts s={emptySummary()} student={eli} />);
  expect(screen.getByText('No grades in this range yet.')).toBeInTheDocument();
});
