import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderAt, signedInGuardian } from '../../test/render';
import { SpeechCard, type SpeechStatus } from './SpeechCard';

const catalog: SpeechStatus['catalog'] = [
  {
    id: 'whisper-tiny.en',
    kind: 'stt',
    label: 'English · tiny (fast, less accurate)',
    file: 'ggml-tiny.en.bin',
    approxBytes: 77_704_715,
    host: 'huggingface.co',
    pinned: true,
    installed: false,
  },
  {
    id: 'whisper-base.en',
    kind: 'stt',
    label: 'English · base (recommended)',
    file: 'ggml-base.en.bin',
    approxBytes: 147_964_211,
    host: 'huggingface.co',
    pinned: true,
    installed: false,
  },
];

const noVoice: SpeechStatus['tts'] = {
  engine: 'Kokoro',
  program: true,
  models: [],
  chosen: null,
  ready: false,
  voices: [],
  voice: null,
};

function status(over: Partial<SpeechStatus> = {}): SpeechStatus {
  return {
    stt: { engine: 'whisper.cpp', program: true, models: [], chosen: null, ready: false },
    tts: noVoice,
    catalog,
    downloading: [],
    canDownload: true,
    canImport: true,
    ...over,
  };
}

const base = { file: 'ggml-base.en.bin', bytes: 147_951_465, sha256: 'abc', label: 'English · base (recommended)' };

