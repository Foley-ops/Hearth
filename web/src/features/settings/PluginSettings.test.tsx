import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderAt, signedInGuardian } from '../../test/render';
import type { PackView } from '../plugins/PluginsPage';
import { PluginSettings } from './PluginSettings';

const plugin: PackView = {
  id: 'org.example.reading',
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
  granted: ['read:students'],
  requested: ['read:students', 'read:grades'],
  events: [],
  actions: [],
  pending: null,
  signature: { status: 'verified' },
  installedAt: '2026-11-12T15:00:00Z',
  updatedAt: '2026-11-12T15:00:00Z',
};

const log = [
  {
    pluginId: plugin.id,
    function: 'hearth_query',
    capability: 'read:grades',
    allowed: false,
    bytesIn: 24,
    bytesOut: 0,
    at: '2026-11-12T15:02:00Z',
  },
  {
    pluginId: plugin.id,
    function: 'hearth_query',
    capability: 'read:students',
    allowed: true,
    bytesIn: 26,
    bytesOut: 310,
    at: '2026-11-12T15:01:00Z',
  },
];

test('kill switch, per-plugin pause and the host-call log', async () => {
  let paused = false;
  const calls = signedInGuardian({
    'plugin.settings': { killSwitch: false },
    'plugin.setKillSwitch': (p: { on: boolean }) => ({ killSwitch: p.on }),
    'pack.list': () => [{ ...plugin, paused }],
    'pack.pause': () => {
      paused = true;
      return { ...plugin, paused };
    },
    'plugin.callLog': log,
  });
  const { container } = renderAt(<PluginSettings />);
  const table = await screen.findByRole('table', { name: 'Host calls' });
  const rows = within(table).getAllByRole('row');
  expect(rows).toHaveLength(3);
  expect(rows[1]).toHaveTextContent('read:grades');
  expect(rows[1]).toHaveTextContent('Denied');
  expect(rows[2]).toHaveTextContent('Allowed');
  expect(await screen.findByText('Running')).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);

  fireEvent.click(screen.getByRole('button', { name: 'Pause: Reading minutes' }));
  await waitFor(() => expect(calls.find((c) => c.command === 'pack.pause')?.payload).toEqual({ id: plugin.id }));
  expect(await screen.findByRole('button', { name: 'Resume: Reading minutes' })).toBeInTheDocument();

  fireEvent.click(screen.getByRole('switch', { name: 'Turn off all code plugins' }));
  await waitFor(() => expect(calls.find((c) => c.command === 'plugin.setKillSwitch')?.payload).toEqual({ on: true }));

  fireEvent.change(screen.getByLabelText('Show calls from'), { target: { value: plugin.id } });
  await waitFor(() =>
    expect(calls.filter((c) => c.command === 'plugin.callLog').at(-1)?.payload).toEqual({
      pluginId: plugin.id,
      limit: 200,
    }),
  );
});

test('with the kill switch on, every plugin shows as stopped', async () => {
  signedInGuardian({ 'plugin.settings': { killSwitch: true }, 'pack.list': [plugin], 'plugin.callLog': [] });
  renderAt(<PluginSettings />);
  expect(await screen.findByText('Stopped by the kill switch')).toBeInTheDocument();
  expect(screen.getByText(/All code plugins are off/)).toBeInTheDocument();
  expect(screen.getByText('No host calls yet.')).toBeInTheDocument();
});
