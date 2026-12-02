import { fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest';
import { ApiError } from '../../api/call';
import { axeViolations } from '../../test/axe';
import { mockApi, renderRoutes, studentStatus } from '../../test/render';
import { occ } from '../week/fixtures';
import { StudentShell } from './StudentShell';
import { StudentToday } from './StudentToday';
import { currentBlock } from './YoungToday';

// The browser's conversion to a 16 kHz WAV is wav.ts's own test; here it is a stand-in.
vi.mock('../../lib/speech/wav', async (orig) => ({
  ...(await orig<typeof import('../../lib/speech/wav')>()),
  toSpeechWav: vi.fn(async () => new Blob(['RIFF'], { type: 'audio/wav' })),
  blobToBase64: vi.fn(async () => 'UklGRg=='),
}));

const routes = [
  { path: '/student', element: <StudentShell />, children: [{ path: 'today', element: <StudentToday /> }] },
];

beforeEach(() => {
  // StudentTablet mockup viewport.
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1180 });
  Object.defineProperty(window, 'innerHeight', { configurable: true, value: 820 });
});
afterEach(() => vi.unstubAllGlobals());

const blocks = [
  occ({
    blockId: 'read',
    start: '2026-11-12T14:00:00Z',
    durationMin: 30,
    title: 'Read-aloud',
    together: true,
    status: 'done',
  }),
  occ({
    blockId: 'math',
    start: '2026-11-12T14:30:00Z',
    title: 'Math with a grown-up',
    studentIds: ['june'],
    status: 'now',
    assignmentId: 'a1',
  }),
  occ({ blockId: 'art', start: '2026-11-12T16:00:00Z', title: 'Drawing', studentIds: ['june'] }),
];
const assignment = {
  id: 'a1',
  courseId: 'c1',
  studentId: 'june',
  lessonId: null,
  templateKey: null,
  title: 'Math with a grown-up',
  steps: [
    { id: 's1', label: 'Read the comic pages together' },
    { id: 's2', label: 'Do practice pages 34 to 37' },
  ],
  answerMode: 'photo',
  gradingMode: 'parent',
  category: null,
  pointsPossible: null,
  dueDate: '2026-11-12',
  status: 'todo',
  items: [],
  courseTitle: 'Math 1',
};
const story = {
  id: 'r1',
  studentId: 'june',
  bookId: 'b1',
  status: 'reading',
  startedOn: '2026-11-01',
  finishedOn: null,
  rating: null,
  readTogether: true,
  book: {
    id: 'b1',
    isbn: null,
    title: 'The Tale of Peter Rabbit',
    authors: null,
    publisher: null,
    pages: null,
    kind: 'reading',
  },
  minutes: 0,
  pagesRead: 0,
  chaptersRead: 0,
  daysToFinish: null,
  sessions: [],
};

test('current block is the one now, else the first not done', () => {
  expect(currentBlock(blocks)?.blockId).toBe('math');
  expect(
    currentBlock(
      blocks.map((b) => ({ ...b, status: b.blockId === 'math' ? 'done' : b.status })),
      0,
    )?.blockId,
  ).toBe('art');
});

test('younger student: big tiles, steps read aloud, I did it turns the work in', async () => {
  const spoken: { text: string; voice?: string }[] = [];
  // One cloud voice (the device's default) and one on-device voice: only the on-device one reads.
  vi.stubGlobal('speechSynthesis', {
    cancel() {},
    getVoices: () => [
      { localService: false, lang: 'en-US', default: true, name: 'Google US English' },
      { localService: true, lang: 'en-US', default: false, name: 'Local' },
    ],
    speak: (u: { text: string; voice?: { name: string } }) => spoken.push({ text: u.text, voice: u.voice?.name }),
  });
  vi.stubGlobal(
    'SpeechSynthesisUtterance',
    class {
      text: string;
      constructor(text: string) {
        this.text = text;
      }
    },
  );
  const calls = mockApi({
    'auth.status': studentStatus('june'),
    'speech.available': { read: false, listen: false },
    'schedule.listRange': blocks,
    'schedule.setStatus': { ok: true },
    'assignment.list': [assignment],
    'reading.list': [story],
    'submission.getOrCreateDraft': { id: 'sub1' },
    'submission.submit': { ok: true },
  });
  const { container } = renderRoutes(routes, '/student/today');
  expect(await screen.findByText('Hi, June!')).toBeInTheDocument();
  expect(container.querySelector('[data-layout="young"]')).not.toBeNull();
  // The header avatar is the way to About me (UI_SPEC_ADDENDUM_2 §6).
  expect(screen.getByRole('link', { name: 'About me' })).toHaveAttribute('href', '/student/me');
  expect(await screen.findByText(/1 of 3 done today/)).toBeInTheDocument();
  expect(await screen.findByText('Do practice pages 34 to 37')).toBeInTheDocument();
  expect(screen.getByText('Math 1')).toBeInTheDocument();

  fireEvent.click(screen.getByRole('button', { name: 'Hear it: today’s plan' }));
  expect(spoken[0].text).toContain('2. Do practice pages 34 to 37');
  expect(spoken[0].voice).toBe('Local');
  expect(calls.some((c) => c.command === 'speech.speak')).toBe(false);
  // While it reads, the same button stops it.
  fireEvent.click(screen.getByRole('button', { name: 'Stop reading' }));
  expect(screen.getByRole('button', { name: 'Hear it: today’s plan' })).toHaveTextContent('Hear it');

  fireEvent.click(screen.getByRole('button', { name: /Drawing/ }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'schedule.setStatus')?.payload).toMatchObject({
      blockId: 'art',
      status: 'done',
    }),
  );

  fireEvent.click(screen.getByRole('button', { name: 'I did it' }));
  await waitFor(() => expect(calls.find((c) => c.command === 'submission.submit')?.payload).toEqual({ id: 'sub1' }));
  expect(await screen.findByRole('button', { name: 'Great job!' })).toBeInTheDocument();
  expect(screen.getByText('Take a photo')).toBeInTheDocument();
  expect(screen.getByText('The Tale of Peter Rabbit', { selector: '.ttl' })).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});

