import { screen, waitFor } from '@testing-library/react';
import { expect, test } from 'vitest';
import { ApiError } from '../../../api/call';
import { Sidebar } from '../../../app/GuardianShell';
import { axeViolations } from '../../../test/axe';
import { renderAt, renderRoutes, signedInGuardian } from '../../../test/render';
import { PluginPage, PluginReports, PluginSlot, type Contribution } from './PluginSlot';

/** A fixture plugin that fills every slot. */
const plugin = { pluginId: 'org.example.reading', pluginName: 'Reading minutes' };
const at = (slot: Contribution['slot'], view: string, title = 'Reading minutes'): Contribution => ({
  ...plugin,
  slot,
  view,
  title,
  actions: [],
});
const slots: Record<string, Contribution[]> = {
  sidebar: [at('sidebar', 'overview', 'Reading overview')],
  today_card: [at('today_card', 'today')],
  'progress.report': [at('progress.report', 'by_week')],
  student_tab: [at('student_tab', 'student')],
};
const docFor = (p: { view: string; params?: { student_id?: string } }) => ({
  ui: '1',
  title: p.params?.student_id ? `Minutes for ${p.params.student_id}` : `View ${p.view}`,
  blocks: [{ type: 'stat', label: 'This week', value: '185 min' }],
});

function fixturePlugin(extra = {}) {
  return signedInGuardian({
    'plugin.slots': (p: { slot: string }) => slots[p.slot] ?? [],
    'plugin.render': docFor,
    ...extra,
  });
}

test('today card: each view in its own card, naming the plugin', async () => {
  const calls = fixturePlugin();
  const { container } = renderAt(<PluginSlot slot="today_card" />);
  expect(await screen.findByRole('heading', { name: 'View today' })).toBeInTheDocument();
  expect(screen.getByText('From Reading minutes')).toBeInTheDocument();
  expect(screen.getByText('185 min')).toBeInTheDocument();
  expect(calls.find((c) => c.command === 'plugin.render')?.payload).toEqual({
    pluginId: plugin.pluginId,
    slot: 'today_card',
    view: 'today',
    params: {},
  });
  expect(await axeViolations(container)).toEqual([]);
});

test('student tab gets the student it is shown for', async () => {
  const calls = fixturePlugin();
  renderAt(<PluginSlot slot="student_tab" params={{ student_id: 'eli' }} />);
  expect(await screen.findByRole('heading', { name: 'Minutes for eli' })).toBeInTheDocument();
  expect(calls.find((c) => c.command === 'plugin.render')?.payload).toMatchObject({ params: { student_id: 'eli' } });
});

test('progress report slot (stub until the Progress screen)', async () => {
  fixturePlugin();
  renderAt(<PluginReports />);
  expect(await screen.findByRole('heading', { name: 'View by_week' })).toBeInTheDocument();
});

test('sidebar lists plugin pages, which open on their own route', async () => {
  fixturePlugin({ 'community.status': { configured: false } });
  renderRoutes(
    [
      { path: '/today', element: <Sidebar householdName="Demo Homeschool" /> },
      { path: '/plugins/view/:pluginId/:view', element: <PluginPage /> },
    ],
    '/today',
  );
  const link = await screen.findByRole('link', { name: 'Reading overview' });
  expect(link).toHaveAttribute('href', '/plugins/view/org.example.reading/overview');
  link.click();
  expect(await screen.findByRole('heading', { level: 1, name: 'Reading overview' })).toBeInTheDocument();
  expect(await screen.findByRole('heading', { level: 2, name: 'View overview' })).toBeInTheDocument();
});

test('a view that fails says so in place', async () => {
  fixturePlugin({ 'plugin.render': new ApiError('invalid', 'The plugin ran longer than its 2000 ms limit', 422) });
  renderAt(<PluginSlot slot="today_card" />);
  expect(await screen.findByRole('alert')).toHaveTextContent(
    'Reading minutes could not show this view: The plugin ran longer than its 2000 ms limit',
  );
});

test('an empty slot shows nothing', async () => {
  const calls = fixturePlugin({ 'plugin.slots': [] });
  const { container } = renderAt(<PluginSlot slot="today_card" />);
  await waitFor(() => expect(calls.some((c) => c.command === 'plugin.slots')).toBe(true));
  expect(container.querySelector('.plugin-card')).toBeNull();
});
