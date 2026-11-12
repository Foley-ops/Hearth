import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { mockApi, renderAt } from '../../test/render';
import { categories, weekOccurrences } from './fixtures';
import { dropTarget, PlannerBoard } from './PlannerBoard';
import { COL_W, g, mockLayout, TZ } from './testLayout';
import { TIME_COL } from './WeekGrid';

beforeEach(() => mockLayout());
afterEach(() => vi.restoreAllMocks());

test('dropTarget keeps the grab offset and snaps to rows', () => {
  const math = weekOccurrences[1]; // Thu 8:30 CST
  expect(dropTarget(g, TZ, math, '2026-11-13', 34 * 2 + 5)).toBe('2026-11-13T15:30:00Z');
  expect(dropTarget(g, TZ, math, '2026-11-12', -1000)).toBe('2026-11-12T14:00:00Z');
});

test('keyboard only: Enter picks up, arrows move, Enter drops', async () => {
  const calls = mockApi({ 'schedule.moveOccurrence': {} });
  const { container } = renderAt(
    <PlannerBoard
      geometry={g}
      tz={TZ}
      today="2026-11-12"
      occurrences={weekOccurrences}
      categories={categories}
      conflicts={[]}
      rangeKey={['schedule.listRange', {}]}
    />,
  );
  const math = container.querySelector('[data-block^="math"]') as HTMLElement;
  math.focus();
  fireEvent.keyDown(math, { key: 'Enter' });
  expect(math).toHaveClass('picked');
  fireEvent.keyDown(math, { key: 'ArrowRight' });
  fireEvent.keyDown(math, { key: 'ArrowDown' });
  fireEvent.keyDown(math, { key: 'ArrowDown' });
  expect(screen.getByText(/Friday, November 13, 9:30–10:30/)).toBeInTheDocument();
  fireEvent.keyDown(math, { key: 'Enter' });
  await waitFor(() => expect(calls.length).toBe(1));
  expect(calls[0].payload).toMatchObject({ blockId: 'math', newStart: '2026-11-13T15:30:00Z', scope: 'this' });
  // Escape cancels without saving.
  fireEvent.keyDown(math, { key: 'Enter' });
  fireEvent.keyDown(math, { key: 'ArrowLeft' });
  fireEvent.keyDown(math, { key: 'Escape' });
  expect(math).not.toHaveClass('picked');
  expect(calls.length).toBe(1);
});

test('a move can be undone from the toast', async () => {
  const calls = mockApi({ 'schedule.moveOccurrence': { id: 'math' } });
  const { container } = renderAt(
    <PlannerBoard
      geometry={g}
      tz={TZ}
      today="2026-11-12"
      occurrences={weekOccurrences}
      categories={categories}
      conflicts={[]}
      rangeKey={['schedule.listRange', {}]}
    />,
  );
  const math = container.querySelector('[data-block^="math"]') as HTMLElement;
  fireEvent.keyDown(math, { key: 'Enter' });
  fireEvent.keyDown(math, { key: 'ArrowRight' });
  fireEvent.keyDown(math, { key: 'Enter' });
  fireEvent.click(await screen.findByRole('button', { name: 'Undo' }));
  await waitFor(() => expect(calls.length).toBe(2));
  expect(calls[1].payload).toEqual({
    blockId: 'math',
    occurrenceStart: '2026-11-13T14:30:00Z',
    newStart: '2026-11-12T14:30:00Z',
    newDuration: 60,
    scope: 'all',
  });
});

test('dragging the bottom edge resizes in 30-minute steps', async () => {
  const calls = mockApi({ 'schedule.moveOccurrence': {} });
  const { container } = renderAt(
    <PlannerBoard
      geometry={g}
      tz={TZ}
      today="2026-11-12"
      occurrences={weekOccurrences}
      categories={categories}
      conflicts={[]}
      rangeKey={['schedule.listRange', {}]}
    />,
  );
  const handle = container.querySelector('[data-resize^="math"]') as HTMLElement;
  fireEvent.mouseDown(handle, { button: 0, clientY: 100 });
  fireEvent.mouseMove(document, { clientY: 100 + 34 * 2 + 3 });
  fireEvent.mouseUp(document, { clientY: 100 + 34 * 2 + 3 });
  await waitFor(() => expect(calls.some((c) => c.command === 'schedule.moveOccurrence')).toBe(true));
  expect(calls[0].payload).toMatchObject({
    blockId: 'math',
    newStart: '2026-11-12T14:30:00Z',
    newDuration: 120,
    scope: 'this',
  });
});

test('dragging a block to another day calls schedule.moveOccurrence', async () => {
  const calls = mockApi({ 'schedule.moveOccurrence': {} });
  const { container } = renderAt(
    <PlannerBoard
      geometry={g}
      tz={TZ}
      today="2026-11-12"
      occurrences={weekOccurrences}
      categories={categories}
      conflicts={[]}
      rangeKey={['schedule.listRange', {}]}
    />,
  );
  const math = container.querySelector('[data-block^="math"]') as HTMLElement;
  // Math sits in Thursday/Eli (col 6), 8:30. Drag right two day-columns (Friday Eli) and down one row.
  const start = { x: TIME_COL + 6 * COL_W + 10, y: 34 + 10 };
  await act(async () => {
    fireEvent.mouseDown(math, { button: 0, clientX: start.x, clientY: start.y });
    fireEvent.mouseMove(document, { clientX: start.x + 20, clientY: start.y + 5 });
    fireEvent.mouseMove(document, { clientX: start.x + 2 * COL_W, clientY: start.y + 34 });
  });
  expect(math).toHaveClass('dragging');
  await act(async () => {
    fireEvent.mouseUp(document, { clientX: start.x + 2 * COL_W, clientY: start.y + 34 });
  });
  await waitFor(() => expect(calls.some((c) => c.command === 'schedule.moveOccurrence')).toBe(true));
  expect(calls.find((c) => c.command === 'schedule.moveOccurrence')?.payload).toEqual({
    blockId: 'math',
    occurrenceStart: '2026-11-12T14:30:00Z',
    newStart: '2026-11-13T15:00:00Z',
    scope: 'this',
  });
});
