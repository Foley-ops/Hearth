import { vi } from 'vitest';
import { fixtures } from '../../test/render';
import { TIME_COL, type GridGeometry } from './WeekGrid';

export const g: GridGeometry = {
  days: ['2026-11-09', '2026-11-10', '2026-11-11', '2026-11-12', '2026-11-13'],
  students: fixtures.students,
  dayStartMin: 480,
  dayEndMin: 900,
};
export const TZ = 'America/Chicago';
export const COL_W = 100;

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
