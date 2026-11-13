import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderRoutes, signedInGuardian } from '../../test/render';
import { prealgebra, tree } from './BooksPage.test';
import { StructurePage } from './StructurePage';

test('quick entry form and editable tree', async () => {
  const calls = signedInGuardian({
    'textbook.list': [prealgebra],
    'structure.get': tree,
    'structure.quickEntry': tree,
    'structure.upsertNode': {},
    'structure.deleteNode': {},
  });
  const { container } = renderRoutes(
    [{ path: '/books/textbooks/:id/structure', element: <StructurePage /> }],
    '/books/textbooks/tb1/structure',
  );
  expect(await screen.findByRole('heading', { name: 'Structure · Prealgebra' })).toBeInTheDocument();
  const quick = screen.getByRole('region', { name: 'Quick entry' });
  fireEvent.change(within(quick).getByLabelText('Chapters'), { target: { value: '15' } });
  fireEvent.change(within(quick).getByLabelText('Sections per chapter'), { target: { value: '7, 5' } });
  fireEvent.change(within(quick).getByLabelText('Exercises per section'), { target: { value: '6' } });
  fireEvent.click(within(quick).getByRole('button', { name: 'Build structure' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'structure.quickEntry')).toBe(true));
  expect(calls.find((c) => c.command === 'structure.quickEntry')?.payload).toMatchObject({
    textbookId: 'tb1',
    chapters: 15,
    sectionsPerChapter: [7, 5],
    exercisesPerSection: [6],
    chapterEndSets: ['Review Problems', 'Challenge Problems'],
  });
  const title = screen.getByLabelText('Title of Chapter 2');
  expect(title).toHaveValue('Exponents');
  fireEvent.change(title, { target: { value: 'Exponents and roots' } });
  fireEvent.blur(title);
  await waitFor(() => expect(calls.some((c) => c.command === 'structure.upsertNode')).toBe(true));
  expect(calls.find((c) => c.command === 'structure.upsertNode')?.payload).toMatchObject({
    id: 'c2',
    title: 'Exponents and roots',
    kind: 'chapter',
  });
  fireEvent.change(screen.getByLabelText('Status of Section 2.2'), { target: { value: 'done' } });
  fireEvent.click(screen.getByRole('button', { name: 'Delete Chapter 3' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'structure.deleteNode')).toBe(true));
  expect(await axeViolations(container)).toEqual([]);
});

test('share as a self-checked .hpack, and imported packs show their review status', async () => {
  const calls = signedInGuardian({
    'textbook.list': [{ ...prealgebra, structurePackId: 'review:unreviewed' }],
    'structure.get': tree,
    'structure.exportPack': { fileName: 'prealgebra.structure.hpack', mime: 'application/zip', dataBase64: 'UEs=' },
  });
  const created = vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:x');
  vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {});
  vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
  const { container } = renderRoutes(
    [{ path: '/books/textbooks/:id/structure', element: <StructurePage /> }],
    '/books/textbooks/tb1/structure',
  );
  expect(await screen.findByText('Shared structure · unreviewed')).toBeInTheDocument();
  fireEvent.click(screen.getByLabelText('I checked it against my copy'));
  fireEvent.click(screen.getByRole('button', { name: 'Share as pack (.hpack)' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'structure.exportPack',
      payload: { textbookId: 'tb1', reviewStatus: 'self_checked', format: 'hpack' },
    }),
  );
  await waitFor(() => expect(created).toHaveBeenCalled());
  expect(await axeViolations(container)).toEqual([]);
  vi.restoreAllMocks();
});
