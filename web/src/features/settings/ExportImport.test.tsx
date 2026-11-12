import { fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderAt, signedInGuardian } from '../../test/render';
import { ExportImport } from './ExportImport';

afterEach(() => vi.restoreAllMocks());

test('download exports; preview an import and see why it cannot be applied here', async () => {
  const calls = signedInGuardian({
    'export.json': { fileName: 'hearth-export-2026-11-12.zip', mime: 'application/zip', dataBase64: 'UEsFBg==' },
    'export.csv': { fileName: 'hearth-csv-2026-11-12.zip', mime: 'application/zip', dataBase64: 'UEsFBg==' },
    'import.preview': {
      format: 'hearth-export/1',
      schemaVersion: 11,
      exportedAt: '2026-11-12T15:00:00Z',
      counts: { student: 2, household: 1, session: 0 },
      blobs: 3,
      conflicts: ['This install already has a household. Import into a fresh install.'],
      canApply: false,
    },
  });
  vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:x');
  vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {});
  const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
  const { container } = renderAt(<ExportImport />);
  fireEvent.click(screen.getByRole('button', { name: 'Download full export (.zip)' }));
  await waitFor(() => expect(click).toHaveBeenCalledTimes(1));
  fireEvent.click(screen.getByRole('button', { name: 'Download CSV tables (.zip)' }));
  await waitFor(() => expect(click).toHaveBeenCalledTimes(2));
  expect(calls.map((c) => c.command)).toEqual(expect.arrayContaining(['export.json', 'export.csv']));

  const input = screen.getByLabelText('Choose an export file');
  fireEvent.change(input, { target: { files: [new File(['PK'], 'hearth-export.zip', { type: 'application/zip' })] } });
  const preview = await screen.findByRole('region', { name: 'What this export holds' });
  expect(preview).toHaveTextContent('hearth-export/1 · schema 11 · 3 files');
  expect(screen.getByRole('cell', { name: 'student' })).toBeInTheDocument();
  expect(screen.queryByRole('cell', { name: 'session' })).not.toBeInTheDocument();
  expect(screen.getByText(/already has a household/)).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Restore' })).toBeDisabled();
  expect(calls.find((c) => c.command === 'import.preview')?.payload).toEqual({ dataBase64: 'UEs=' });
  expect(await axeViolations(container)).toEqual([]);
});
