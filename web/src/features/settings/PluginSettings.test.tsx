import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { ApiError } from '../../api/call';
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

test('a plugin that offers its actions to AI apps has an “Allow in AI apps” switch, off by default', async () => {
  let allowed = false;
  const exposed: PackView = {
    ...plugin,
    actions: [{ id: 'plan_review', label: 'Plan a review', confirm: null }],
    exposesActions: true,
  };
  const calls = signedInGuardian({
    'plugin.settings': { killSwitch: false },
    'pack.list': () => [
      { ...exposed, aiAppsAllowed: allowed },
      { ...plugin, id: 'org.example.plain', name: 'Plain' },
    ],
    'plugin.setAiApps': (p: { id: string; on: boolean }) => {
      allowed = p.on;
      return { ...exposed, aiAppsAllowed: allowed };
    },
    'plugin.callLog': [],
  });
  const { container } = renderAt(<PluginSettings />);
  const toggle = await screen.findByRole('switch', { name: 'Allow in AI apps: Reading minutes' });
  expect(screen.queryByRole('switch', { name: 'Allow in AI apps: Plain' })).not.toBeInTheDocument();
  expect(toggle).not.toBeChecked();
  expect(toggle).toHaveAccessibleDescription(/can run its actions \(Plan a review\)/);
  expect(toggle).toHaveAccessibleDescription(/waits in the Drafts inbox/);
  expect(await axeViolations(container)).toEqual([]);

  fireEvent.click(toggle);
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'plugin.setAiApps')?.payload).toEqual({ id: plugin.id, on: true }),
  );
  await waitFor(() => expect(screen.getByRole('switch', { name: 'Allow in AI apps: Reading minutes' })).toBeChecked());
  expect(screen.getByText(/Connected AI apps can run Reading minutes’s actions/)).toBeInTheDocument();

  fireEvent.click(screen.getByRole('switch', { name: 'Allow in AI apps: Reading minutes' }));
  await waitFor(() =>
    expect(calls.filter((c) => c.command === 'plugin.setAiApps').at(-1)?.payload).toEqual({ id: plugin.id, on: false }),
  );
  await waitFor(() =>
    expect(screen.getByRole('switch', { name: 'Allow in AI apps: Reading minutes' })).not.toBeChecked(),
  );
  expect(screen.queryByText(/Connected AI apps can run/)).not.toBeInTheDocument();
});

test('“Allow in AI apps” on a plugin that is not running says the apps cannot run it yet', async () => {
  const exposed: PackView = {
    ...plugin,
    actions: [{ id: 'plan_review', label: 'Plan a review', confirm: null }],
    exposesActions: true,
    aiAppsAllowed: true,
  };
  signedInGuardian({
    'plugin.settings': { killSwitch: false },
    'pack.list': [
      { ...exposed, paused: true },
      { ...exposed, id: 'org.example.off', name: 'Spelling', enabled: false },
    ],
    'plugin.callLog': [],
  });
  renderAt(<PluginSettings />);
  expect(await screen.findByRole('switch', { name: 'Allow in AI apps: Reading minutes' })).toBeChecked();
  expect(
    screen.getByText('It’s on, but Reading minutes is paused, so AI apps can’t run its actions until you resume it.'),
  ).toBeInTheDocument();
  expect(screen.getByText(/It’s on, but Spelling is turned off/)).toBeInTheDocument();
  expect(screen.queryByText(/Connected AI apps can run/)).not.toBeInTheDocument();
});

test('with the kill switch on, “Allow in AI apps” says the apps cannot run the plugin', async () => {
  signedInGuardian({
    'plugin.settings': { killSwitch: true },
    'pack.list': [
      {
        ...plugin,
        actions: [{ id: 'plan_review', label: 'Plan a review', confirm: null }],
        exposesActions: true,
        aiAppsAllowed: true,
      },
    ],
    'plugin.callLog': [],
  });
  renderAt(<PluginSettings />);
  expect(
    await screen.findByText(/It’s on, but the kill switch is on, so AI apps can’t run Reading minutes’s actions/),
  ).toBeInTheDocument();
  expect(screen.queryByText(/Connected AI apps can run/)).not.toBeInTheDocument();
});

