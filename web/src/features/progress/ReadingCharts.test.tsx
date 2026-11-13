import { fireEvent, render, screen, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { fixtures } from '../../test/render';
import { emptySummary, flag } from './fixtures';
import { ReadingCharts } from './ReadingCharts';
import type { Summary } from './types';

const eli = fixtures.students.find((s) => s.id === 'eli')!;

function withReading(): Summary {
  const s = emptySummary();
  s.a1 = {
    median: 9,
    books: [
      { entryId: 'e1', title: 'Peter Pan', finishedOn: '2026-09-01', days: 8, readTogether: false, rollingMedian: 8 },
      { entryId: 'e2', title: 'Heidi', finishedOn: '2026-09-12', days: 9, readTogether: true, rollingMedian: 8.5 },
      { entryId: 'e3', title: 'Hatchet', finishedOn: '2026-10-25', days: 40, readTogether: false, rollingMedian: 9 },
    ],
  };
  s.a2 = {
    unit: 'chapters',
    weeks: [
      { weekStart: '2026-10-19', value: 3 },
      { weekStart: '2026-10-26', value: 4 },
      { weekStart: '2026-11-02', value: 2 },
      { weekStart: '2026-11-09', value: 3 },
    ],
    recent: 3,
  };
  s.flags.shown = [flag({ rule: 'long_book', metric: 'A1', subject: 'e3', title: 'Hatchet took 40 days' })];
  return s;
}

test('A1: a bar per finished book with the running median; the long one flagged; read-together marked', async () => {
  const { container } = render(<ReadingCharts s={withReading()} student={eli} />);
  expect(screen.getByRole('figure', { name: 'Eli finishes a book in about 9 days' })).toBeInTheDocument();
  const table = screen.getByRole('table', { name: 'Eli finishes a book in about 9 days' });
  expect(within(table).getByRole('rowheader', { name: 'Hatchet (flagged)' })).toBeInTheDocument();
  expect(within(table).getByRole('rowheader', { name: 'Heidi (read together)' })).toBeInTheDocument();
  expect(within(table).getByRole('columnheader', { name: 'Running median (last 5)' })).toBeInTheDocument();
  expect(container.querySelectorAll('rect.bar.tone-danger')).toHaveLength(1);
  expect(await axeViolations(container)).toEqual([]);
  // "What am I looking at?"
  fireEvent.click(screen.getAllByRole('button', { name: 'What am I looking at?' })[0]);
  expect(screen.getByText(/Each bar is one finished book/)).toBeInTheDocument();
});

test('A2: chapters per week as a line, with its explanation', () => {
  render(<ReadingCharts s={withReading()} student={eli} />);
  expect(screen.getByRole('figure', { name: 'About 3 chapters a week lately' })).toBeInTheDocument();
  const table = screen.getByRole('table', { name: 'About 3 chapters a week lately' });
  expect(within(table).getAllByRole('row')).toHaveLength(5);
  expect(within(table).getByRole('columnheader', { name: 'Eli (chapters)' })).toBeInTheDocument();
  fireEvent.click(screen.getAllByRole('button', { name: 'What am I looking at?' })[1]);
  expect(screen.getByText(/Each point is one week's total chapters/)).toBeInTheDocument();
});

test('empty states when nothing is logged', () => {
  render(<ReadingCharts s={emptySummary()} student={eli} />);
  expect(screen.getByText('No finished books yet.')).toBeInTheDocument();
  expect(screen.getByText('No reading logged in the last 12 weeks.')).toBeInTheDocument();
});
