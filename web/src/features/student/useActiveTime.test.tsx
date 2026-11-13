import { act, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { mockApi } from '../../test/render';
import { BEAT_MS, useActiveTime } from './useActiveTime';

function Probe({ id }: { id?: string }) {
  useActiveTime(id);
  return <textarea aria-label="Work" />;
}

let visibility: DocumentVisibilityState = 'visible';

beforeEach(() => {
  vi.useFakeTimers();
  visibility = 'visible';
  vi.spyOn(document, 'visibilityState', 'get').mockImplementation(() => visibility);
});

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const beats = (calls: { command: string }[]) => calls.filter((c) => c.command === 'work.heartbeat').length;

async function wait(ms: number) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
}

test('beats every 30 s while the student is active, and stop when idle for 2 minutes', async () => {
  const calls = mockApi({ 'work.heartbeat': { counted: true } });
  render(<Probe id="a1" />);
  await wait(BEAT_MS);
  expect(beats(calls)).toBe(0); // open, but nothing done yet
  fireEvent.keyDown(window, { key: 'a' });
  await wait(BEAT_MS);
  expect(beats(calls)).toBe(1);
  expect(calls.find((c) => c.command === 'work.heartbeat')?.payload).toEqual({ assignmentId: 'a1' });
  await wait(3 * BEAT_MS); // still within 2 minutes of the key press
  expect(beats(calls)).toBe(4);
  await wait(2 * BEAT_MS); // now idle for more than 2 minutes
  expect(beats(calls)).toBe(4);
  fireEvent.pointerDown(window);
  await wait(BEAT_MS);
  expect(beats(calls)).toBe(5);
});

test('a hidden tab adds nothing, and nothing beats without an assignment or after unmount', async () => {
  const calls = mockApi({ 'work.heartbeat': { counted: true } });
  const { rerender, unmount } = render(<Probe id="a1" />);
  fireEvent.keyDown(window, { key: 'a' });
  visibility = 'hidden';
  await wait(BEAT_MS);
  expect(beats(calls)).toBe(0);
  visibility = 'visible';
  rerender(<Probe />);
  fireEvent.keyDown(window, { key: 'b' });
  await wait(BEAT_MS);
  expect(beats(calls)).toBe(0);
  rerender(<Probe id="a1" />);
  fireEvent.keyDown(window, { key: 'c' });
  unmount();
  await wait(BEAT_MS);
  expect(beats(calls)).toBe(0);
});
