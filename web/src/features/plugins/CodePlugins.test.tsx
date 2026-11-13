import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderRoutes, signedInGuardian } from '../../test/render';
import { PluginsPage } from './PluginsPage';

afterEach(() => vi.restoreAllMocks());

const routes = [{ path: '/plugins', element: <PluginsPage /> }];

test('install shows requested capabilities for approval; unticked ones are not granted', async () => {
  const calls = signedInGuardian({
    'pack.list': [],
    'codeplugin.list': [],
    'codeplugin.inspect': {
      id: 'org.hearth.example.reading-minutes',
      title: 'Reading minutes',
      version: '0.1.0',
      description: 'Minutes read per week.',
      capabilities: [
        { capability: 'report', description: 'Add reports to Hearth' },
        { capability: 'read:reading', description: 'See reading log sessions (dates, minutes, pages, book titles)' },
        { capability: 'net:example.org', description: 'Send requests to example.org on the internet' },
      ],
      reports: [{ id: 'weekly', title: 'Reading minutes by week' }],
    },
    'codeplugin.install': { id: 'org.hearth.example.reading-minutes' },
  });
  const { container } = renderRoutes(routes, '/plugins');
  const input = (await screen.findByText('Install code plugin')).querySelector('input')!;
  fireEvent.change(input, { target: { files: [new File(['PK'], 'reading.hplugin')] } });
  const dialog = await screen.findByRole('dialog', { name: 'Install Reading minutes?' });
  const net = within(dialog).getByLabelText('Send requests to example.org on the internet');
  expect(net).toBeChecked();
  fireEvent.click(net);
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.click(within(dialog).getByRole('button', { name: 'Install with 2 permissions' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'codeplugin.install',
      payload: { dataBase64: expect.any(String), approved: ['report', 'read:reading'] },
    }),
  );
});

test('installed plugins show what they may do and run their reports', async () => {
  const calls = signedInGuardian({
    'pack.list': [],
    'codeplugin.list': [
      {
        id: 'org.hearth.example.reading-minutes',
        title: 'Reading minutes',
        version: '0.1.0',
        enabled: true,
        granted: [
          { capability: 'report', description: 'Add reports to Hearth' },
          { capability: 'read:reading', description: 'See reading log sessions' },
        ],
        reports: [{ id: 'weekly', title: 'Reading minutes by week' }],
        installedAt: '2026-11-12T00:00:00Z',
      },
    ],
    'codeplugin.runReport': {
      title: 'Reading minutes by week',
      columns: ['Week of', 'Eli', 'June'],
      rows: [['2026-11-09', 95, 40]],
    },
  });
  const { container } = renderRoutes(routes, '/plugins');
  expect(await screen.findByText('Allowed: Add reports to Hearth; See reading log sessions')).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Run Reading minutes by week' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'codeplugin.runReport',
      payload: { pluginId: 'org.hearth.example.reading-minutes', reportId: 'weekly' },
    }),
  );
  const table = await screen.findByRole('region', { name: 'Reading minutes by week' });
  expect(within(table).getByText('95')).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});