test('a refused “Allow in AI apps” shows why', async () => {
  signedInGuardian({
    'plugin.settings': { killSwitch: false },
    'pack.list': [{ ...plugin, exposesActions: true, aiAppsAllowed: false }],
    'plugin.setAiApps': () => new ApiError('invalid', 'This plugin does not offer its actions to AI apps', 422, {}),
    'plugin.callLog': [],
  });
  renderAt(<PluginSettings />);
  fireEvent.click(await screen.findByRole('switch', { name: 'Allow in AI apps: Reading minutes' }));
  expect(await screen.findByRole('alert')).toHaveTextContent('This plugin does not offer its actions to AI apps');
});

const schema = {
  type: 'object',
  required: ['week_starts'],
  properties: {
    week_starts: { type: 'string', title: 'Week starts on', enum: ['monday', 'sunday'], default: 'monday' },
    goal: { type: 'integer', title: 'Weekly goal (minutes)', minimum: 0 },
    aloud: { type: 'boolean', title: 'Count reading aloud' },
    layout: { type: 'object', default: { columns: 2 } },
  },
};

test('a plugin’s settings form comes from its config_schema, saves, and shows the server’s field errors', async () => {
  let values: Record<string, unknown> = { week_starts: 'monday', goal: 120, aloud: false, layout: { columns: 2 } };
  const calls = signedInGuardian({
    'plugin.settings': { killSwitch: false },
    'pack.list': [
      { ...plugin, hasConfig: true },
      { ...plugin, id: 'org.example.plain', name: 'Plain' },
    ],
    'plugin.callLog': [],
    'plugin.config': () => ({ pluginId: plugin.id, schema, values }),
    'plugin.setConfig': (p: { values: Record<string, unknown> }) => {
      if (typeof p.values.goal === 'number' && p.values.goal > 600) {
        return new ApiError('invalid', 'Use a number of at most 600.', 422, { field: 'goal' });
      }
      values = { ...values, ...p.values };
      return { pluginId: plugin.id, schema, values };
    },
  });
  const { container } = renderAt(<PluginSettings />);
  const open = await screen.findByRole('button', { name: 'Settings: Reading minutes' });
  expect(screen.queryByRole('button', { name: 'Settings: Plain' })).not.toBeInTheDocument();
  expect(open).toHaveAttribute('aria-expanded', 'false');
  fireEvent.click(open);
  expect(open).toHaveAttribute('aria-expanded', 'true');

  const form = await screen.findByRole('region', { name: 'Reading minutes settings' });
  await waitFor(() => expect(calls.find((c) => c.command === 'plugin.config')?.payload).toEqual({ id: plugin.id }));
  const week = within(form).getByLabelText('Week starts on');
  expect(week).toHaveValue('monday');
  expect(within(form).getByLabelText('Weekly goal (minutes)')).toHaveValue(120);
  expect(within(form).getByLabelText('Count reading aloud')).not.toBeChecked();
  expect(within(form).queryByLabelText('layout')).not.toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);

  fireEvent.change(week, { target: { value: 'sunday' } });
  fireEvent.change(within(form).getByLabelText('Weekly goal (minutes)'), { target: { value: '900' } });
  fireEvent.click(within(form).getByLabelText('Count reading aloud'));
  fireEvent.click(within(form).getByRole('button', { name: 'Save settings' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'plugin.setConfig')?.payload).toEqual({
      id: plugin.id,
      values: { week_starts: 'sunday', goal: 900, aloud: true },
    }),
  );
  const goal = within(form).getByLabelText('Weekly goal (minutes)');
  expect(await within(form).findByText('Use a number of at most 600.')).toBeInTheDocument();
  expect(goal).toHaveAttribute('aria-invalid', 'true');
  expect(screen.queryByText(/^Saved\./)).not.toBeInTheDocument();

  fireEvent.change(goal, { target: { value: '300' } });
  fireEvent.click(within(form).getByRole('button', { name: 'Save settings' }));
  expect(await screen.findByText('Saved. Reading minutes started again with these settings.')).toBeInTheDocument();
  expect(calls.filter((c) => c.command === 'plugin.setConfig').at(-1)?.payload).toEqual({
    id: plugin.id,
    values: { week_starts: 'sunday', goal: 300, aloud: true },
  });
  await waitFor(() => expect(within(form).getByLabelText('Weekly goal (minutes)')).toHaveValue(300));
  expect(within(form).getByLabelText('Weekly goal (minutes)')).not.toHaveAttribute('aria-invalid');
});

