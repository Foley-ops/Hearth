import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { ApiError } from '../../api/call';
import { axeViolations } from '../../test/axe';
import { renderAt, signedInGuardian } from '../../test/render';
import { PluginsPage, type PackView } from './PluginsPage';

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
  expect(await screen.findByRole('region', { name: 'Nature Study' })).toBeInTheDocument();
  expect(calls.find((c) => c.command === 'pack.install')?.payload).toEqual({ dataBase64: 'UEs=' });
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

test('an unsigned package needs the guardian to choose to install it anyway', async () => {
  let tries = 0;
  const calls = signedInGuardian({
    'pack.list': [],
    'pack.install': (p: { allowUnsigned?: boolean }) => {
      tries += 1;
      if (!p.allowUnsigned) return new ApiError('invalid', 'This package is not signed.', 422, { field: 'unsigned' });
      return pack;
    },
  });
  renderAt(<PluginsPage />);
  fireEvent.change(await screen.findByLabelText('Install from file'), {
    target: { files: [new File(['PK'], 'x.hpack', { type: 'application/zip' })] },
  });
  const dialog = await screen.findByRole('dialog', { name: 'This package is not signed' });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Install anyway' }));
  await waitFor(() =>
    expect(calls.filter((c) => c.command === 'pack.install').map((c) => c.payload)).toEqual([
      { dataBase64: 'UEs=' },
      { dataBase64: 'UEs=', allowUnsigned: true },
    ]),
  );
  expect(tries).toBe(2);
});
