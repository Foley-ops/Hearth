import { fireEvent, screen, waitFor } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { ApiError } from '../../api/call';
import { axeViolations } from '../../test/axe';
import { mockApi, renderAt } from '../../test/render';
import { AiAction } from './AiAction';

const on = (inbox = true) => ({ features: [{ key: 'flag_explainer', label: 'Flag explainer' }], inbox });
const done = {
  seq: 2,
  done: true,
  result: { draftIds: ['d1', 'd2'], summary: 'Why Eli is behind in Math', status: 'pending' },
  error: null,
};

const action = (props: Partial<Parameters<typeof AiAction>[0]> = {}) => (
  <AiAction feature="flag_explainer" input={{ flagId: 'f1' }} label="Explain (AI)" {...props} />
);

test('AiAction: hidden unless the feature is on for this person', async () => {
  const calls = mockApi({ 'ai.features': { features: [], inbox: true } });
  renderAt(action());
  await waitFor(() => expect(calls.some((c) => c.command === 'ai.features')).toBe(true));
  expect(screen.queryByRole('button')).toBeNull();
});

test('AiAction: hidden for a student (the call is forbidden)', async () => {
  const calls = mockApi({ 'ai.features': new ApiError('forbidden', 'not available to students', 403) });
  renderAt(action());
  await waitFor(() => expect(calls.some((c) => c.command === 'ai.features')).toBe(true));
  expect(screen.queryByRole('button')).toBeNull();
});

test('AiAction: runs the feature, follows it, and points a guardian to the inbox', async () => {
  const onDone = vi.fn();
  const calls = mockApi({
    'ai.features': on(),
    'ai.run': { runId: 'r1' },
    'ai.run.poll': (p: { after: number }) => (p.after === 0 ? { ...done, seq: 1, done: false, result: null } : done),
  });
  const { container } = renderAt(action({ onDone }));
  fireEvent.click(await screen.findByRole('button', { name: 'Explain (AI)' }));
  expect(calls.find((c) => c.command === 'ai.run')?.payload).toEqual({
    feature: 'flag_explainer',
    input: { flagId: 'f1' },
  });
  expect(
    await screen.findByText(/Draft ready: Why Eli is behind in Math\. Nothing changes until you accept it\./),
  ).toBeInTheDocument();
  const link = screen.getByRole('link', { name: 'Open the drafts inbox' });
  expect(link).toHaveAttribute('href', '/settings/ai?tab=inbox');
  expect(calls.filter((c) => c.command === 'ai.run.poll').map((c) => c.payload)).toEqual([
    { runId: 'r1', after: 0, waitMs: 2000 },
    { runId: 'r1', after: 1, waitMs: 2000 },
  ]);
  expect(onDone).toHaveBeenCalledWith({ draftIds: ['d1', 'd2'], summary: 'Why Eli is behind in Math' });
  expect(await axeViolations(container)).toEqual([]);
});

test('AiAction: a co-teacher is told it went to the guardian', async () => {
  const onDone = vi.fn();
  mockApi({
    'ai.features': on(false),
    'ai.run': { runId: 'r1' },
    'ai.run.poll': { seq: 1, done: true, result: { status: 'pending', count: 2 }, error: null },
  });
  renderAt(action({ onDone }));
  fireEvent.click(await screen.findByRole('button', { name: 'Explain (AI)' }));
  expect(await screen.findByText("Sent to the guardian's drafts inbox.")).toBeInTheDocument();
  expect(screen.queryByRole('link')).toBeNull();
  expect(onDone).not.toHaveBeenCalled();
});

test('AiAction: Stop cancels the run', async () => {
  const calls = mockApi({
    'ai.features': on(),
    'ai.run': { runId: 'r1' },
    'ai.run.poll': () => new Promise(() => undefined),
    'ai.run.cancel': { ok: true },
  });
  renderAt(action());
  fireEvent.click(await screen.findByRole('button', { name: 'Explain (AI)' }));
  expect(await screen.findByRole('button', { name: 'Writing a draft…' })).toBeDisabled();
  await waitFor(() => expect(calls.some((c) => c.command === 'ai.run.poll')).toBe(true));
  fireEvent.click(screen.getByRole('button', { name: 'Stop' }));
  await waitFor(() => expect(calls.find((c) => c.command === 'ai.run.cancel')?.payload).toEqual({ runId: 'r1' }));
  expect(await screen.findByRole('button', { name: 'Explain (AI)' })).toBeEnabled();
});

test('AiAction: Stop before the run has started cancels it once it starts', async () => {
  let started: (v: { runId: string }) => void = () => undefined;
  const calls = mockApi({
    'ai.features': on(),
    'ai.run': () => new Promise((resolve) => (started = resolve)),
    'ai.run.cancel': { ok: true },
  });
  renderAt(action());
  fireEvent.click(await screen.findByRole('button', { name: 'Explain (AI)' }));
  fireEvent.click(await screen.findByRole('button', { name: 'Stop' }));
  expect(await screen.findByRole('button', { name: 'Explain (AI)' })).toBeEnabled();
  started({ runId: 'r9' });
  await waitFor(() => expect(calls.find((c) => c.command === 'ai.run.cancel')?.payload).toEqual({ runId: 'r9' }));
  expect(calls.some((c) => c.command === 'ai.run.poll')).toBe(false);
});

test('AiAction: errors from starting or from the run show as alerts', async () => {
  mockApi({
    'ai.features': on(),
    'ai.run': new ApiError(
      'unavailable',
      'Flag explainer is turned off. A guardian can turn it on in Settings → AI.',
      503,
    ),
  });
  renderAt(action());
  fireEvent.click(await screen.findByRole('button', { name: 'Explain (AI)' }));
  expect(await screen.findByRole('alert')).toHaveTextContent('Flag explainer is turned off.');
});

test('AiAction: an error the run ends with shows as an alert', async () => {
  mockApi({
    'ai.features': on(),
    'ai.run': { runId: 'r1' },
    'ai.run.poll': {
      seq: 1,
      done: true,
      result: null,
      error: { code: 'unavailable', message: "The model's answer couldn't be used; try again or pick another model." },
    },
  });
  renderAt(action());
  fireEvent.click(await screen.findByRole('button', { name: 'Explain (AI)' }));
  expect(await screen.findByRole('alert')).toHaveTextContent("couldn't be used");
});

test('AiAction: disabled blocks the run', async () => {
  const calls = mockApi({ 'ai.features': on(), 'ai.run': { runId: 'r1' } });
  renderAt(action({ disabled: true }));
  const b = await screen.findByRole('button', { name: 'Explain (AI)' });
  expect(b).toBeDisabled();
  fireEvent.click(b);
  expect(calls.some((c) => c.command === 'ai.run')).toBe(false);
});
