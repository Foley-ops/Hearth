import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderAt, signedInGuardian } from '../../test/render';
import { AskHearth } from './AskHearth';

const answer = {
  id: 'd1',
  source: 'ai',
  featureKey: 'ask_hearth',
  targetType: 'documents',
  status: 'pending',
  payload: {
    op: 'create',
    data: {
      kind: 'ask_hearth',
      title: 'Ask Hearth: What does Eli still have to do in Math 5?',
      body: 'Eli has one Math 5 assignment still to do: Section 4.3.',
      question: 'What does Eli still have to do in Math 5?',
      answered: true,
      citations: [
        { type: 'assignment', id: 'a-real', title: 'Section 4.3', note: 'still to do' },
        { type: 'course', id: 'c-real', title: 'Math 5' },
      ],
    },
    meta: {},
  },
};

const on = {
  'ai.features': { features: [{ key: 'ask_hearth', label: 'Ask hearth' }], inbox: true },
  'ai.run': { runId: 'run1' },
  'ai.run.poll': {
    seq: 1,
    done: true,
    result: { draftIds: ['d1'], summary: 'Ask Hearth: What does Eli still have to do in Math 5?', status: 'pending' },
    error: null,
  },
  'draft.get': answer,
};

test('ask hearth: hidden when it is off', async () => {
  const calls = signedInGuardian({ 'ai.features': { features: [], inbox: true } });
  renderAt(<AskHearth />);
  await waitFor(() => expect(calls.some((c) => c.command === 'ai.features')).toBe(true));
  expect(screen.queryByRole('heading', { name: 'Ask Hearth' })).toBeNull();
  expect(screen.queryByRole('button', { name: 'Ask (AI)' })).toBeNull();
});

test('ask hearth: asks once the question is long enough, then shows the answer and the records it used', async () => {
  const calls = signedInGuardian(on);
  const { container } = renderAt(<AskHearth />);
  const go = await screen.findByRole('button', { name: 'Ask (AI)' });
  expect(go).toBeDisabled();
  const field = screen.getByLabelText('Ask about your records');
  fireEvent.change(field, { target: { value: ' hi ' } });
  expect(go).toBeDisabled();
  fireEvent.change(field, { target: { value: ' What does Eli still have to do in Math 5? ' } });
  expect(go).toBeEnabled();
  fireEvent.click(go);
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'ask_hearth', input: { question: 'What does Eli still have to do in Math 5?' } },
    }),
  );
  const shown = await screen.findByRole('region', { name: 'AI answer' });
  expect(calls).toContainEqual({ command: 'draft.get', payload: { id: 'd1' } });
  expect(within(shown).getByText('Eli has one Math 5 assignment still to do: Section 4.3.')).toBeInTheDocument();
  expect(within(shown).getByText('assignment · Section 4.3 (still to do)')).toBeInTheDocument();
  expect(within(shown).getByText('course · Math 5')).toBeInTheDocument();
  expect(within(shown).getByText('AI draft · waiting in your drafts inbox')).toBeInTheDocument();
  // Read only here: accepting stays in the inbox, and nothing was accepted.
  expect(within(shown).queryByRole('button')).toBeNull();
  expect(calls.some((c) => c.command.startsWith('draft.accept'))).toBe(false);
  expect(await axeViolations(container)).toEqual([]);
});
