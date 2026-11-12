import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderAt, signedInGuardian } from '../../test/render';
import { BackupSettings, backupTime, type BackupList } from './BackupSettings';

const list: BackupList = {
  dir: 'C:/Users/me/Hearth/backups',
  keepDaily: 14,
  last: null,
  backups: [
    {
      id: '20261112T120000000Z',
      createdAt: '2026-11-12T12:00:00Z',
      reason: 'daily',
      schemaVersion: 12,
      bytes: 512_000,
      counts: { student: 2 },
    },
  ],
};

test('backup times read naturally', () => {
  const now = new Date('2026-11-12T20:00:00Z');
  expect(backupTime('2026-11-12T12:00:00Z', now)).toMatch(/^\d{1,2}:00 [AP]M$/);
  expect(backupTime('2026-11-10T12:00:00Z', now)).toMatch(/^Nov 10, /);
});

test('destination and retention, back up now, preview a restore', async () => {
  const calls = signedInGuardian({
    'backup.list': list,
    'backup.configure': { dir: 'D:/Hearth backups', keepDaily: 30 },
    'backup.now': list.backups[0],
    'backup.restorePreview': {
      backup: list.backups[0],
      changes: { student: [3, 2], assignment: [10, 10] },
      canRestore: true,
      problem: null,
    },
  });
  const { container } = renderAt(<BackupSettings />);
  const dir = await screen.findByLabelText('Save backups in');
  await waitFor(() => expect(dir).toHaveValue('C:/Users/me/Hearth/backups'));
  fireEvent.change(dir, { target: { value: 'D:/Hearth backups' } });
  fireEvent.change(screen.getByLabelText('Daily backups to keep'), { target: { value: '30' } });
  fireEvent.click(screen.getByRole('button', { name: 'Save' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'backup.configure')?.payload).toEqual({
      dir: 'D:/Hearth backups',
      keepDaily: 30,
    }),
  );
  fireEvent.click(screen.getByRole('button', { name: 'Back up now' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'backup.now')).toBe(true));
  expect(screen.getByText(/daily · 500 KB/)).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);

  fireEvent.click(screen.getByRole('button', { name: /Restore the backup from/ }));
  const dialog = await screen.findByRole('dialog', { name: 'Restore a backup' });
  const student = await within(dialog).findByRole('row', { name: /student 3 2/ });
  expect(student).toHaveClass('changed');
  expect(within(dialog).getByRole('button', { name: 'Restore' })).toBeEnabled();
});
