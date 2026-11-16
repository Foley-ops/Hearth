import { fireEvent, render, screen } from '@testing-library/react';
import { QueryClient, QueryObserver, type Query } from '@tanstack/react-query';
import { expect, test, vi } from 'vitest';
import { ApiError } from '../api/call';
import { useCommand, useMutationCommand } from '../api/hooks';
import { mockApi } from '../test/render';
import { apiEvents, AppProviders, createQueryClient } from './providers';

function SaveButton() {
  const m = useMutationCommand('student.create');
  return <button onClick={() => m.mutate({})}>Save</button>;
}

function Reader() {
  const q = useCommand<{ ok: boolean }>('today.summary', {}, { retry: false });
  return <p>{q.data ? 'loaded' : 'waiting'}</p>;
}

test('an API 422 becomes a toast', async () => {
  mockApi({ 'student.create': new ApiError('invalid', 'Name is required', 422) });
  render(
    <AppProviders client={createQueryClient()}>
      <SaveButton />
    </AppProviders>,
  );
  fireEvent.click(screen.getByRole('button', { name: 'Save' }));
  expect(await screen.findByText('Name is required')).toBeInTheDocument();
  expect(screen.getByRole('status')).toHaveTextContent('Name is required');
});

test('unreachable server shows the offline indicator', async () => {
  mockApi({ 'today.summary': new ApiError('unavailable', 'Hearth is not reachable right now', 0) });
  render(
    <AppProviders client={createQueryClient()}>
      <Reader />
    </AppProviders>,
  );
  expect(await screen.findByRole('alert')).toHaveTextContent(/can't reach Hearth/);
});

test('render errors hit the error boundary', () => {
  function Boom(): never {
    throw new Error('boom');
  }
  const spy = console.error;
  console.error = () => {};
  render(
    <AppProviders client={createQueryClient()}>
      <Boom />
    </AppProviders>,
  );
  console.error = spy;
  expect(screen.getByRole('button', { name: 'Reload Hearth' })).toBeInTheDocument();
});

/** A query on its first load whose answers arrive only when the test releases them. */
function slowQuery(qc: QueryClient) {
  let calls = 0;
  const release: Array<() => void> = [];
  const observer = new QueryObserver(qc, {
    queryKey: ['schedule.listRange', { from: 'a', to: 'b' }],
    queryFn: () => {
      const n = ++calls;
      return new Promise<string>((resolve) => release.push(() => resolve(`answer ${n}`)));
    },
  });
  const shown: (string | undefined)[] = [];
  const unsubscribe = observer.subscribe((r) => shown.push(r.data));
  return { calls: () => calls, release, shown, unsubscribe };
}

const isSchedule = (q: Query) => String(q.queryKey[0]).startsWith('schedule.');

test('a change made while a page is still loading is fetched again, not lost', async () => {
  const errors: unknown[] = [];
  const off = apiEvents.on((e) => e.kind === 'error' && errors.push(e));
  const qc = createQueryClient();
  const q = slowQuery(qc);
  await vi.waitFor(() => expect(q.calls()).toBe(1));
  // A block is added while the week's first load is still in flight.
  let settled = false;
  const invalidated = qc.invalidateQueries({ predicate: isSchedule }).then(() => (settled = true));
  q.release[0](); // the first load lands with the answer from before the change
  await vi.waitFor(() => expect(q.calls()).toBe(2));
  expect(settled).toBe(false); // the caller waits for the fresh answer
  q.release[1]();
  await invalidated;
  expect(qc.getQueryData(['schedule.listRange', { from: 'a', to: 'b' }])).toBe('answer 2');
  expect(q.shown.at(-1)).toBe('answer 2');
  expect(errors).toEqual([]);
  q.unsubscribe();
  off();
});

test('refetchType "none" neither waits for nor refetches a first load', async () => {
  const qc = createQueryClient();
  const q = slowQuery(qc);
  await vi.waitFor(() => expect(q.calls()).toBe(1));
  await qc.invalidateQueries({ predicate: isSchedule, refetchType: 'none' }); // settles while loading
  q.release[0]();
  await vi.waitFor(() => expect(q.shown).toContain('answer 1'));
  expect(q.calls()).toBe(1);
  q.unsubscribe();
});

test('a first load that fails is not fetched a second time', async () => {
  const errors: unknown[] = [];
  const off = apiEvents.on((e) => e.kind === 'error' && errors.push(e));
  const qc = createQueryClient();
  let calls = 0;
  let fail: (e: Error) => void = () => {};
  const observer = new QueryObserver(qc, {
    queryKey: ['schedule.totals'],
    retry: false,
    queryFn: () => {
      calls++;
      return new Promise<string>((_, reject) => (fail = reject));
    },
  });
  const unsubscribe = observer.subscribe(() => {});
  await vi.waitFor(() => expect(calls).toBe(1));
  const invalidated = qc.invalidateQueries({ predicate: isSchedule });
  fail(new ApiError('internal', 'boom', 500));
  await invalidated;
  expect(calls).toBe(1);
  expect(errors).toHaveLength(1);
  unsubscribe();
  off();
});

test('queries the invalidation does not match are left alone', async () => {
  const qc = createQueryClient();
  const q = slowQuery(qc);
  await vi.waitFor(() => expect(q.calls()).toBe(1));
  await qc.invalidateQueries({ predicate: (x) => String(x.queryKey[0]).startsWith('today.') });
  q.release[0]();
  await vi.waitFor(() => expect(q.shown).toContain('answer 1'));
  expect(q.calls()).toBe(1);
  q.unsubscribe();
});

test('TanStack alone reuses the stale first load (why HearthQueryClient exists)', async () => {
  const qc = new QueryClient();
  const q = slowQuery(qc);
  await vi.waitFor(() => expect(q.calls()).toBe(1));
  const invalidated = qc.invalidateQueries({ predicate: isSchedule });
  q.release.forEach((r) => r());
  await invalidated;
  expect(q.calls()).toBe(1);
  expect(qc.getQueryData(['schedule.listRange', { from: 'a', to: 'b' }])).toBe('answer 1');
  q.unsubscribe();
});

test('a query that already has data still refetches on invalidation', async () => {
  const qc = createQueryClient();
  const q = slowQuery(qc);
  await vi.waitFor(() => expect(q.calls()).toBe(1));
  q.release[0]();
  await vi.waitFor(() => expect(q.shown).toContain('answer 1'));
  const invalidated = qc.invalidateQueries({ predicate: isSchedule });
  await vi.waitFor(() => expect(q.calls()).toBe(2));
  q.release[1]();
  await invalidated;
  expect(qc.getQueryData(['schedule.listRange', { from: 'a', to: 'b' }])).toBe('answer 2');
  q.unsubscribe();
});
