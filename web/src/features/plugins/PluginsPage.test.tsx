import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderAt, signedInGuardian } from '../../test/render';
import { PluginsPage, type PackView } from './PluginsPage';
import type { Preview } from './InstallDialog';

export const preview: Preview = {
  id: 'org.hearth.example.faith-studies',
  name: 'Example Faith Studies (example pack)',
  version: '0.1.0',
  api: '1',
  kind: 'content',
  description: '',
  authors: ['Hearth maintainers'],
  license: 'CC0-1.0',
  provides: ['courses'],
  requested: [],
  events: [],
  actions: [],
  signature: { status: 'verified', publisher: 'Hearth maintainers' },
  installedVersion: null,
  granted: [],
  added: [],
};

export const pack: PackView = {
  id: 'org.hearth.example.faith-studies',
  name: 'Example Faith Studies (example pack)',
  version: '0.1.0',
  api: '0',
  kind: 'content',
  enabled: true,
  paused: false,
  description: '',
  authors: [],
  license: 'CC0-1.0',
  provides: ['courses', 'calendar-overlay'],
  granted: [],
  requested: [],
  events: [],
  actions: [],
  pending: null,
  signature: { status: 'unsigned' },
  installedAt: '2026-11-12T15:00:00Z',
  updatedAt: '2026-11-12T15:00:00Z',
};

test('installed packs, what they provide, enable toggle, install from file', async () => {
  let list = [pack];
  const calls = signedInGuardian({
    'pack.list': () => list,
    'pack.setEnabled': (p: { enabled: boolean }) => ({ ...pack, enabled: p.enabled }),
    'pack.preview': { ...preview, id: 'org.example.nature', name: 'Nature Study', provides: ['resources'] },
    'pack.install': () => {
      const next = { ...pack, id: 'org.example.nature', name: 'Nature Study', provides: ['resources'] };
      list = [...list, next];
      return next;
    },
  });
  const { container } = renderAt(<PluginsPage />);
  const card = await screen.findByRole('region', { name: 'Example Faith Studies (example pack)' });
  expect(within(card).getByText('Courses')).toBeInTheDocument();
  expect(within(card).getByText('Calendar dates')).toBeInTheDocument();
  expect(within(card).getByText(/org\.hearth\.example\.faith-studies · v0\.1\.0 · CC0-1\.0/)).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);

  fireEvent.click(within(card).getByRole('switch', { name: /On/ }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'pack.setEnabled')?.payload).toEqual({ id: pack.id, enabled: false }),
  );

  fireEvent.change(screen.getByLabelText('Install from file'), {
    target: { files: [new File(['PK'], 'nature.hpack', { type: 'application/zip' })] },
  });
  const dialog = await screen.findByRole('dialog', { name: 'Install Nature Study?' });
  expect(within(dialog).getByText('It asks for no permissions.')).toBeInTheDocument();
  expect(calls.some((c) => c.command === 'pack.install')).toBe(false);
  fireEvent.click(within(dialog).getByRole('button', { name: 'Install' }));
  expect(await screen.findByRole('region', { name: 'Nature Study' })).toBeInTheDocument();
  expect(calls.find((c) => c.command === 'pack.install')?.payload).toEqual({ dataBase64: 'UEs=', approved: [] });
});

test('uninstall shows what goes and what stays, then needs a confirm', async () => {
  const calls = signedInGuardian({
    'pack.list': [pack],
    'pack.uninstallPreview': {
      pluginId: pack.id,
      name: pack.name,
      removes: { templates: 2, calendarDates: 3 },
      keeps: { courses: ['Faith Studies (example)'] },
    },
    'pack.uninstall': {},
  });
  const { container } = renderAt(<PluginsPage />);
  const card = await screen.findByRole('region', { name: pack.name });
  fireEvent.click(within(card).getByRole('button', { name: /Uninstall/ }));
  const dialog = await screen.findByRole('dialog', { name: `Uninstall ${pack.name}?` });
  expect(within(dialog).getByText('2 assignment templates')).toBeInTheDocument();
  expect(within(dialog).getByText('3 calendar dates')).toBeInTheDocument();
  expect(within(dialog).getByText(/Courses you have been using: Faith Studies \(example\)/)).toBeInTheDocument();
  expect(calls.some((c) => c.command === 'pack.uninstall')).toBe(false);
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.click(within(dialog).getByRole('button', { name: 'Uninstall and keep my data' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'pack.uninstall')?.payload).toEqual({ id: pack.id, confirm: true }),
  );
});

test('an update asking for new permissions waits for approval', async () => {
  const waiting = {
    ...pack,
    kind: 'code' as const,
    granted: ['read:students'],
    pending: { version: '1.1.0', blob: 'b', requested: ['read:students', 'read:grades'], added: ['read:grades'] },
  };
  const calls = signedInGuardian({ 'pack.list': [waiting], 'pack.approveUpdate': waiting });
  renderAt(<PluginsPage />);
  expect(await screen.findByText(/Version 1\.1\.0 is waiting: it also asks for read:grades/)).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Approve version 1.1.0' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'pack.approveUpdate')?.payload).toEqual({
      id: pack.id,
      approved: ['read:students', 'read:grades'],
    }),
  );
});