test('younger student: Hear it says so when this device has no on-device voice', async () => {
  const spoken: string[] = [];
  vi.stubGlobal('speechSynthesis', {
    cancel() {},
    getVoices: () => [{ localService: false, lang: 'en-US', default: true, name: 'Google US English' }],
    speak: (u: { text: string }) => spoken.push(u.text),
  });
  vi.stubGlobal(
    'SpeechSynthesisUtterance',
    class {
      text: string;
      constructor(text: string) {
        this.text = text;
      }
    },
  );
  mockApi({
    'auth.status': studentStatus('june'),
    'speech.available': { read: false, listen: false },
    'schedule.listRange': blocks,
    'assignment.list': [assignment],
    'reading.list': [story],
  });
  renderRoutes(routes, '/student/today');
  // The button is always there (StudentTablet mockup); a cloud voice is never used.
  fireEvent.click(await screen.findByRole('button', { name: 'Hear it: today’s plan' }));
  expect(await screen.findByText('This device can’t read aloud.')).toBeInTheDocument();
  expect(spoken).toEqual([]);
});

test('younger student: "What\'s this word?" with Read-aloud on; the meaning shows big and is read aloud', async () => {
  const spoken: string[] = [];
  vi.stubGlobal('speechSynthesis', {
    cancel() {},
    getVoices: () => [{ localService: true, lang: 'en-US', default: true, name: 'Local' }],
    speak: (u: { text: string }) => spoken.push(u.text),
  });
  vi.stubGlobal(
    'SpeechSynthesisUtterance',
    class {
      text: string;
      constructor(text: string) {
        this.text = text;
      }
    },
  );
  const calls = mockApi({
    'auth.status': studentStatus('june'),
    'speech.available': { read: false, listen: false },
    'helper.status': { helpers: [{ key: 'word_help', on: true, why: null, left: 40 }], assessment: false },
    'helper.wordHelp': {
      word: 'practice',
      meaning: 'Doing something again and again to get better at it.',
      example: 'I practice piano every day.',
      message: null,
      sessionId: 'w1',
      turn: 2,
    },
    'schedule.listRange': blocks,
    'assignment.list': [assignment],
    'reading.list': [story],
  });
  const { container } = renderRoutes(routes, '/student/today');
  const step = await screen.findByText('Do practice pages 34 to 37');
  const word = await screen.findByRole('button', { name: "What's this word?" });
  expect(word).toHaveClass('young-btn');
  fireEvent.click(word);
  expect(word).toHaveAttribute('aria-pressed', 'true');
  const node = step.firstChild as Text;
  (document as { caretRangeFromPoint?: unknown }).caretRangeFromPoint = () => {
    const r = document.createRange();
    r.setStart(node, 5);
    return r;
  };
  fireEvent.click(step, { clientX: 5, clientY: 5 });
  const bubble = await screen.findByRole('region', { name: '“practice”' });
  expect(bubble).toHaveClass('young-bubble');
  expect(calls.find((c) => c.command === 'helper.wordHelp')?.payload).toEqual({
    word: 'practice',
    from: 'page',
    sentence: 'Do practice pages 34 to 37',
    assignmentId: 'a1',
  });
  expect(screen.getByText('Doing something again and again to get better at it.')).toBeInTheDocument();
  await waitFor(() =>
    expect(spoken.at(-1)).toBe('Doing something again and again to get better at it. I practice piano every day.'),
  );
  expect(screen.getByRole('button', { name: 'Hear what “practice” means' })).toBeInTheDocument();
  delete (document as { caretRangeFromPoint?: unknown }).caretRangeFromPoint;
  expect(await axeViolations(container)).toEqual([]);
});

