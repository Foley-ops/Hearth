import { fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderAt, signedInGuardian } from '../../test/render';
import { VoiceLog, voiceLogDays } from './VoiceLog';

afterEach(() => vi.unstubAllGlobals());

const on = (listen: boolean) => ({
  'ai.features': { features: [{ key: 'voice_logging', label: 'Voice logging', listen }], inbox: true },
  'ai.run': { runId: 'run1' },
  'ai.run.poll': {
    seq: 1,
    done: true,
    result: { draftIds: ['d1', 'd2'], summary: 'Voice log · Saturday, November 14', status: 'pending' },
    error: null,
  },
});

class FakeRecorder {
  static isTypeSupported = (m: string) => m === 'audio/webm';
  state = 'inactive';
  ondataavailable: ((e: { data: Blob }) => void) | null = null;
  onstop: (() => void) | null = null;
  start() {
    this.state = 'recording';
  }
  stop() {
    this.state = 'inactive';
    this.ondataavailable?.({ data: new Blob(['abc'], { type: 'audio/webm' }) });
    this.onstop?.();
  }
}

function stubMic() {
  vi.stubGlobal('MediaRecorder', FakeRecorder);
  Object.defineProperty(navigator, 'mediaDevices', {
    configurable: true,
    value: { getUserMedia: async () => ({ getTracks: () => [{ stop() {} }] }) },
  });
  class Ctx {
    decodeAudioData() {
      return Promise.resolve({
        length: 16_000,
        duration: 1,
        sampleRate: 16_000,
        getChannelData: () => new Float32Array(16_000),
      });
    }
    close() {
      return Promise.resolve();
    }
  }
  class Offline {
    destination = {};
    length: number;
    constructor(_c: number, length: number) {
      this.length = length;
    }
    createBufferSource() {
      return { buffer: null, connect() {}, start() {} };
    }
    startRendering() {
      return Promise.resolve({ getChannelData: () => new Float32Array(this.length).fill(0.25) });
    }
  }
  vi.stubGlobal('AudioContext', Ctx);
  vi.stubGlobal('OfflineAudioContext', Offline);
}

function noMic() {
  Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: undefined });
}

test('hidden when voice logging is off', async () => {
  const calls = signedInGuardian({ 'ai.features': { features: [], inbox: true } });
  renderAt(<VoiceLog today="2026-11-14" />);
  await waitFor(() => expect(calls.some((c) => c.command === 'ai.features')).toBe(true));
  expect(screen.queryByRole('button', { name: 'Log by voice (AI)' })).not.toBeInTheDocument();
});

test('typed words: today and the 14 days before are offered; Make drafts asks with the day and the words', async () => {
  noMic();
  const calls = signedInGuardian(on(true));
  const { baseElement } = renderAt(<VoiceLog today="2026-11-14" />);
  fireEvent.click(await screen.findByRole('button', { name: 'Log by voice (AI)' }));
  expect(await screen.findByRole('dialog', { name: 'What did you do today?' })).toBeInTheDocument();
  const day = screen.getByLabelText('Day') as HTMLSelectElement;
  expect(day.options).toHaveLength(15);
  expect(day.options[0].textContent).toBe('Today');
  expect(day.options[14].value).toBe('2026-10-31');
  // No microphone on this page: typing only.
  expect(screen.queryByRole('button', { name: 'Record' })).not.toBeInTheDocument();
  const go = screen.getByRole('button', { name: 'Make drafts' });
  expect(go).toBeDisabled();
  fireEvent.change(day, { target: { value: '2026-11-12' } });
  fireEvent.change(screen.getByLabelText('Type what you did'), { target: { value: '30 minutes of fractions' } });
  fireEvent.click(go);
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'voice_logging', input: { date: '2026-11-12', text: '30 minutes of fractions' } },
    }),
  );
  expect(await screen.findByText(/Draft ready: Voice log · Saturday, November 14/)).toBeInTheDocument();
  expect(screen.getByText(/not grades, health or behavior notes/)).toBeInTheDocument();
  expect(await axeViolations(baseElement)).toEqual([]);
});

