import { screen, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderAt, signedInGuardian } from '../../test/render';
import { WeekPage } from './WeekPage';

export const household = {
  id: 'h1',
  name: 'Demo Homeschool',
  timezone: 'America/Chicago',
  dayStart: '08:00',
  dayEnd: '15:00',
};

export const terms = [
  {
    id: 't1',
    name: 'Fall term',
    startDate: '2026-08-17',
    endDate: '2026-12-18',
    schoolDays: 'MO,TU,WE,TH,FR',
    breaks: [],
  },
];

export function weekApi(extra: Record<string, unknown> = {}) {
  return signedInGuardian({
    'household.get': household,
    'term.list': terms,
    'category.list': [],
    'schedule.listRange': [],
    'schedule.conflicts': [],
    'schedule.totals': {
      done: 0,
      total: 0,
      students: [],
      togetherMin: 0,
      lifeMin: 0,
      mealMin: 0,
      otherMin: 0,
    },
    'rhythm.list': [],
    'schedule.unscheduled': [],
    'lesson.list': [],
    'assignment.list': [],
    ...extra,
  });
}

test('renders header, lanes for two students and 14 rows for 8:00–15:00', async () => {
  weekApi();
  const { container } = renderAt(<WeekPage />, '/week?week=2026-11-09');
  expect(await screen.findByRole('heading', { name: 'Week of Nov 9 – 13, 2026' })).toBeInTheDocument();
  expect(await screen.findByText('Fall term · week 13')).toBeInTheDocument();
  const grid = screen.getByRole('region', { name: 'Week grid' });
  expect(await within(grid).findAllByText('Eli')).toHaveLength(5);
  expect(within(grid).getAllByText('June')).toHaveLength(5);
  const firstColumnCells = container.querySelectorAll('[data-cell^="2026-11-09:0:"]');
  expect(firstColumnCells).toHaveLength(14);
  expect(within(grid).getByText('8:00')).toBeInTheDocument();
  expect(within(grid).getByText('2:00')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Week' })).toHaveAttribute('aria-pressed', 'true');
  expect(screen.getByText(/Drag a block to move it/)).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});
