import { fireEvent, screen, waitFor } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { mockApi, renderAt } from '../../test/render';
import { AnswerKeyGrid } from './AnswerKeyGrid';

test('enter answers with a lowest-terms toggle and save the key', async () => {
  const calls = mockApi({
    'answerKey.list': [{ problemLabel: '4.3.1', answer: '1/2', requireLowestTerms: true }],
    'answerKey.set': [],
  });
  const { container } = renderAt(<AnswerKeyGrid textbookId="tb1" labels={['4.3.1', '4.3.2']} />);
  expect(await screen.findByDisplayValue('1/2')).toBeInTheDocument();
  expect(screen.getByLabelText('4.3.1 must be in lowest terms')).toBeChecked();
  fireEvent.change(screen.getByLabelText('Answer for 4.3.2'), { target: { value: '7/12' } });
  fireEvent.click(screen.getByLabelText('4.3.2 must be in lowest terms'));
  fireEvent.click(screen.getByRole('button', { name: 'Save answer key' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'answerKey.set')).toBe(true));
  expect(calls.find((c) => c.command === 'answerKey.set')?.payload).toEqual({
    textbookId: 'tb1',
    entries: [
      { problemLabel: '4.3.1', answer: '1/2', requireLowestTerms: true },
      { problemLabel: '4.3.2', answer: '7/12', requireLowestTerms: true },
    ],
  });
  expect(await axeViolations(container)).toEqual([]);
});
