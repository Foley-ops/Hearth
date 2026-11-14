/** Test fixtures for the student helpers (S352): Eli's work, `helper.status` answers, and the
 * portal rendered at a viewport. */
import type { ReactElement } from 'react';
import { vi } from 'vitest';
import { mockApi, renderRoutes, setViewport, studentStatus, type Handlers } from '../../../test/render';
import type { Assignment } from '../../gradebook/types';
import { AssignmentDetail, type SubmissionDetail } from '../AssignmentDetail';
import { StudentShell } from '../StudentShell';
import type { HelperEntry, HelperKey, HelperStatus, QuizStart, WordHelpResult } from './useHelpers';

/** Desktop (wide, fine pointer) and tablet (820 px, touch), as `pickLayout` chooses them. */
export const VIEWPORTS: [string, number, boolean][] = [
  ['desktop', 1280, false],
  ['tablet', 820, true],
];

export const STEP = 'Find a fraction of a whole';

export function work(extra: Partial<Assignment> = {}): Assignment {
  return {
    id: 'a1',
    courseId: 'm5',
    studentId: 'eli',
    lessonId: null,
    templateKey: null,
    title: 'Section 4.3',
    steps: [{ id: 's1', label: STEP }],
    answerMode: 'typed',
    gradingMode: 'parent',
    category: 'Practice',
    pointsPossible: null,
    dueDate: null,
    status: 'in_progress',
    items: [],
    courseTitle: 'Math 5',
    ...extra,
  };
}

export function draft(a: Assignment = work(), extra: Partial<SubmissionDetail> = {}): SubmissionDetail {
  return {
    id: 's1',
    assignmentId: a.id,
    studentId: 'eli',
    textBody: '<div>My work so far</div>',
    status: 'draft',
    selfCheck: null,
    stepsDone: [],
    answers: [],
    assignment: a,
    ...extra,
  };
}

export function entry(key: HelperKey, extra: Partial<HelperEntry> = {}): HelperEntry {
  return { key, on: true, why: null, ...extra };
}

export function helperStatus(entries: HelperEntry[], extra: Partial<HelperStatus> = {}): HelperStatus {
  return { helpers: entries, assessment: false, ...extra };
}

export const WORD: WordHelpResult = {
  word: 'fraction',
  meaning: 'A part of a whole, like one slice of a pizza.',
  example: 'I ate a fraction of the cake.',
  message: null,
  sessionId: 'w1',
  turn: 2,
};

export const QUIZ: QuizStart = {
  sessionId: 'q1',
  title: 'Practice quiz · 1.1 Adding fractions',
  turn: 1,
  questions: [
    { index: 0, kind: 'choice', text: 'Which fraction is the same as two sixths?', choices: ['1/3', '1/2', '2/3'] },
    {
      index: 1,
      kind: 'choice',
      text: 'What is the bottom number of a fraction called?',
      choices: ['numerator', 'denominator', 'whole'],
    },
    { index: 2, kind: 'short', text: 'What is 1/5 + 2/5?' },
    { index: 3, kind: 'short', text: 'Write one half as a fraction.' },
  ],
};

/** A device with one on-device voice; returns what it was asked to say. */
export function deviceVoice(): string[] {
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
  return spoken;
}

/** Eli's portal at `path` (default his assignment), at a viewport. */
export function renderPortal(
  width: number,
  coarse: boolean,
  handlers: Handlers,
  path = '/student/work/a1',
  extraRoutes: { path: string; element: ReactElement }[] = [],
) {
  setViewport(width, coarse);
  const calls = mockApi({
    'auth.status': studentStatus('eli'),
    'progress.studentView': { enabled: false },
    'speech.available': { read: false, listen: false },
    'tutor.status': { hintTutor: null, writingCoach: null, sessions: [] },
    'submission.getOrCreateDraft': draft(),
    'attachment.list': [],
    ...handlers,
  });
  const view = renderRoutes(
    [
      {
        path: '/student',
        element: <StudentShell />,
        children: [{ path: 'work/:assignmentId', element: <AssignmentDetail /> }, ...extraRoutes],
      },
    ],
    path,
  );
  return { calls, ...view };
}