test('not set up: the download dialog names the file, its size and host, then downloads by id', async () => {
  const calls = signedInGuardian({
    'speech.status': status({ stt: { engine: 'whisper.cpp', program: false, models: [], chosen: null, ready: false } }),
    'speech.model.download': { started: true },
  });
  const { container } = renderAt(<SpeechCard hosted={false} />);
  expect(await screen.findAllByText('Not set up')).toHaveLength(2);
  expect(screen.getByText('Speech: whisper.cpp')).toBeInTheDocument();
  expect(screen.getByText('narrations, dictation')).toBeInTheDocument();
  expect(screen.getAllByText('✓ Offline')).toHaveLength(2);
  expect(screen.getByText("The speech program isn't installed with this Hearth yet.")).toBeInTheDocument();
  expect(screen.getByText(/HEARTH_SPEECH_WHISPER_BIN/)).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);

  fireEvent.click(screen.getByRole('button', { name: 'Download a speech model' }));
  const dialog = screen.getByRole('dialog', { name: 'Download a speech model' });
  expect(
    within(dialog).getByText(/Hearth downloads ggml-base\.en\.bin \(148 MB\) from huggingface\.co/),
  ).toBeInTheDocument();
  expect(within(dialog).getByText(/exact size and fingerprint \(SHA-256\) of the official/)).toBeInTheDocument();
  expect(within(dialog).queryByText(/can't compare this file with a known fingerprint/)).toBeNull();
  fireEvent.change(within(dialog).getByLabelText('Speech model'), { target: { value: 'whisper-tiny.en' } });
  expect(within(dialog).getByText(/ggml-tiny\.en\.bin \(78 MB\)/)).toBeInTheDocument();
  expect(await axeViolations(dialog)).toEqual([]);
  fireEvent.click(within(dialog).getByRole('button', { name: 'Download' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'speech.model.download')?.payload).toEqual({ id: 'whisper-tiny.en' }),
  );
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
});

test('a model without a pinned fingerprint says it can only be checked as a whisper.cpp model', async () => {
  signedInGuardian({
    'speech.status': status({ catalog: catalog.map((c) => ({ ...c, pinned: c.id !== 'whisper-base.en' })) }),
  });
  renderAt(<SpeechCard hosted={false} />);
  fireEvent.click(await screen.findByRole('button', { name: 'Download a speech model' }));
  const dialog = screen.getByRole('dialog', { name: 'Download a speech model' });
  expect(within(dialog).getByText(/can't compare this file with a known fingerprint yet/)).toBeInTheDocument();
  expect(within(dialog).queryByText(/exact size and fingerprint/)).toBeNull();
  fireEvent.change(within(dialog).getByLabelText('Speech model'), { target: { value: 'whisper-tiny.en' } });
  expect(within(dialog).getByText(/exact size and fingerprint \(SHA-256\) of the official/)).toBeInTheDocument();
  expect(within(dialog).queryByText(/can't compare this file/)).toBeNull();
});

test('a download in progress shows a percentage, a failed one says why', async () => {
  signedInGuardian({
    'speech.status': status({
      downloading: [
        { id: 'whisper-base.en', bytes: 74_000_000, total: 148_000_000, error: null },
        { id: 'whisper-tiny.en', bytes: 0, total: 77_700_000, error: 'Downloads are off here' },
      ],
    }),
  });
  const { container } = renderAt(<SpeechCard hosted={false} />);
  expect(await screen.findByText('Downloading English · base: 50%')).toBeInTheDocument();
  expect(screen.getByRole('progressbar', { name: 'Downloading English · base: 50%' })).toHaveAttribute('value', '50');
  expect(screen.getByRole('alert')).toHaveTextContent("The download didn't finish: Downloads are off here");
  expect(await axeViolations(container)).toEqual([]);
});

test('ready: the chosen model, a choice between models, import and remove', async () => {
  const tiny = {
    file: 'ggml-tiny.en.bin',
    bytes: 77_691_713,
    sha256: null,
    label: 'English · tiny (fast, less accurate)',
  };
  const calls = signedInGuardian({
    'speech.status': status({
      stt: { engine: 'whisper.cpp', program: true, models: [base, tiny], chosen: 'ggml-base.en.bin', ready: true },
      catalog: catalog.map((c) => ({ ...c, installed: true })),
    }),
    'speech.configure': status(),
    'speech.model.remove': { ok: true },
    'speech.model.import': { file: 'my.bin', bytes: 64, sha256: 'x', label: 'my.bin' },
  });
  const { container } = renderAt(<SpeechCard hosted={false} />);
  expect(await screen.findByText('Ready · English · base')).toBeInTheDocument();
  expect(screen.queryByText(/isn't installed/)).toBeNull();
  expect(screen.queryByRole('button', { name: 'Download a speech model' })).toBeNull();
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.change(screen.getByLabelText('Speech model'), { target: { value: 'ggml-tiny.en.bin' } });
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'speech.configure')?.payload).toEqual({ sttModel: 'ggml-tiny.en.bin' }),
  );
  fireEvent.click(screen.getByRole('button', { name: 'Remove: English · tiny (fast, less accurate)' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'speech.model.remove')?.payload).toEqual({ file: 'ggml-tiny.en.bin' }),
  );
  fireEvent.click(screen.getByRole('button', { name: 'Use a model file on this computer' }));
  fireEvent.change(screen.getByLabelText('Path to the model file'), { target: { value: ' C:\\models\\my.bin ' } });
  fireEvent.click(screen.getByRole('button', { name: 'Use it' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'speech.model.import')?.payload).toEqual({ path: 'C:\\models\\my.bin' }),
  );
});

test('hosted: speech is the operator’s, so only that is said', async () => {
  signedInGuardian({ 'speech.status': status({ canDownload: false, canImport: false }) });
  const { container } = renderAt(<SpeechCard hosted />);
  expect(await screen.findByText('On this server, speech is set up by the server operator.')).toBeInTheDocument();
  expect(screen.queryByRole('button')).toBeNull();
  expect(screen.queryByText('Not set up')).toBeNull();
  expect(await axeViolations(container)).toEqual([]);
});

afterEach(() => {
  vi.restoreAllMocks();
});

test('the Kokoro row: the voice program, a folder on this computer, the voice and Try it', async () => {
  const voices = [
    { id: 'af_sarah', label: 'American English · Sarah', lang: 'en-US' },
    { id: 'bm_george', label: 'British English · George', lang: 'en-GB' },
  ];
  // Not set up: no program, no folder; the folder import is offered.
  const calls = signedInGuardian({
    'speech.status': status({ tts: { ...noVoice, program: false } }),
    'speech.voice.import': { file: 'kokoro-en-v0_19', bytes: 340_000_000, sha256: null, label: 'kokoro-en-v0_19' },
  });
  const first = renderAt(<SpeechCard hosted={false} />);
  expect(await screen.findByText('Voice: Kokoro')).toBeInTheDocument();
  expect(screen.getByText('read-aloud')).toBeInTheDocument();
  expect(screen.getByText("The voice program isn't installed with this Hearth yet.")).toBeInTheDocument();
  expect(screen.getByText(/HEARTH_SPEECH_TTS_BIN/)).toBeInTheDocument();
  expect(screen.getByText('No Kokoro voice yet.')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Try it' })).toBeNull();
  fireEvent.click(screen.getByRole('button', { name: 'Use a Kokoro folder on this computer' }));
  fireEvent.change(screen.getByLabelText('Path to the Kokoro folder'), {
    target: { value: ' C:\\voices\\kokoro-en-v0_19 ' },
  });
  fireEvent.click(screen.getAllByRole('button', { name: 'Use it' })[0]);
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'speech.voice.import')?.payload).toEqual({
      dir: 'C:\\voices\\kokoro-en-v0_19',
    }),
  );
  expect(await screen.findByText('kokoro-en-v0_19 is ready.')).toBeInTheDocument();
  expect(await axeViolations(first.container)).toEqual([]);
  first.unmount();

  // Ready: the voice select and Try it, which plays what the server read.
  const played: string[] = [];
  vi.spyOn(HTMLMediaElement.prototype, 'play').mockImplementation(function (this: HTMLMediaElement) {
    played.push(this.src);
    return Promise.resolve();
  });
  Object.defineProperty(URL, 'createObjectURL', { configurable: true, writable: true, value: () => 'blob:try' });
  const ready = signedInGuardian({
    'speech.status': status({
      tts: {
        engine: 'Kokoro',
        program: true,
        models: [{ file: 'kokoro-en-v0_19', bytes: 340_000_000, sha256: null, label: 'kokoro-en-v0_19' }],
        chosen: 'kokoro-en-v0_19',
        ready: true,
        voices,
        voice: 'af_sarah',
      },
    }),
    'speech.configure': status(),
    'speech.voice.try': { audio: btoa('RIFF'), mime: 'audio/wav', ms: 1620, voice: 'af_sarah' },
  });
  const { container } = renderAt(<SpeechCard hosted={false} />);
  expect(await screen.findByText('Ready · kokoro-en-v0_19')).toBeInTheDocument();
  expect(screen.queryByText(/voice program isn't installed/)).toBeNull();
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.change(screen.getByLabelText('Voice'), { target: { value: 'bm_george' } });
  await waitFor(() =>
    expect(ready.find((c) => c.command === 'speech.configure')?.payload).toEqual({ ttsVoice: 'bm_george' }),
  );
  fireEvent.click(screen.getByRole('button', { name: 'Try it' }));
  await waitFor(() =>
    expect(ready.find((c) => c.command === 'speech.voice.try')?.payload).toEqual({ voice: 'af_sarah' }),
  );
  await waitFor(() => expect(played).toEqual(['blob:try']));
});
