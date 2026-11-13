import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderRoutes, signedInGuardian } from '../../test/render';
import { CommunityPage } from './CommunityPage';

afterEach(() => vi.restoreAllMocks());

const routes = [{ path: '/community', element: <CommunityPage /> }];
const signedIn = {
  configured: true,
  homeserver: 'https://matrix.example.org',
  signedIn: true,
  userId: '@ana:hearth.test',
};

test('not configured: explains, no sign-in', async () => {
  signedInGuardian({ 'community.status': { configured: false, homeserver: null, signedIn: false, userId: null } });
  renderRoutes(routes, '/community');
  expect(await screen.findByText(/The community is not set up on this Hearth/)).toBeInTheDocument();
  expect(screen.queryByLabelText('Password')).toBeNull();
});

test('sign in', async () => {
  const calls = signedInGuardian({
    'community.status': { ...signedIn, signedIn: false, userId: null },
    'community.signIn': signedIn,
  });
  const { container } = renderRoutes(routes, '/community');
  fireEvent.change(await screen.findByLabelText('Username'), { target: { value: 'ana' } });
  fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'pw' } });
  fireEvent.click(screen.getByRole('button', { name: 'Sign in' }));
  await waitFor(() =>
    expect(calls).toContainEqual({ command: 'community.signIn', payload: { username: 'ana', password: 'pw' } }),
  );
  expect(await axeViolations(container)).toEqual([]);
});

test('rooms, messages, add a shared event to the calendar, install a shared pack, post', async () => {
  const calls = signedInGuardian({
    'community.status': signedIn,
    'community.rooms': [{ roomId: '!coop:hearth.test', name: 'Hill Country Co-op', topic: 'Park days' }],
    'community.messages': [
      { eventId: '$1', sender: '@bo:hearth.test', body: 'Hello!', ts: 1 },
      {
        eventId: '$2',
        sender: '@bo:hearth.test',
        body: '📅 Park day',
        ts: 2,
        hearth: {
          kind: 'event',
          title: 'Park day',
          start: '2026-11-20T10:00:00-06:00',
          end: '2026-11-20T12:00:00-06:00',
          location: 'Zilker Park',
        },
      },
      {
        eventId: '$3',
        sender: '@bo:hearth.test',
        body: '📦',
        ts: 3,
        hearth: { kind: 'pack', packId: 'org.x', title: 'Nature Study', version: '1.0.0', dataBase64: 'UEs=' },
      },
    ],
    'community.addEvent': { blockId: 'b1' },
    'pack.install': { id: 'org.x', title: 'Nature Study' },
    'pack.list': [],
    'community.send': { eventId: '$4' },
  });
  const { container } = renderRoutes(routes, '/community');
  const log = await screen.findByRole('list', { name: 'Messages in Hill Country Co-op' });
  expect(await within(log).findByText('Hello!')).toBeInTheDocument();
  fireEvent.click(within(log).getByRole('button', { name: /Add to calendar ?: Park day/ }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'community.addEvent',
      payload: {
        title: 'Park day',
        start: '2026-11-20T10:00:00-06:00',
        end: '2026-11-20T12:00:00-06:00',
        location: 'Zilker Park',
      },
    }),
  );
  fireEvent.click(within(log).getByRole('button', { name: /Install pack ?: Nature Study/ }));
  await waitFor(() => expect(calls).toContainEqual({ command: 'pack.install', payload: { dataBase64: 'UEs=' } }));
  fireEvent.change(screen.getByLabelText('Message'), { target: { value: 'See you there' } });
  fireEvent.click(screen.getByRole('button', { name: 'Send' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'community.send',
      payload: { roomId: '!coop:hearth.test', body: 'See you there' },
    }),
  );
  fireEvent.click(screen.getByRole('button', { name: 'Post a local event' }));
  expect(screen.getByText('A park or library name, not a home address')).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});