const trickySchema = {
  type: 'object',
  properties: {
    nickname: { type: 'string', title: 'Nickname', minLength: 1 },
    share: { type: 'boolean', title: 'Share with co-teachers', description: 'Co-teachers will see the report' },
  },
};

test('an optional text left empty goes as unset, and a checkbox error is tied to the checkbox', async () => {
  const calls = signedInGuardian({
    'plugin.settings': { killSwitch: false },
    'pack.list': [{ ...plugin, hasConfig: true }],
    'plugin.callLog': [],
    'plugin.config': () => ({ pluginId: plugin.id, schema: trickySchema, values: { share: false } }),
    'plugin.setConfig': (p: { values: Record<string, unknown> }) =>
      p.values.share
        ? new ApiError('invalid', 'Choose one of: false.', 422, { field: 'share' })
        : { pluginId: plugin.id, schema: trickySchema, values: { share: false } },
  });
  const { container } = renderAt(<PluginSettings />);
  fireEvent.click(await screen.findByRole('button', { name: 'Settings: Reading minutes' }));
  const form = await screen.findByRole('region', { name: 'Reading minutes settings' });
  const share = await within(form).findByLabelText('Share with co-teachers');
  expect(within(form).getByText('Co-teachers will see the report')).toBeInTheDocument();
  expect(share).toHaveAccessibleDescription('Co-teachers will see the report');

  fireEvent.click(within(form).getByRole('button', { name: 'Save settings' }));
  expect(await screen.findByText('Saved. Reading minutes started again with these settings.')).toBeInTheDocument();
  expect(calls.find((c) => c.command === 'plugin.setConfig')?.payload).toEqual({
    id: plugin.id,
    values: { nickname: null, share: false },
  });

  fireEvent.click(within(form).getByLabelText('Share with co-teachers'));
  fireEvent.click(within(form).getByRole('button', { name: 'Save settings' }));
  expect(await within(form).findByText('Choose one of: false.')).toBeInTheDocument();
  const checkbox = within(form).getByLabelText('Share with co-teachers');
  expect(checkbox).toHaveAttribute('aria-invalid', 'true');
  expect(checkbox).toHaveAccessibleDescription('Co-teachers will see the report Choose one of: false.');
  expect(await axeViolations(container)).toEqual([]);
});

test('with the kill switch on, a plugin’s settings show but cannot be saved', async () => {
  const calls = signedInGuardian({
    'plugin.settings': { killSwitch: true },
    'pack.list': [{ ...plugin, hasConfig: true }],
    'plugin.callLog': [],
    'plugin.config': () => ({ pluginId: plugin.id, schema: trickySchema, values: { share: false } }),
  });
  renderAt(<PluginSettings />);
  fireEvent.click(await screen.findByRole('button', { name: 'Settings: Reading minutes' }));
  const form = await screen.findByRole('region', { name: 'Reading minutes settings' });
  expect(await within(form).findByText(/Turn it off to change this plugin’s settings/)).toBeInTheDocument();
  const save = within(form).getByRole('button', { name: 'Save settings' });
  expect(save).toBeDisabled();
  fireEvent.click(save);
  expect(calls.some((c) => c.command === 'plugin.setConfig')).toBe(false);
});