test('younger student: no word help when Read-aloud is off, and Hear it still works', async () => {
  const spoken: string[] = [];
  vi.stubGlobal('speechSynthesis', {
    cancel() {},
    getVoices: () => [{ localService: true, lang: 'en-US', default: true, name: 'Local' }],
    speak: (u: { text: string }) => spoken.push(u.text),
  });
  vi.stubGlobal(
    'SpeechSynthesisUtterance',
    class {
      text: string;
      constructor(text: string) {
        this.text = text;
      }
    },
  );
  mockApi({
    'auth.status': studentStatus('june'),
    'speech.available': { read: false, listen: false },
    'helper.status': { helpers: [], assessment: false },
    'schedule.listRange': blocks,
    'assignment.list': [assignment],
    'reading.list': [story],
  });
  renderRoutes(routes, '/student/today');
  expect(await screen.findByText('Do practice pages 34 to 37')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: "What's this word?" })).toBeNull();
  fireEvent.click(screen.getByRole('button', { name: 'Hear it: today’s plan' }));
  expect(spoken[0]).toContain('Do practice pages 34 to 37');
});

class FakeRecorder {
  static isTypeSupported = (m: string) => m === 'audio/webm';
  ondataavailable: ((e: { data: Blob }) => void) | null = null;
  onstop: (() => void) | null = null;
  state = 'inactive';
  start() {
    this.state = 'recording';
  }
  stop() {
    this.state = 'inactive';
    this.ondataavailable?.({ data: new Blob(['abc'], { type: 'audio/webm' }) });
    this.onstop?.();
  }
}

const story_ = { ...assignment, answerMode: 'typed', title: 'Write about the storm', steps: [] };
const writeBlocks = blocks.map((b) => (b.blockId === 'math' ? { ...b, title: 'Write about the storm' } : b));
const dictationOn = { helpers: [{ key: 'dictation', on: true, why: null, left: 60 }], assessment: false };

