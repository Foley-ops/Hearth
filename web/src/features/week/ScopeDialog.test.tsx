import { fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { mockApi, renderAt } from '../../test/render';
import { categories, weekOccurrences } from './fixtures';
import { PlannerBoard } from './PlannerBoard';
import { g, mockLayout, TZ } from './testLayout';
import { useScopeDialog } from './ScopeDialog';

beforeEach(() => mockLayout());
afterEach(() => vi.restoreAllMocks());

function Board() {
  const scope = useScopeDialog();
  return (
    <>
      <PlannerBoard
        geometry={g}
        tz={TZ}
        today="2026-11-12"
        occurrences={weekOccurrences}
        categories={categories}
        conflicts={[]}
        rangeKey={['schedule.listRange', {}]}
        requestScope={scope.request}
      />
      {scope.dialog}
    </>
  );
}

function resizeRecurring(container: HTMLElement) {
  const handle = container.querySelector('[data-resize^="weekly"]') as HTMLElement;
  fireEvent.mouseDown(handle, { button: 0, clientY: 0 });
  fireEvent.mouseMove(document, { clientY: 34 });
  fireEvent.mouseUp(document, { clientY: 34 });
}

test.each([
  ['Only this one', 'this'],
  ['This and following', 'following'],
  ['All', 'all'],
])('"%s" moves with scope %s', async (label, scope) => {
  const calls = mockApi({ 'schedule.moveOccurrence': {} });
  const { container } = renderAt(<Board />);
  resizeRecurring(container);
  fireEvent.click(await screen.findByRole('button', { name: label }));
  await waitFor(() => expect(calls.length).toBe(1));
  expect(calls[0].payload).toMatchObject({ blockId: 'weekly', newDuration: 60, scope });
});

test('Cancel restores the block and saves nothing', async () => {
  const calls = mockApi({ 'schedule.moveOccurrence': {} });
  const { container } = renderAt(<Board />);
  resizeRecurring(container);
  expect(await screen.findByRole('dialog', { name: 'Move a repeating block' })).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  expect(calls).toHaveLength(0);
  const block = container.querySelector('[data-block^="weekly"]') as HTMLElement;
  expect(block.style.height).toBe('30px');
});
