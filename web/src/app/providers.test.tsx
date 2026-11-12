import { fireEvent, render, screen } from '@testing-library/react';
import { expect, test } from 'vitest';
import { ApiError } from '../api/call';
import { useCommand, useMutationCommand } from '../api/hooks';
import { mockApi } from '../test/render';
import { AppProviders, createQueryClient } from './providers';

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
