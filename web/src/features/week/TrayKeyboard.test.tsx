import { DndContext } from '@dnd-kit/core';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { fixtures, renderAt, signedInGuardian } from '../../test/render';
import { Tray, type TrayItem } from './Tray';

const item: TrayItem = {
  kind: 'lesson',
  id: 'l1',
  title: 'Fractions review',
  studentId: 'eli',
  courseId: 'm5',
  courseTitle: 'Math 5',
  minutes: 45,
  carriedFrom: null,
};

test('every tray item can be scheduled from the keyboard', async () => {
  signedInGuardian({});
  const onPlace = vi.fn().mockResolvedValue(undefined);
  const days = [
    { value: '2026-11-09', label: 'Monday, November 9' },
    { value: '2026-11-10', label: 'Tuesday, November 10' },
  ];
  const { container } = renderAt(
    <DndContext>
      <Tray items={[item]} students={fixtures.students} days={days} onPlace={onPlace} />
    </DndContext>,
  );
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.click(screen.getByRole('button', { name: 'Schedule… Fractions review' }));
  const dialog = await screen.findByRole('dialog', { name: 'Schedule Fractions review' });
  fireEvent.change(within(dialog).getByLabelText('Day'), { target: { value: '2026-11-10' } });
  fireEvent.change(within(dialog).getByLabelText('Start time'), { target: { value: '10:30' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Place it' }));
  await waitFor(() => expect(onPlace).toHaveBeenCalledWith(item, '2026-11-10', 630));
});
