import { fireEvent, screen, waitFor } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { renderAt, signedInGuardian } from '../../test/render';
import type { Category } from '../settings/CategoriesSettings';
import { AdoptDialog } from './AdoptDialog';
import { BlockView } from './Blocks';
import { occ } from './fixtures';
import { g as testGeometry } from './testLayout';

const ghost = occ({
  blockId: 'ext:e1',
  start: '2026-11-12T19:30:00Z',
  title: 'Dentist',
  source: 'external',
  studentIds: ['june'],
});

test('ghost events are dashed and offer Adopt', () => {
  const onAdopt = vi.fn();
  const { container } = renderAt(
    <BlockView
      p={{ key: 'k', occ: ghost, col: 0, span: 1, top: 0, height: 2, dayIdx: 0, laneStudentId: 'june' }}
      g={testGeometry}
      tz="America/Chicago"
      colors={{ bg: '#fff', fg: '#000', border: '1px dashed #999' }}
      overlap={false}
      onAdopt={onAdopt}
    />,
  );
  expect(container.querySelector('.block.external')).not.toBeNull();
  expect(screen.queryByRole('button', { name: /Plan/ })).not.toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Adopt Dentist' }));
  expect(onAdopt).toHaveBeenCalledWith(ghost);
});

test('adopting asks for a category and calls calendar.adoptEvent', async () => {
  const calls = signedInGuardian({ 'calendar.adoptEvent': { blockId: 'b9' } });
  const categories = [
    { id: 'c-eli', label: 'Eli', kind: 'academic', studentId: 'eli' },
    { id: 'c-june', label: 'June', kind: 'academic', studentId: 'june' },
  ] as unknown as Category[];
  const onClose = vi.fn();
  renderAt(<AdoptDialog occ={ghost} categories={categories} onClose={onClose} />);
  expect(screen.getByLabelText('Category')).toHaveValue('c-june');
  fireEvent.click(screen.getByRole('button', { name: 'Adopt' }));
  await waitFor(() => expect(onClose).toHaveBeenCalled());
  expect(calls.find((c) => c.command === 'calendar.adoptEvent')?.payload).toEqual({
    externalEventId: 'ext:e1',
    categoryId: 'c-june',
  });
});