describe('younger student: dictation (gate 25)', () => {
  beforeEach(() => {
    Object.defineProperty(window, 'isSecureContext', { configurable: true, value: true });
    vi.stubGlobal('MediaRecorder', FakeRecorder);
    Object.defineProperty(navigator, 'mediaDevices', {
      configurable: true,
      value: { getUserMedia: async () => ({ getTracks: () => [{ stop() {} }] }) },
    });
  });
  afterEach(() => {
    Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: undefined });
  });

  test('"Speak instead of type" on typed work; "Add it" saves the words to her draft', async () => {
    const calls = mockApi({
      'auth.status': studentStatus('june'),
      'speech.available': { read: false, listen: true },
      'helper.status': dictationOn,
      'helper.dictate': { text: 'The storm came at night.' },
      'schedule.listRange': writeBlocks,
      'assignment.list': [story_],
      'reading.list': [],
      'submission.getOrCreateDraft': { id: 'sub1', textBody: '<p>It was windy.</p>' },
      'submission.saveDraft': { ok: true },
    });
    const { container } = renderRoutes(routes, '/student/today');
    const speak = await screen.findByRole('button', { name: 'Speak instead of type' });
    expect(container.querySelector('[data-layout="young"]')).not.toBeNull();
    // The young layout's 56 px rule (helpers.css) applies to it.
    expect(speak).toHaveClass('helper-btn');
    expect(speak.closest('.student-app.young')).not.toBeNull();
    // Asked about this work, so the gate sees a test, "off here" or turned-in work.
    expect(calls.find((c) => c.command === 'helper.status' && c.payload?.assignmentId === 'a1')).toBeDefined();
    fireEvent.click(speak);
    fireEvent.click(await screen.findByRole('button', { name: 'Stop' }));
    expect(await screen.findByText('You said: “The storm came at night.”')).toBeInTheDocument();
    expect(calls.find((c) => c.command === 'helper.dictate')?.payload).toEqual({
      audioBase64: 'UklGRg==',
      field: 'typed',
      assignmentId: 'a1',
    });
    expect(calls.some((c) => c.command === 'submission.saveDraft')).toBe(false);
    fireEvent.click(screen.getByRole('button', { name: 'Add it' }));
    await waitFor(() =>
      expect(calls.find((c) => c.command === 'submission.saveDraft')?.payload).toEqual({
        id: 'sub1',
        textBody: '<p>It was windy.</p> The storm came at night.',
      }),
    );
    expect(await screen.findByText('Added to your work!')).toBeInTheDocument();
    expect(await axeViolations(container)).toEqual([]);

    // Recording again clears the earlier "added" line, so new words never look already saved.
    fireEvent.click(screen.getByRole('button', { name: 'Speak instead of type' }));
    expect(await screen.findByRole('button', { name: 'Stop' })).toBeInTheDocument();
    expect(screen.queryByText('Added to your work!')).toBeNull();
  });

  test('words with < and & are saved as text, not markup', async () => {
    const calls = mockApi({
      'auth.status': studentStatus('june'),
      'speech.available': { read: false, listen: true },
      'helper.status': dictationOn,
      'helper.dictate': { text: 'a < b & c' },
      'schedule.listRange': writeBlocks,
      'assignment.list': [story_],
      'reading.list': [],
      'submission.getOrCreateDraft': { id: 'sub1', textBody: '' },
      'submission.saveDraft': { ok: true },
    });
    renderRoutes(routes, '/student/today');
    fireEvent.click(await screen.findByRole('button', { name: 'Speak instead of type' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Stop' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Add it' }));
    await waitFor(() =>
      expect(String(calls.find((c) => c.command === 'submission.saveDraft')?.payload?.textBody)).toContain(
        'a &lt; b &amp; c',
      ),
    );
  });

  test('a failed save keeps her words on screen with the error, and never says "added"', async () => {
    let fail = true;
    const calls = mockApi({
      'auth.status': studentStatus('june'),
      'speech.available': { read: false, listen: true },
      'helper.status': dictationOn,
      'helper.dictate': { text: 'The storm came at night.' },
      'schedule.listRange': writeBlocks,
      'assignment.list': [story_],
      'reading.list': [],
      'submission.getOrCreateDraft': { id: 'sub1', textBody: '' },
      'submission.saveDraft': () =>
        fail ? new ApiError('conflict', 'This work is already turned in', 409) : { ok: true },
    });
    renderRoutes(routes, '/student/today');
    fireEvent.click(await screen.findByRole('button', { name: 'Speak instead of type' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Stop' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Add it' }));
    expect(await screen.findByText('This work is already turned in')).toBeInTheDocument();
    expect(screen.getByText('You said: “The storm came at night.”')).toBeInTheDocument();
    expect(screen.queryByText('Added to your work!')).toBeNull();
    // She can press "Add it" again without saying it again.
    fail = false;
    fireEvent.click(screen.getByRole('button', { name: 'Add it' }));
    expect(await screen.findByText('Added to your work!')).toBeInTheDocument();
    expect(screen.queryByText('You said: “The storm came at night.”')).toBeNull();
    expect(calls.filter((c) => c.command === 'submission.saveDraft')).toHaveLength(2);
  });

  test.each(['submitted', 'graded'])('no dictation on typed work that is %s', async (status) => {
    mockApi({
      'auth.status': studentStatus('june'),
      'speech.available': { read: false, listen: true },
      'helper.status': dictationOn,
      'schedule.listRange': writeBlocks,
      'assignment.list': [{ ...story_, status }],
      'reading.list': [],
    });
    renderRoutes(routes, '/student/today');
    expect(await screen.findByText('Math 1')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Speak instead of type' })).toBeNull();
  });

  test('no dictation when the gate says it is off here (a test)', async () => {
    const calls = mockApi({
      'auth.status': studentStatus('june'),
      'speech.available': { read: false, listen: true },
      'helper.status': { helpers: [{ key: 'dictation', on: false, why: 'assessment', left: 60 }], assessment: true },
      'schedule.listRange': writeBlocks,
      'assignment.list': [story_],
      'reading.list': [],
    });
    renderRoutes(routes, '/student/today');
    expect(await screen.findByText('Math 1')).toBeInTheDocument();
    await waitFor(() =>
      expect(calls.some((c) => c.command === 'helper.status' && c.payload?.assignmentId === 'a1')).toBe(true),
    );
    expect(screen.queryByRole('button', { name: 'Speak instead of type' })).toBeNull();
  });

  test('no dictation when it is off, or when the work is not typed', async () => {
    mockApi({
      'auth.status': studentStatus('june'),
      'speech.available': { read: false, listen: false },
      'helper.status': { helpers: [], assessment: false },
      'schedule.listRange': writeBlocks,
      'assignment.list': [story_],
      'reading.list': [],
    });
    const off = renderRoutes(routes, '/student/today');
    expect(await screen.findByRole('heading', { name: 'Write about the storm' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'I did it' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Speak instead of type' })).toBeNull();
    off.unmount();

    // Dictation on, but this is photo work: there is nothing typed to add the words to.
    mockApi({
      'auth.status': studentStatus('june'),
      'speech.available': { read: false, listen: true },
      'helper.status': dictationOn,
      'schedule.listRange': blocks,
      'assignment.list': [assignment],
      'reading.list': [],
    });
    renderRoutes(routes, '/student/today');
    expect(await screen.findByText('Do practice pages 34 to 37')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Speak instead of type' })).toBeNull();
  });
});
