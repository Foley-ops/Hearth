import { act, fireEvent, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { fixtures, mockApi, renderAt } from '../../test/render';
import { categories, weekOccurrences } from './fixtures';
import { dropTarget, PlannerBoard } from './PlannerBoard';
import { TIME_COL, type GridGeometry } from './WeekGrid';

export const g: GridGeometry = {
  days: ['2026-11-09', '2026-11-10', '2026-11-11', '2026-11-12', '2026-11-13'],
  students: fixtures.students,
  dayStartMin: 480,
  dayEndMin: 900,
};
export const TZ = 'America/Chicago';
const COL_W = 100;

/** jsdom has no layout: give cells and blocks rectangles from their grid position. */
export function mockLayout() {
  const original = Element.prototype.getBoundingClientRect;
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
    const cell = this.getAttribute('data-cell');
    const rect = (left: number, top: number, width: number, height: number) =>
      ({
        left,
        top,
        width,
        height,
        right: left + width,
        bottom: top + height,
        x: left,
        y: top,
        toJSON: () => ({}),
      }) as DOMRect;
    if (cell) {
      const [day, lane, row] = cell.split(':');
      const col = g.days.indexOf(day) * 2 + Number(lane);
      return rect(TIME_COL + col * COL_W, Number(row) * 34, COL_W, 34);
    }
    const col = this.getAttribute('data-col');
    if (col !== null) {
      const top = Number(this.getAttribute('data-top'));
      return rect(TIME_COL + Number(col) * COL_W, top, COL_W, 68);
    }
    return original.call(this);
  });
}

beforeEach(() => mockLayout());
afterEach(() => vi.restoreAllMocks());

test('dropTarget keeps the grab offset and snaps to rows', () => {
  const math = weekOccurrences[1]; // Thu 8:30 CST
  expect(dropTarget(g, TZ, math, '2026-11-13', 34 * 2 + 5)).toBe('2026-11-13T15:30:00Z');
  expect(dropTarget(g, TZ, math, '2026-11-12', -1000)).toBe('2026-11-12T14:00:00Z');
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
