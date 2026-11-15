import { fireEvent, screen, waitFor } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderAt, signedInGuardian } from '../../test/render';
import { AiCompose } from './AiCompose';

const on = {
  'ai.features': { features: [{ key: 'message_draft', label: 'Message draft' }], inbox: true },
  'ai.run': { runId: 'run1' },
  'ai.run.poll': {
    seq: 1,
    done: true,
    result: { draftIds: ['d1'], summary: 'How Eli’s term is going', status: 'pending' },
    error: null,
  },
};

test('write with AI: hidden when message drafts are off', async () => {
  const calls = signedInGuardian({ 'ai.features': { features: [], inbox: true } });
  renderAt(<AiCompose />);
  await waitFor(() => expect(calls.some((c) => c.command === 'ai.features')).toBe(true));
  expect(screen.queryByRole('heading', { name: 'Write with AI' })).toBeNull();
  expect(screen.queryByRole('button', { name: 'Draft message (AI)' })).toBeNull();
});

test('write with AI: drafts a message once it says what it is about; nothing is sent', async () => {
  const calls = signedInGuardian(on);
  const { container } = renderAt(<AiCompose />);
  const go = await screen.findByRole('button', { name: 'Draft message (AI)' });
  expect(go).toBeDisabled();
  const progress = screen.getByRole('checkbox', { name: 'Include how the term is going' });
  expect(progress).toBeDisabled();
  expect(screen.getByText('Sends grades and progress flags (D2).')).toBeInTheDocument();

  fireEvent.change(screen.getByLabelText('Name (optional, stays on this computer)'), {
    target: { value: 'Ms. Rivera' },
  });
  fireEvent.change(screen.getByLabelText("What's it about?"), { target: { value: ' Update on this term ' } });
  fireEvent.change(await screen.findByLabelText('About a student'), { target: { value: 'eli' } });
  expect(progress).toBeEnabled();
  fireEvent.click(progress);
  expect(go).toBeEnabled();
  fireEvent.click(go);
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: {
        feature: 'message_draft',
        input: {
          to: 'tutor',
          toLabel: 'Ms. Rivera',
          about: 'Update on this term',
          studentId: 'eli',
          includeProgress: true,
        },
      },
    }),
  );
  expect(await screen.findByText(/Draft ready: How Eli’s term is going/)).toBeInTheDocument();
  expect(calls.some((c) => /^draft\.accept|send/.test(c.command))).toBe(false);
  expect(await axeViolations(container)).toEqual([]);
});

test('write with AI: without a student, progress is never asked for', async () => {
  const calls = signedInGuardian(on);
  renderAt(<AiCompose />);
  fireEvent.change(await screen.findByLabelText('To'), { target: { value: 'coop' } });
  fireEvent.change(screen.getByLabelText("What's it about?"), { target: { value: 'Can we swap Tuesday?' } });
  fireEvent.click(screen.getByRole('button', { name: 'Draft message (AI)' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: {
        feature: 'message_draft',
        input: { to: 'coop', about: 'Can we swap Tuesday?', includeProgress: false },
      },
    }),
  );
});

test('write with AI: what it is about warns on grades or health details, and still drafts', async () => {
  const calls = signedInGuardian({
    ...on,
    'ai.sensitiveCheck': (p: { text: string }) => ({
      classes: [...(/grades/i.test(p.text) ? ['D2'] : []), ...(/ADHD/.test(p.text) ? ['D3'] : [])],
      categories: [],
    }),
  });
  renderAt(<AiCompose />);
  const about = await screen.findByLabelText("What's it about?");
  fireEvent.change(about, { target: { value: 'His grades are slipping since the ADHD diagnosis' } });
  expect(await screen.findByText(/This may include grades or behavior details \(D2\)/)).toBeInTheDocument();
  expect(screen.getByText(/This may include health or learning details \(D3\)/)).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Draft message (AI)' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: {
        feature: 'message_draft',
        input: { to: 'tutor', about: 'His grades are slipping since the ADHD diagnosis', includeProgress: false },
      },
    }),
  );
});

test('write with AI: a check that fails (an older server, a student) shows no warning', async () => {
  signedInGuardian(on);
  renderAt(<AiCompose />);
  const about = await screen.findByLabelText("What's it about?");
  fireEvent.change(about, { target: { value: 'He has ADHD' } });
  await new Promise((r) => setTimeout(r, 600));
  expect(screen.queryByText(/This may include/)).toBeNull();
  expect(about).toHaveAccessibleDescription(/Don't include health or learning details/);
});
