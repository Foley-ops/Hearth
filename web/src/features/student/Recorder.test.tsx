import { fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderAt } from '../../test/render';
import { Recorder } from './Recorder';

class FakeRecorder {
  static isTypeSupported = (m: string) => m === 'audio/mp4';
  ondataavailable: ((e: { data: Blob }) => void) | null = null;
  onstop: (() => void) | null = null;
  opts: { mimeType: string };
  constructor(_stream: unknown, opts: { mimeType: string }) {
    this.opts = opts;
  }
  start() {}
  stop() {
    this.ondataavailable?.({ data: new Blob(['abc'], { type: this.opts.mimeType }) });
    this.onstop?.();
  }
}

afterEach(() => vi.unstubAllGlobals());

test('record, stop, upload as audio/mp4, record again', async () => {
  vi.stubGlobal('MediaRecorder', FakeRecorder);
  Object.defineProperty(navigator, 'mediaDevices', {
    configurable: true,
    value: { getUserMedia: async () => ({ getTracks: () => [{ stop() {} }] }) },
  });
  const fetchMock = vi.fn().mockResolvedValue(new Response('{"id":"a1"}', { status: 200 }));
  vi.stubGlobal('fetch', fetchMock);
  const onDone = vi.fn();
  const { container } = renderAt(<Recorder ownerId="s1" onDone={onDone} />);
  fireEvent.click(screen.getByRole('button', { name: 'Record' }));
  fireEvent.click(await screen.findByRole('button', { name: 'Stop' }));
  await waitFor(() => expect(onDone).toHaveBeenCalled());
  const file = (fetchMock.mock.calls[0][1].body as FormData).get('file') as File;
  expect(file.type).toBe('audio/mp4');
  expect(file.name).toBe('narration.m4a');
  expect(await screen.findByRole('button', { name: 'Record again' })).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});

test('falls back to a file upload without MediaRecorder', () => {
  vi.stubGlobal('MediaRecorder', undefined);
  renderAt(<Recorder ownerId="s1" onDone={() => {}} />);
  expect(screen.getByLabelText('Upload a recording')).toHaveAttribute('accept', 'audio/*');
});