test('the microphone shows only when speech-to-text is ready', async () => {
  stubMic();
  signedInGuardian(on(false));
  renderAt(<VoiceLog today="2026-11-14" />);
  fireEvent.click(await screen.findByRole('button', { name: 'Log by voice (AI)' }));
  await screen.findByRole('dialog');
  expect(screen.queryByRole('button', { name: 'Record' })).not.toBeInTheDocument();
  expect(screen.getByLabelText('Type what you did')).toBeInTheDocument();
});

test('a recording is converted and sent as 16 kHz WAV, never stored', async () => {
  stubMic();
  const calls = signedInGuardian(on(true));
  const { baseElement } = renderAt(<VoiceLog today="2026-11-14" />);
  fireEvent.click(await screen.findByRole('button', { name: 'Log by voice (AI)' }));
  fireEvent.click(await screen.findByRole('button', { name: 'Record' }));
  fireEvent.click(await screen.findByRole('button', { name: 'Stop' }));
  expect(await screen.findByRole('button', { name: 'Record again' })).toBeInTheDocument();
  expect(screen.getByText(/Recorded \d+ s/)).toBeInTheDocument();
  expect(screen.getByText(/turned into text on this Hearth and deleted/)).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Make drafts' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'ai.run')).toBe(true));
  const run = calls.find((c) => c.command === 'ai.run')!;
  expect(run.payload.feature).toBe('voice_logging');
  expect(Object.keys(run.payload.input).sort()).toEqual(['audio', 'date']);
  expect(run.payload.input.date).toBe('2026-11-14');
  expect(atob(run.payload.input.audio).length).toBe(44 + 32_000);
  expect(calls.some((c) => c.command.startsWith('attachment.'))).toBe(false);
  expect(await axeViolations(baseElement)).toEqual([]);
});

test('closing the dialog while recording releases the microphone', async () => {
  stubMic();
  const stopped = vi.fn();
  Object.defineProperty(navigator, 'mediaDevices', {
    configurable: true,
    value: { getUserMedia: async () => ({ getTracks: () => [{ stop: stopped }] }) },
  });
  signedInGuardian(on(true));
  renderAt(<VoiceLog today="2026-11-14" />);
  fireEvent.click(await screen.findByRole('button', { name: 'Log by voice (AI)' }));
  fireEvent.click(await screen.findByRole('button', { name: 'Record' }));
  await screen.findByRole('button', { name: 'Stop' });
  fireEvent.click(screen.getByRole('button', { name: 'Close' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  expect(stopped).toHaveBeenCalled();
});

test('voiceLogDays counts back across a month', () => {
  const d = voiceLogDays('2026-03-02');
  expect(d.map((x) => x.value).slice(0, 4)).toEqual(['2026-03-02', '2026-03-01', '2026-02-28', '2026-02-27']);
  expect(d[1].label).toBe('Sunday, March 1');
});

test('typed words with a behavior note warn before sending, and still make drafts', async () => {
  noMic();
  const calls = signedInGuardian({
    ...on(true),
    'ai.sensitiveCheck': (p: { text: string }) => ({ classes: /meltdown/.test(p.text) ? ['D2'] : [], categories: [] }),
  });
  const { baseElement } = renderAt(<VoiceLog today="2026-11-14" />);
  fireEvent.click(await screen.findByRole('button', { name: 'Log by voice (AI)' }));
  const words = '30 minutes of fractions, then a meltdown';
  const field = await screen.findByLabelText('Type what you did');
  // The note and its (empty) live region are part of the field's description from the start.
  expect(field).toHaveAccessibleDescription(/Say what you did and for how long/);
  expect(screen.getAllByRole('status').some((s) => s.classList.contains('ai-sensitive'))).toBe(true);
  fireEvent.change(field, { target: { value: words } });
  expect(await screen.findByText(/This may include grades or behavior details \(D2\)/)).toBeInTheDocument();
  expect(field).toHaveAccessibleDescription(/This may include grades or behavior details \(D2\)/);
  fireEvent.click(screen.getByRole('button', { name: 'Make drafts' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'voice_logging', input: { date: '2026-11-14', text: words } },
    }),
  );
  expect(await axeViolations(baseElement)).toEqual([]);
});
