import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { axeViolations } from '../../../test/axe';
import { renderAt, signedInGuardian } from '../../../test/render';
import { PluginsPage, type PackView } from '../PluginsPage';
import { PluginSlot, type Contribution } from './PluginSlot';

const card: Contribution = {
  pluginId: 'org.example.reading',
  pluginName: 'Reading minutes',
  slot: 'today_card',
  view: 'today',
  title: 'Reading minutes',
  actions: [
    { id: 'export_csv', label: 'Export reading minutes', confirm: null },
    { id: 'plan_review', label: 'Plan review', confirm: 'This proposes review blocks for next week.' },
  ],
};

const view = {
  ui: '1',
  title: 'This week',
  blocks: [
    { type: 'button', label: 'Export CSV', action: 'export_csv' },
    { type: 'button', label: 'Plan review', action: 'plan_review', params: { weeks: 1 } },
  ],
};

afterEach(() => vi.restoreAllMocks());

test('a button runs its action and the message shows as a toast', async () => {
  const calls = signedInGuardian({
    'plugin.slots': [card],
    'plugin.render': view,
    'plugin.runAction': { ok: true, message: 'Exported 3 weeks', drafts: [], refused: 0, download: null },
  });
  renderAt(<PluginSlot slot="today_card" />);
  fireEvent.click(await screen.findByRole('button', { name: 'Export CSV' }));
  expect(await screen.findByText('Exported 3 weeks')).toBeInTheDocument();
  expect(calls.find((c) => c.command === 'plugin.runAction')?.payload).toEqual({
    pluginId: card.pluginId,
    action: 'export_csv',
    params: {},
  });
});

test('an action with a confirm asks first; its drafts are counted, never applied', async () => {
  const calls = signedInGuardian({
    'plugin.slots': [card],
    'plugin.render': view,
    'plugin.runAction': { ok: true, message: null, drafts: ['d1', 'd2'], refused: 1, download: null },
  });
  const { container } = renderAt(<PluginSlot slot="today_card" />);
  fireEvent.click(await screen.findByRole('button', { name: 'Plan review' }));
  const dialog = screen.getByRole('dialog', { name: 'Plan review' });
  expect(within(dialog).getByText('This proposes review blocks for next week.')).toBeInTheDocument();
  expect(calls.some((c) => c.command === 'plugin.runAction')).toBe(false);
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.click(within(dialog).getByRole('button', { name: 'Plan review' }));
  expect(await screen.findByText(/2 drafts are waiting for your approval/)).toBeInTheDocument();
  expect(screen.getByText(/Dropped proposals the plugin may not make: 1/)).toBeInTheDocument();
  expect(calls.find((c) => c.command === 'plugin.runAction')?.payload).toMatchObject({
    action: 'plan_review',
    params: { weeks: 1 },
  });
});

test('cancelling the confirm runs nothing', async () => {
  const calls = signedInGuardian({ 'plugin.slots': [card], 'plugin.render': view });
  renderAt(<PluginSlot slot="today_card" />);
  fireEvent.click(await screen.findByRole('button', { name: 'Plan review' }));
  fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  expect(calls.some((c) => c.command === 'plugin.runAction')).toBe(false);
});

test('a returned file is saved', async () => {
  const create = vi.fn(() => 'blob:x');
  vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: create, revokeObjectURL: vi.fn() }));
  const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => undefined);
  const plugin: PackView = {
    id: card.pluginId,
    name: 'Reading minutes',
    version: '1.0.0',
    api: '1',
    kind: 'code',
    enabled: true,
    paused: false,
    description: '',
    authors: [],
    license: 'CC0-1.0',
    provides: [],
    granted: [],
    requested: [],
    events: [],
    actions: card.actions,
    pending: null,
    signature: { status: 'verified' },
    installedAt: '2026-11-12T15:00:00Z',
    updatedAt: '2026-11-12T15:00:00Z',
  };
  signedInGuardian({
    'pack.list': [plugin],
    'plugin.runAction': {
      ok: true,
      message: null,
      drafts: [],
      refused: 0,
      download: { fileName: 'minutes.csv', mime: 'text/csv', dataBase64: btoa('week,minutes\n') },
    },
  });
  renderAt(<PluginsPage />);
  const actions = await screen.findByRole('group', { name: 'Actions of Reading minutes' });
  fireEvent.click(within(actions).getByRole('button', { name: 'Export reading minutes' }));
  await waitFor(() => expect(click).toHaveBeenCalled());
  expect(create).toHaveBeenCalled();
  expect(await screen.findByText('Export reading minutes: done.')).toBeInTheDocument();
});

test('a failed action is shown as an error', async () => {
  signedInGuardian({
    'plugin.slots': [card],
    'plugin.render': view,
    'plugin.runAction': { ok: false, message: 'No reading logged yet', drafts: [], refused: 0, download: null },
  });
  renderAt(<PluginSlot slot="today_card" />);
  fireEvent.click(await screen.findByRole('button', { name: 'Export CSV' }));
  expect(await screen.findByText('No reading logged yet')).toBeInTheDocument();
});
