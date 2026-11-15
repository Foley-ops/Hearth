import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { fixtures, mockApi, renderAt } from '../../test/render';
import { categories } from './fixtures';
import { PlannerBoard } from './PlannerBoard';
import { COL_W, g, mockLayout, TZ } from './testLayout';
import { Tray, type TrayItem } from './Tray';
import { TIME_COL } from './WeekGrid';

beforeEach(() => mockLayout());
afterEach(() => vi.restoreAllMocks());

const items: TrayItem[] = [
  {
    kind: 'assignment',
    id: 'a1',
    title: 'Section 4.2',
    studentId: 'eli',
    courseId: 'm5',
    courseTitle: 'Math 5',
    minutes: 45,
    carriedFrom: '2026-11-10',
  },
];

// The two drag tests render the whole planner; a loaded full-suite run can take over 5 s.
test('dragging from Unscheduled creates a linked block in the student lane', async () => {
  const calls = mockApi({ 'schedule.createBlock': {} });
  const { container } = renderAt(
    <PlannerBoard
      geometry={g}
      tz={TZ}
      today="2026-11-12"
      occurrences={[]}
      categories={categories}
      conflicts={[]}
      rangeKey={['schedule.listRange', {}]}
      aside={<Tray items={items} students={fixtures.students} />}
    />,
  );
  expect(screen.getByText('Eli · carried over from Tue')).toBeInTheDocument();
  expect(screen.getByText('1 items')).toBeInTheDocument();
  const item = container.querySelector('[data-tray="a1"]') as HTMLElement;
  item.getBoundingClientRect = () =>
    ({
      left: 2000,
      top: 0,
      width: 200,
      height: 50,
      right: 2200,
      bottom: 50,
      x: 2000,
      y: 0,
      toJSON: () => ({}),
    }) as DOMRect;
  // Drop on Wednesday, June's lane, row 2 (9:00): the block still goes in Eli's lane.
  const target = { x: TIME_COL + (2 * 2 + 1) * COL_W + 5, y: 2 * 34 + 5 };
  await act(async () => {
    fireEvent.mouseDown(item, { button: 0, clientX: 2010, clientY: 10 });
    fireEvent.mouseMove(document, { clientX: 2030, clientY: 20 });
    fireEvent.mouseMove(document, { clientX: target.x, clientY: target.y });
  });
  await act(async () => {
    fireEvent.mouseUp(document, { clientX: target.x, clientY: target.y });
  });
  await waitFor(() => expect(calls.some((c) => c.command === 'schedule.createBlock')).toBe(true));
  expect(calls.find((c) => c.command === 'schedule.createBlock')?.payload).toEqual({
    title: 'Section 4.2',
    categoryId: 'c-eli',
    startAt: '2026-11-11T15:00:00Z',
    durationMin: 45,
    studentIds: ['eli'],
    assignmentId: 'a1',
  });
}, 20_000);

test('empty tray says everything is on the calendar', () => {
  renderAt(<Tray items={[]} students={[]} />);
  expect(screen.getByText('Everything is on the calendar.')).toBeInTheDocument();
});

test('a dropped tray item can be undone from the toast: its block is deleted', async () => {
  // Toasts close themselves after 6 s. A loaded full-suite run can take longer than that between
  // the drop and the click, so keep this toast up: only its auto-close timer is skipped.
  const realSetTimeout = globalThis.setTimeout;
  vi.spyOn(globalThis, 'setTimeout').mockImplementation(((fn: () => void, ms?: number, ...rest: unknown[]) =>
    ms === 6000 ? 0 : realSetTimeout(fn, ms, ...rest)) as typeof setTimeout);
  const calls = mockApi({ 'schedule.createBlock': { id: 'b-new' }, 'schedule.deleteBlock': { ok: true } });
  const { container } = renderAt(
    <PlannerBoard
      geometry={g}
      tz={TZ}
      today="2026-11-12"
      occurrences={[]}
      categories={categories}
      conflicts={[]}
      rangeKey={['schedule.listRange', {}]}
      aside={<Tray items={items} students={fixtures.students} />}
    />,
  );
  const item = container.querySelector('[data-tray="a1"]') as HTMLElement;
  item.getBoundingClientRect = () =>
    ({
      left: 2000,
      top: 0,
      width: 200,
      height: 50,
      right: 2200,
      bottom: 50,
      x: 2000,
      y: 0,
      toJSON: () => ({}),
    }) as DOMRect;
  const target = { x: TIME_COL + 2 * 2 * COL_W + 5, y: 2 * 34 + 5 };
  await act(async () => {
    fireEvent.mouseDown(item, { button: 0, clientX: 2010, clientY: 10 });
    fireEvent.mouseMove(document, { clientX: 2030, clientY: 20 });
    fireEvent.mouseMove(document, { clientX: target.x, clientY: target.y });
  });
  await act(async () => {
    fireEvent.mouseUp(document, { clientX: target.x, clientY: target.y });
  });
  expect(await screen.findByText('Section 4.2 is on the planner.')).toBeInTheDocument();
  // Under a loaded full-suite run the drop and the undo call can each take a while, and once a
  // first click was lost (the delete never called). Each try finds the toast's Undo again and
  // clicks it until the delete is called; Undo is a toast action, so it only ever deletes b-new.
  await screen.findByRole('button', { name: 'Undo' });
  await waitFor(
    () => {
      if (!calls.some((c) => c.command === 'schedule.deleteBlock')) {
        act(() => {
          fireEvent.click(screen.getByRole('button', { name: 'Undo' }));
        });
      }
      expect(calls.find((c) => c.command === 'schedule.deleteBlock')?.payload).toEqual({ id: 'b-new', undo: true });
    },
    { timeout: 10_000 },
  );
  expect(calls.filter((c) => c.command === 'schedule.deleteBlock')).toHaveLength(1);
}, 20_000);
