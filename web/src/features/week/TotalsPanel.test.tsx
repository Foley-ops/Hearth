import { screen } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { fixtures, mockApi, renderAt } from '../../test/render';
import { TotalsPanel } from './TotalsPanel';

test('shows done of total and hours per kind of time', async () => {
  mockApi({
    'schedule.totals': {
      done: 31,
      total: 58,
      students: [
        { studentId: 'eli', academicMin: 1200, done: 20, total: 40 },
        { studentId: 'june', academicMin: 690, done: 18, total: 38 },
      ],
      togetherMin: 450,
      lifeMin: 300,
      mealMin: 375,
      otherMin: 0,
    },
  });
  const { container } = renderAt(<TotalsPanel from="a" to="b" students={fixtures.students} />);
  expect(await screen.findByText('31 of 58 blocks')).toBeInTheDocument();
  expect(screen.getByText('Eli, own lessons').nextSibling).toHaveTextContent('20 h');
  expect(screen.getByText('June, own lessons').nextSibling).toHaveTextContent('11.5 h');
  expect(screen.getByText('Together').nextSibling).toHaveTextContent('7.5 h');
  expect(screen.getByText('Life skills & outdoor').nextSibling).toHaveTextContent('5 h');
  expect(screen.getByText(/Totals update as you move blocks/)).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});
