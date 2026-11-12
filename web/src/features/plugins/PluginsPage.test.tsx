import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderAt, signedInGuardian } from '../../test/render';
import { PluginsPage, type PackView } from './PluginsPage';

const pack: PackView = {
  id: 'org.hearth.example.faith-studies',
  title: 'Example Faith Studies (example pack)',
  version: '0.1.0',
  enabled: true,
  provides: ['courses', 'calendar-overlay'],
  license: 'CC0-1.0',
  installedAt: '2026-11-12T15:00:00Z',
};

test('installed packs, what they provide, enable toggle, install from file, uninstall', async () => {
  let list = [pack];
  const calls = signedInGuardian({
    'pack.list': () => list,
    'pack.setEnabled': (p: { enabled: boolean }) => ({ ...pack, enabled: p.enabled }),
    'pack.install': () => {
      const next = { ...pack, id: 'org.example.nature', title: 'Nature Study', provides: ['resources'] };
      list = [...list, next];
      return next;
    },
    'pack.uninstall': { ok: true },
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

  fireEvent.click(within(card).getByRole('button', { name: /Uninstall/ }));
  await waitFor(() => expect(calls.find((c) => c.command === 'pack.uninstall')?.payload).toEqual({ id: pack.id }));
});
