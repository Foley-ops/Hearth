import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { mockApi, renderAt } from '../../test/render';
import { TermsSettings, type Term } from './TermsSettings';

test('edits school days and adds a break', async () => {
  const term: Term = {
    id: 't1',
    name: 'Fall term',
    startDate: '2026-08-17',
    endDate: '2026-12-18',
    schoolDays: 'MO,TU,WE,TH,FR',
    breaks: [],
  };
  const calls = mockApi({
    'term.list': () => [term],
    'term.update': (p: { schoolDays: string }) => {
      term.schoolDays = p.schoolDays;
      return term;
    },
    'term.addBreak': (p: { name: string; startDate: string; endDate: string }) => {
      term.breaks.push({ id: 'b1', termId: 't1', ...p });
      return term.breaks[0];
    },
  });
  const { container } = renderAt(<TermsSettings />);
  const card = await screen.findByRole('region', { name: 'Fall term' });
  expect(within(card).getByText('No breaks yet.')).toBeInTheDocument();
  fireEvent.click(within(card).getByRole('button', { name: 'Fri' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'term.update')?.payload).toEqual({
      id: 't1',
      schoolDays: 'MO,TU,WE,TH',
    }),
  );
  fireEvent.change(within(card).getByLabelText('Break name'), {
    target: { value: 'Thanksgiving week' },
  });
  fireEvent.change(within(card).getByLabelText('First day off'), {
    target: { value: '2026-11-23' },
  });
  fireEvent.change(within(card).getByLabelText('Last day off'), {
    target: { value: '2026-11-27' },
  });
  fireEvent.click(within(card).getByRole('button', { name: 'Add break' }));
  expect(await within(card).findByText('Thanksgiving week')).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});
