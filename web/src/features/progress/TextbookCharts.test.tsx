import { fireEvent, render, screen, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { fixtures } from '../../test/render';
import { emptySummary, flag } from './fixtures';
import { TextbookCharts } from './TextbookCharts';
import type { Summary, TextbookCharts as Book } from './types';

const eli = fixtures.students.find((s) => s.id === 'eli')!;

function book(id: string, title: string, minutes: (number | null)[]): Book {
  const labels = minutes.map((_, i) => `4.${i + 1}`);
  return {
    textbookId: id,
    title,
    b1: {
      textbookId: id,
      title,
      sections: labels.map((label, i) => ({
        nodeId: `n${i}`,
        label,
        done: true,
        activeMinutes: minutes[i],
        calendarDays: 2,
      })),
      median: 41,
      p25: 38,
      p75: 44,
      sample: 5,
    },
    b2: {
      textbookId: id,
      unitKind: 'section',
      total: 20,
      weeks: ['2026-10-19', '2026-10-26', '2026-11-02', '2026-11-09'],
      planned: [3, 6, 9, 12],
      done: [3, 5, 7, 7],
      plannedNow: 9,
      doneNow: 7,
      behindBy: 2,
      behindWeeks: 0.7,
      projection: { likely: '2026-12-21', early: '2026-12-10', late: null, pace: 2 },
      finished: false,
    },
    b3: labels.map((label, i) => ({
      nodeId: `n${i}`,
      label,
      firstTryPct: i === 0 ? null : 80,
      band: i === 0 ? 'none' : 'solid',
      problems: i ? 5 : 0,
    })),
  };
}

function summary(): Summary {
  const s = emptySummary();
  s.textbooks = [book('tb1', 'Prealgebra', [40, 42, 38, 41, 96]), book('tb2', 'Beast Academy 5A', [20, 22, 21])];
  s.flags.shown = [
    flag({
      subject: 'tb1',
      numbers: { section: '4.5', minutes: 96, median: 41 },
      title: 'Section 4.5 took about 2.3 times as long as usual',
    }),
  ];
  return s;
}

test('B1: sections in book order with the middle-half band and calendar days; the slow one flagged', async () => {
  const { container } = render(<TextbookCharts s={summary()} student={eli} />);
  const fig = screen.getByRole('figure', { name: 'Section 4.5 took about 2.3 times as long as usual' });
  const table = within(fig).getByRole('table');
  expect(within(table).getByRole('rowheader', { name: '4.5 (flagged)' })).toBeInTheDocument();
  expect(within(table).getByRole('columnheader', { name: 'Active minutes (about) (minutes)' })).toBeInTheDocument();
  expect(within(table).getByRole('columnheader', { name: 'Calendar days' })).toBeInTheDocument();
  expect(within(fig).getByText(/middle half of this student's section times/)).toBeInTheDocument();
  expect(container.querySelectorAll('rect.bar.tone-danger')).toHaveLength(1);
  expect(container.querySelector('#chart-B1-tb1')).not.toBeNull();
  expect(await axeViolations(container)).toEqual([]);
});

test('B2: plan vs actual with the projection, not flagged under the threshold', () => {
  render(<TextbookCharts s={summary()} student={eli} />);
  const fig = screen.getByRole('figure', { name: 'Slightly behind plan' });
  expect(within(fig).getByText(/2 behind the plan through last week \(7 done so far, 9 planned\)/)).toBeInTheDocument();
  expect(within(fig).getByText(/Likely finish Dec 21 \(no earlier than Dec 10\)\./)).toBeInTheDocument();
});

test('B3: first-try mastery, gray with no data; the picker switches books', () => {
  render(<TextbookCharts s={summary()} student={eli} />);
  const fig = screen.getByRole('figure', { name: 'Right on the first try, by section (Prealgebra)' });
  expect(within(within(fig).getByRole('table')).getByText('No data yet')).toBeInTheDocument();
  fireEvent.change(screen.getByLabelText('Book'), { target: { value: 'tb2' } });
  expect(screen.getByRole('figure', { name: 'Section times in Beast Academy 5A' })).toBeInTheDocument();
  expect(
    screen.getByRole('figure', { name: 'Right on the first try, by section (Beast Academy 5A)' }),
  ).toBeInTheDocument();
});

test('no textbooks', () => {
  render(<TextbookCharts s={emptySummary()} student={eli} />);
  expect(screen.getByText('No textbooks in use yet.')).toBeInTheDocument();
});
