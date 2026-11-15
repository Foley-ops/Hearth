import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { fixtures, mockApi, renderAt } from '../../test/render';
import { AddBlockDialog, buildRrule } from './AddBlockDialog';
import { categories } from './fixtures';

test('buildRrule', () => {
  expect(buildRrule('none', [], '')).toBeNull();
  expect(buildRrule('weekdays', [], '')).toBe('FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR');
  expect(buildRrule('weekly', ['WE', 'MO'], '')).toBe('FREQ=WEEKLY;BYDAY=MO,WE');
  expect(buildRrule('custom', [], 'RRULE:FREQ=DAILY')).toBe('FREQ=DAILY');
});

test('builds FREQ=WEEKLY;BYDAY=MO,WE and creates the block', async () => {
  const calls = mockApi({ 'schedule.createBlock': {} });
  const onClose = vi.fn();
  renderAt(
    <AddBlockDialog
      open
      onClose={onClose}
      students={fixtures.students}
      categories={categories}
      defaultDate="2026-11-09"
      dayStart="08:00"
      tz="America/Chicago"
    />,
  );
  const dialog = screen.getByRole('dialog', { name: 'Add block' });
  fireEvent.change(within(dialog).getByLabelText('Title'), { target: { value: 'Piano practice' } });
  fireEvent.click(within(dialog).getByLabelText('Eli'));
  fireEvent.change(within(dialog).getByLabelText('Starts at'), { target: { value: '13:30' } });
  fireEvent.change(within(dialog).getByLabelText('Repeat'), { target: { value: 'weekly' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Mon' }));
  fireEvent.click(within(dialog).getByRole('button', { name: 'Wed' }));
  fireEvent.click(within(dialog).getByRole('button', { name: 'Add block' }));
  await waitFor(() => expect(onClose).toHaveBeenCalled());
  expect(calls[0].payload).toEqual({
    title: 'Piano practice',
    categoryId: 'c-eli',
    startAt: '2026-11-09T19:30:00Z',
    durationMin: 30,
    rrule: 'FREQ=WEEKLY;BYDAY=MO,WE',
    studentIds: ['eli'],
    together: false,
  });
});

test('the added block can be undone from the toast', async () => {
  const calls = mockApi({ 'schedule.createBlock': { id: 'b7' }, 'schedule.deleteBlock': { ok: true } });
  renderAt(
    <AddBlockDialog
      open
      onClose={() => {}}
      students={fixtures.students}
      categories={categories}
      defaultDate="2026-11-09"
      dayStart="08:00"
      tz="America/Chicago"
    />,
  );
  const dialog = screen.getByRole('dialog', { name: 'Add block' });
  fireEvent.change(within(dialog).getByLabelText('Title'), { target: { value: 'Piano practice' } });
  fireEvent.click(within(dialog).getByLabelText('Eli'));
  fireEvent.click(within(dialog).getByRole('button', { name: 'Add block' }));
  expect(await screen.findByText('Piano practice is on the planner.')).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Undo' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'schedule.deleteBlock')?.payload).toEqual({ id: 'b7', undo: true }),
  );
});