test('a plugin paused after failed deliveries can be resumed', async () => {
  const paused = { ...pack, kind: 'code' as const, paused: true };
  const calls = signedInGuardian({ 'pack.list': [paused], 'pack.resume': { ...paused, paused: false } });
  const { container } = renderAt(<PluginsPage />);
  expect(await screen.findByText(/paused after five failed deliveries/)).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.click(screen.getByRole('button', { name: `Resume: ${pack.name}` }));
  await waitFor(() => expect(calls.find((c) => c.command === 'pack.resume')?.payload).toEqual({ id: pack.id }));
});

const code: Preview = {
  ...preview,
  id: 'org.example.reading',
  name: 'Reading minutes',
  version: '1.0.0',
  kind: 'code',
  authors: ['Example Press'],
  provides: [],
  requested: ['read:students', 'read:grades', 'net:api.example.org', 'ui:report', 'events:reading.session_logged'],
  events: ['reading.session_logged'],
  signature: { status: 'unknown_key', publisher: 'Example Press' },
};

async function pick() {
  fireEvent.change(await screen.findByLabelText('Install from file'), {
    target: { files: [new File(['PK'], 'x.hpack', { type: 'application/zip' })] },
  });
}

test('the install screen shows publisher, signature, plain-words capabilities and events', async () => {
  const calls = signedInGuardian({
    'pack.list': [],
    'pack.preview': code,
    'pack.install': { ...pack, name: code.name },
  });
  const { container } = renderAt(<PluginsPage />);
  await pick();
  const dialog = await screen.findByRole('dialog', { name: 'Install Reading minutes?' });
  expect(
    within(dialog).getByText(/org\.example\.reading · v1\.0\.0 · CC0-1\.0 · by Example Press/),
  ).toBeInTheDocument();
  expect(within(dialog).getByText(/Signed as Example Press with a key this Hearth doesn't know/)).toBeInTheDocument();
  const asks = within(dialog).getByRole('region', { name: 'It asks to' });
  const grades = within(asks).getByRole('checkbox', { name: /Can see your children's grades/ });
  expect(grades).toBeChecked();
  expect(grades.closest('li')).toHaveTextContent('Student data');
  expect(
    within(asks)
      .getByRole('checkbox', { name: /See your children's names/ })
      .closest('li'),
  ).not.toHaveTextContent('Student data');
  expect(within(asks).getByText(/Send data to and get data from api\.example\.org/)).toBeInTheDocument();
  const events = within(dialog).getByRole('region', { name: 'It wants to know when' });
  expect(within(events).getByRole('checkbox', { name: /Reading is logged/ })).toBeChecked();
  expect(await axeViolations(container)).toEqual([]);
  // The guardian can withhold a capability.
  fireEvent.click(within(asks).getByRole('checkbox', { name: /api\.example\.org/ }));
  fireEvent.click(within(dialog).getByRole('button', { name: 'Install' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'pack.install')?.payload).toEqual({
      dataBase64: 'UEs=',
      approved: ['read:students', 'read:grades', 'ui:report', 'events:reading.session_logged'],
    }),
  );
});

test('an unsigned package needs the guardian to acknowledge the warning', async () => {
  const calls = signedInGuardian({
    'pack.list': [],
    'pack.preview': { ...code, signature: { status: 'unsigned' } },
    'pack.install': pack,
  });
  renderAt(<PluginsPage />);
  await pick();
  const dialog = await screen.findByRole('dialog', { name: 'Install Reading minutes?' });
  expect(within(dialog).getByText(/Not signed/)).toBeInTheDocument();
  const go = within(dialog).getByRole('button', { name: 'Install' });
  expect(go).toBeDisabled();
  fireEvent.click(within(dialog).getByRole('checkbox', { name: /install it anyway/ }));
  fireEvent.click(go);
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'pack.install')?.payload).toMatchObject({ allowUnsigned: true }),
  );
});

test('a package whose signature does not match cannot be installed', async () => {
  signedInGuardian({ 'pack.list': [], 'pack.preview': { ...code, signature: { status: 'invalid' } } });
  renderAt(<PluginsPage />);
  await pick();
  const dialog = await screen.findByRole('dialog', { name: 'Install Reading minutes?' });
  expect(within(dialog).getByText(/does not match/)).toBeInTheDocument();
  expect(within(dialog).getByRole('button', { name: 'Install' })).toBeDisabled();
});

test('an update marks the capabilities it adds', async () => {
  signedInGuardian({
    'pack.list': [],
    'pack.preview': { ...code, version: '1.1.0', installedVersion: '1.0.0', added: ['read:grades'] },
  });
  renderAt(<PluginsPage />);
  await pick();
  const dialog = await screen.findByRole('dialog', { name: 'Update Reading minutes from 1.0.0 to 1.1.0?' });
  expect(
    within(dialog)
      .getByRole('checkbox', { name: /grades/ })
      .closest('li'),
  ).toHaveTextContent('New');
  expect(within(dialog).getByRole('button', { name: 'Update' })).toBeEnabled();
});
