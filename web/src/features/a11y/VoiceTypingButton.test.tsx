import { fireEvent, screen, waitFor } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, expect, test, vi } from 'vitest';
import { TextAreaField } from '../../components';
import { axeViolations } from '../../test/axe';
import { renderAt, signedInGuardian } from '../../test/render';
import { A11yProvider, type A11yInfo } from './A11yProvider';
import { adultInfo } from './fixtures';
import { VoiceTypingButton, appendWords } from './VoiceTypingButton';

vi.mock('../../lib/speech/wav', async (orig) => {
  const real = await orig<typeof import('../../lib/speech/wav')>();
  return { ...real, toSpeechWav: async (b: Blob) => b, blobToBase64: async () => 'UklGRg==' };
});

afterEach(() => vi.unstubAllGlobals());

/** A browser with a working microphone. */
function microphone() {
  class FakeRecorder {
    state = 'inactive';
    ondataavailable: ((e: { data: Blob }) => void) | null = null;
    onstop: (() => void) | null = null;
    mimeType = 'audio/webm';
    static isTypeSupported = () => true;
    start() {
      this.state = 'recording';
    }
    stop() {
      this.state = 'inactive';
      this.ondataavailable?.({ data: new Blob(['x'], { type: 'audio/webm' }) });
      this.onstop?.();
    }
  }
  vi.stubGlobal('MediaRecorder', FakeRecorder);
  Object.defineProperty(navigator, 'mediaDevices', {
    configurable: true,
    value: { getUserMedia: async () => ({ getTracks: () => [{ stop() {} }] }) },
  });
  vi.stubGlobal('isSecureContext', true);
}

function Box() {
  const [v, setV] = useState('We read');
  return (
    <main>
      <TextAreaField label="Comment" value={v} onChange={(e) => setV(e.target.value)} />
      <VoiceTypingButton field="comment" onText={(w) => setV((x) => appendWords(x, w))} />
    </main>
  );
}

function view(info: A11yInfo) {
  const calls = signedInGuardian({ 'a11y.get': info, 'a11y.voiceType': { text: 'two chapters today.' } });
  const r = renderAt(
    <A11yProvider>
      <Box />
    </A11yProvider>,
  );
  return { calls, ...r };
}

test('shows only when voice typing is available and the person turned it on', async () => {
  for (const info of [
    adultInfo({ voiceTyping: false }),
    adultInfo(
      { voiceTyping: true },
      { voiceTyping: { featureOn: false, speechReady: true, available: false, on: false } },
    ),
  ]) {
    const { calls, unmount } = view(info);
    await waitFor(() => expect(calls.some((c) => c.command === 'a11y.get')).toBe(true));
    await screen.findByRole('textbox', { name: 'Comment' });
    expect(screen.queryByRole('button', { name: 'Speak instead of typing' })).toBeNull();
    unmount();
  }
});

test('records, sends the WAV and puts the words into the text box', async () => {
  microphone();
  const { calls, container } = view(adultInfo({ voiceTyping: true }));
  const mic = await screen.findByRole('button', { name: 'Speak instead of typing' });
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.click(mic);
  const stop = await screen.findByRole('button', { name: 'Stop' });
  expect(stop).toHaveAttribute('aria-pressed', 'true');
  fireEvent.click(stop);
  await waitFor(() =>
    expect(screen.getByRole('textbox', { name: 'Comment' })).toHaveValue('We read two chapters today.'),
  );
  const sent = calls.find((c) => c.command === 'a11y.voiceType')?.payload;
  expect(sent).toEqual({ audioBase64: 'UklGRg==', field: 'comment' });
  expect(await axeViolations(container)).toEqual([]);
});

test('without a secure connection it says so instead of failing quietly', async () => {
  microphone();
  vi.stubGlobal('isSecureContext', false);
  view(adultInfo({ voiceTyping: true }));
  fireEvent.click(await screen.findByRole('button', { name: 'Speak instead of typing' }));
  expect(
    await screen.findByText('The microphone needs a secure (https) connection to this Hearth.'),
  ).toBeInTheDocument();
});

test('appendWords adds after what is there', () => {
  expect(appendWords('', ' hello ')).toBe('hello');
  expect(appendWords('We read  ', 'more')).toBe('We read more');
  expect(appendWords('Keep', '  ')).toBe('Keep');
});
