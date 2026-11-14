import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest';
import { axeViolations } from '../../../test/axe';
import { VIEWPORTS, draft, entry, helperStatus, renderPortal, work } from './fixtures';

// The browser's conversion to a 16 kHz WAV is wav.ts's own test; here it is a stand-in.
vi.mock('../../../lib/speech/wav', async (orig) => ({
  ...(await orig<typeof import('../../../lib/speech/wav')>()),
  toSpeechWav: vi.fn(async () => new Blob(['RIFF'], { type: 'audio/wav' })),
  blobToBase64: vi.fn(async () => 'UklGRg=='),
}));

class FakeRecorder {
  static isTypeSupported = (m: string) => m === 'audio/webm';
  static last: FakeRecorder | null = null;
  ondataavailable: ((e: { data: Blob }) => void) | null = null;
  onstop: (() => void) | null = null;
  state = 'inactive';
  constructor() {
    FakeRecorder.last = this;
  }
  start() {
    this.state = 'recording';
  }
  stop() {
    this.state = 'inactive';
    this.ondataavailable?.({ data: new Blob(['abc'], { type: 'audio/webm' }) });
    this.onstop?.();
  }
}

function microphone() {
  vi.stubGlobal('MediaRecorder', FakeRecorder);
  Object.defineProperty(navigator, 'mediaDevices', {
    configurable: true,
    value: { getUserMedia: async () => ({ getTracks: () => [{ stop() {} }] }) },
  });
}

beforeEach(() => {
  Object.defineProperty(window, 'isSecureContext', { configurable: true, value: true });
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: undefined });
});

const HEARD = 'The storm came at night.';
const ON = { 'helper.status': helperStatus([entry('dictation', { left: 60 })]) };

describe.each(VIEWPORTS)('dictation on the %s layout', (layout, width, coarse) => {
  test('speak, see the words, and add them to the work only with "Add it"', async () => {
    microphone();
    const { calls, container } = renderPortal(width, coarse, {
      ...ON,
      'helper.dictate': { text: HEARD },
      'submission.saveDraft': { ok: true },
    });
    const speak = await screen.findByRole('button', { name: 'Speak instead of type' });
    expect(container.querySelector(`[data-layout="${layout}"]`)).not.toBeNull();
    expect(speak).toHaveClass('helper-btn');
    fireEvent.click(speak);
    const stop = await screen.findByRole('button', { name: 'Stop' });
    expect(stop).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByText('Listening… 60 seconds left')).toBeInTheDocument();
    fireEvent.click(stop);
    expect(await screen.findByText(`You said: “${HEARD}”`)).toBeInTheDocument();
    expect(calls.find((c) => c.command === 'helper.dictate')?.payload).toEqual({
      audioBase64: 'UklGRg==',
      field: 'typed',
      assignmentId: 'a1',
    });
    const editor = screen.getByRole('textbox', { name: 'Your work' });
    expect(editor).not.toHaveTextContent('storm');
    expect(calls.some((c) => c.command === 'submission.saveDraft')).toBe(false);
    fireEvent.click(screen.getByRole('button', { name: 'Add it' }));
    expect(editor).toHaveTextContent(`My work so far ${HEARD}`);
    await waitFor(() =>
      expect(calls.find((c) => c.command === 'submission.saveDraft')?.payload).toMatchObject({ id: 's1' }),
    );
    expect(String(calls.find((c) => c.command === 'submission.saveDraft')?.payload.textBody)).toContain(HEARD);
    expect(await axeViolations(container)).toEqual([]);
  });

  test('"Try again" records again; nothing is added', async () => {
    microphone();
    const { calls } = renderPortal(width, coarse, { ...ON, 'helper.dictate': { text: HEARD } });
    fireEvent.click(await screen.findByRole('button', { name: 'Speak instead of type' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Stop' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('button', { name: 'Stop' })).toBeInTheDocument();
    expect(calls.some((c) => c.command === 'submission.saveDraft')).toBe(false);
  });

  test('no microphone, or a LAN page that isn’t secure: it says so', async () => {
    vi.stubGlobal('MediaRecorder', undefined);
    renderPortal(width, coarse, ON);
    fireEvent.click(await screen.findByRole('button', { name: 'Speak instead of type' }));
    expect(await screen.findByText("The microphone isn't available here.")).toBeInTheDocument();
    Object.defineProperty(window, 'isSecureContext', { configurable: true, value: false });
    fireEvent.click(screen.getByRole('button', { name: 'Speak instead of type' }));
    expect(await screen.findByText('The microphone needs a secure connection. Ask your parent.')).toBeInTheDocument();
  });

  test('a minute is the most: it stops by itself', async () => {
    microphone();
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { calls } = renderPortal(width, coarse, { ...ON, 'helper.dictate': { text: HEARD } });
    fireEvent.click(await screen.findByRole('button', { name: 'Speak instead of type' }));
    await screen.findByRole('button', { name: 'Stop' });
    await act(async () => {
      vi.advanceTimersByTime(60_000);
    });
    await waitFor(() => expect(calls.some((c) => c.command === 'helper.dictate')).toBe(true));
    expect(FakeRecorder.last?.state).toBe('inactive');
  });
});

test('"Add it" puts a space before the words after work that ends in a letter s', async () => {
  microphone();
  renderPortal(1280, false, {
    ...ON,
    'helper.dictate': { text: HEARD },
    'submission.getOrCreateDraft': draft(work(), { textBody: '<div>I like cats</div>' }),
    'submission.saveDraft': { ok: true },
  });
  fireEvent.click(await screen.findByRole('button', { name: 'Speak instead of type' }));
  fireEvent.click(await screen.findByRole('button', { name: 'Stop' }));
  fireEvent.click(await screen.findByRole('button', { name: 'Add it' }));
  expect(screen.getByRole('textbox', { name: 'Your work' })).toHaveTextContent(`I like cats ${HEARD}`);
});

test('no dictation when it is off, or speech-to-text isn’t set up here', async () => {
  renderPortal(1280, false, { 'helper.status': helperStatus([]) });
  expect(await screen.findByRole('textbox', { name: 'Your work' })).toBeInTheDocument();
  await waitFor(() => expect(screen.queryByRole('button', { name: 'Speak instead of type' })).toBeNull());
});
