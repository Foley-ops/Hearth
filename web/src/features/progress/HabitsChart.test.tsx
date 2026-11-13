import { fireEvent, render, screen, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { fixtures } from '../../test/render';
import { emptySummary, flag } from './fixtures';
import { HabitsChart } from './HabitsChart';
import type { Summary } from './types';

const eli = fixtures.students.find((s) => s.id === 'eli')!;

function summary(): Summary {
  const s = emptySummary();
  const week = (weekStart: string, plannedHours: number, doneHours: number, carryOvers: number) => ({
    weekStart,
    plannedHours,
    doneHours,
    carryOvers,
  });
  s.d1 = [
    { subject: 'Math', weeks: [week('2026-10-26', 5, 4, 1), week('2026-11-02', 5, 3, 2), week('2026-11-09', 5, 2, 4)] },
    {
      subject: 'Reading',
      weeks: [week('2026-10-26', 3, 3, 0), week('2026-11-02', 3, 3, 0), week('2026-11-09', 3, 2, 0)],
    },
  ];
  s.flags.shown = [
    flag({ rule: 'carry_over_buildup', metric: 'D1', subject: 'Math', title: 'Unfinished Math is piling up' }),
  ];
  return s;
}

test('D1: all subjects summed, planned vs done with carry-overs; one subject at a time', async () => {
  const { container } = render(<HabitsChart s={summary()} student={eli} />);
  // All subjects: the plain numbers (a flag is about one subject).
  const fig = screen.getByRole('figure', { name: '17 of 24 planned school hours done' });
  const rows = within(within(fig).getByRole('table')).getAllByRole('row');
  // Header, then three weeks: planned 8, done 7, carry-overs 1 in the first.
  expect(
    within(rows[1])
      .getAllByRole('cell')
      .map((c) => c.textContent),
  ).toEqual(['8', '7', '1']);
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.change(screen.getByLabelText('Subject'), { target: { value: 'Math' } });
  expect(screen.getByRole('figure', { name: 'Unfinished Math is piling up' })).toBeInTheDocument();
  fireEvent.change(screen.getByLabelText('Subject'), { target: { value: 'Reading' } });
  const reading = screen.getByRole('figure', { name: '8 of 9 planned school hours done' });
  expect(within(within(reading).getByRole('table')).getAllByRole('row')).toHaveLength(4);
});

test('no schedule yet', () => {
  render(<HabitsChart s={emptySummary()} student={eli} />);
  expect(screen.getByText('No schedule in this range yet.')).toBeInTheDocument();
});
