import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, test, vi } from 'vitest';
import { ApiError } from '../../../api/call';
import { axeViolations } from '../../../test/axe';
import { mockApi, renderRoutes, setViewport, studentStatus, type Handlers } from '../../../test/render';
import type { Assignment } from '../../gradebook/types';
import { AssignmentDetail, type SubmissionDetail } from '../AssignmentDetail';
import { StudentShell } from '../StudentShell';
import type { HelperSession, HintOffer, TutorStatus } from './useTutor';

afterEach(() => vi.unstubAllGlobals());

const assignment: Assignment = {
  id: 'a1',
  courseId: 'm5',
  studentId: 'eli',
  lessonId: null,
  templateKey: 'aops-section',
  title: 'Prealgebra 4.3',
  steps: [],
  answerMode: 'answer',
  gradingMode: 'auto',
  category: 'Practice',
  pointsPossible: 2,
  dueDate: null,
  status: 'in_progress',
  items: [
    { id: 'i1', position: 1, label: '4.3.1', answerMode: 'answer', points: 1 },
    { id: 'i2', position: 2, label: '4.3.2', answerMode: 'answer', points: 1 },
  ],
  courseTitle: 'Math 5',
};

function draft(): SubmissionDetail {
  return {
    id: 's1',
    assignmentId: 'a1',
    studentId: 'eli',
    textBody: null,
    status: 'draft',
    selfCheck: null,
    stepsDone: [],
    answers: [],
    assignment,
  };
}

function offer(extra: Partial<HintOffer> = {}): HintOffer {
  return {
    on: true,
    why: null,
    minutesLeft: 15,
    hintsPerProblem: 3,
    items: [
      { itemId: 'i1', label: '4.3.1', hasKey: true, hintsLeft: 3 },
      { itemId: 'i2', label: '4.3.2', hasKey: true, hintsLeft: 3 },
    ],
    ...extra,
  };
}

function status(hintTutor: HintOffer | null, sessions: HelperSession[] = []): TutorStatus {
  return { hintTutor, writingCoach: null, sessions };
}

function session(extra: Partial<HelperSession> = {}): HelperSession {
  return {
    id: 'ts1',
    feature: 'hint_tutor',
    assignmentId: 'a1',
    onDate: '2026-11-16',
    ended: false,
    turns: [
      { n: 1, who: 'student', text: 'I added the tops', itemId: 'i2', itemLabel: '4.3.2', at: '2026-11-16T15:00:00Z' },
      {
        n: 2,
        who: 'helper',
        text: 'What do the two fractions need before you add them?',
        itemId: 'i2',
        itemLabel: '4.3.2',
        at: '2026-11-16T15:00:02Z',
      },
    ],
    minutesLeft: 14,
    hintsLeft: { i1: 3, i2: 2 },
    ...extra,
  };
}

function renderWork(handlers: Handlers) {
  const calls = mockApi({
    'auth.status': studentStatus('eli'),
    'submission.getOrCreateDraft': draft(),
    'attachment.list': [],
    ...handlers,
  });
  const view = renderRoutes(
    [
      {
        path: '/student',
        element: <StudentShell />,
        children: [{ path: 'work/:assignmentId', element: <AssignmentDetail /> }],
      },
    ],
    '/student/work/a1',
  );
  return { calls, ...view };
}

test('nothing shows when the helper is off', async () => {
  setViewport(1280);
  const { calls } = renderWork({ 'tutor.status': status(null) });
  expect(await screen.findByRole('heading', { name: 'Prealgebra 4.3' })).toBeInTheDocument();
  await waitFor(() => expect(calls.some((c) => c.command === 'tutor.status')).toBe(true));
  expect(screen.queryByRole('columnheader', { name: 'Hint' })).not.toBeInTheDocument();
  expect(screen.queryByText('AI helper')).not.toBeInTheDocument();
  expect(screen.queryByRole('button', { name: /Get a hint/ })).not.toBeInTheDocument();
});

describe.each([
  [1280, false, 'desktop'],
  [820, true, 'tablet'],
])('at %i px (coarse %s)', (width, coarse, layout) => {
  test(`a hint on the ${layout} layout`, async () => {
    setViewport(width, coarse);
    const { calls, container } = renderWork({
      'tutor.status': status(offer()),
      'tutor.ask': session(),
    });
    const button = await screen.findByRole('button', { name: 'Get a hint for 4.3.2' });
    expect(screen.getByRole('columnheader', { name: 'Hint' })).toBeInTheDocument();
    expect(button).toHaveClass('hint-btn');
    fireEvent.click(button);
    const panel = screen.getByRole('region', { name: 'Hints for 4.3.2' });
    expect(within(panel).getByText('AI helper')).toBeVisible();
    expect(within(panel).getByText(/hints, not answers/)).toBeInTheDocument();
    const box = within(panel).getByLabelText('What have you tried?');
    await waitFor(() => expect(box).toHaveFocus());
    fireEvent.change(box, { target: { value: 'I added the tops' } });
    fireEvent.click(within(panel).getByRole('button', { name: 'Ask for a hint' }));
    await waitFor(() => expect(calls.some((c) => c.command === 'tutor.ask')).toBe(true));
    expect(calls.find((c) => c.command === 'tutor.ask')?.payload).toEqual({
      assignmentId: 'a1',
      feature: 'hint_tutor',
      itemId: 'i2',
      message: 'I added the tops',
    });
    const log = await within(panel).findByRole('log', { name: 'Conversation with the AI helper' });
    expect(within(log).getByText('What do the two fractions need before you add them?')).toBeInTheDocument();
    expect(within(log).getByText('You')).toBeInTheDocument();
    expect(within(panel).getByRole('status')).toHaveTextContent('2 hints left for 4.3.2 · 14 minutes left today');
    expect(box).toHaveValue('');
    const app = container.querySelector(`[data-layout="${layout}"]`);
    expect(app).not.toBeNull();
    const aside = container.querySelector('.portal-grid > aside.helper-aside');
    if (layout === 'desktop') {
      expect(aside).not.toBeNull();
      expect(aside?.contains(panel)).toBe(true);
    } else {
      // Under the work: no side column, the panel follows the card.
      expect(aside).toBeNull();
      expect(container.querySelector('.assignment-card + .helper-panel')).toBe(panel);
    }
    expect(await axeViolations(container)).toEqual([]);
    // "I'm done" ends the session and closes the panel.
    calls.length = 0;
    mockApi({
      'auth.status': studentStatus('eli'),
      'submission.getOrCreateDraft': draft(),
      'attachment.list': [],
      'tutor.status': status(offer()),
      'tutor.end': session({ ended: true }),
    });
    fireEvent.click(within(panel).getByRole('button', { name: "I'm done" }));
    await waitFor(() => expect(screen.queryByRole('region', { name: 'Hints for 4.3.2' })).not.toBeInTheDocument());
  });
});

/** `student.css`, read from disk (jsdom applies no stylesheet; the app's types don't include node). */
async function studentCss(): Promise<string> {
  const fs = await import(/* @vite-ignore */ 'node:' + 'fs');
  // Tests run from web/ (`npm --prefix web test`).
  const cwd = (globalThis as unknown as { process: { cwd(): string } }).process.cwd();
  return String(fs.readFileSync(`${cwd}/src/features/student/student.css`));
}

test('touch layouts give the row button a 44 px target', async () => {
  expect(await studentCss()).toMatch(
    /\.student-app:not\(\.desktop\) \.hint-btn \{\s*min-height: 44px;\s*min-width: 44px;/,
  );
});

test('no hints left', async () => {
  setViewport(820, true);
  const { calls } = renderWork({
    'tutor.status': status(
      offer({
        items: [
          { itemId: 'i1', label: '4.3.1', hasKey: true, hintsLeft: 0 },
          { itemId: 'i2', label: '4.3.2', hasKey: true, hintsLeft: 1 },
        ],
      }),
    ),
    'tutor.ask': session({ hintsLeft: { i1: 0, i2: 0 } }),
  });
  const used = await screen.findByRole('button', { name: 'Get a hint for 4.3.1' });
  expect(used).toBeDisabled();
  expect(used).toHaveAttribute('title', "You've used your hints for 4.3.1. Try your best answer, or ask your parent.");
  fireEvent.click(screen.getByRole('button', { name: 'Get a hint for 4.3.2' }));
  const panel = screen.getByRole('region', { name: 'Hints for 4.3.2' });
  expect(within(panel).getByRole('status')).toHaveTextContent('1 hint left for 4.3.2');
  fireEvent.change(within(panel).getByLabelText('What have you tried?'), { target: { value: 'help' } });
  fireEvent.click(within(panel).getByRole('button', { name: 'Ask for a hint' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'tutor.ask')).toBe(true));
  expect(await within(panel).findByText(/You've used your hints for 4.3.2/)).toBeInTheDocument();
  expect(within(panel).getByRole('button', { name: 'Ask for a hint' })).toBeDisabled();
});

test('a problem without an answer from the parent has no hint', async () => {
  setViewport(1280);
  renderWork({
    'tutor.status': status(
      offer({
        items: [
          { itemId: 'i1', label: '4.3.1', hasKey: false, hintsLeft: 3 },
          { itemId: 'i2', label: '4.3.2', hasKey: true, hintsLeft: 3 },
        ],
      }),
    ),
  });
  const none = await screen.findByRole('button', { name: 'Get a hint for 4.3.1' });
  expect(none).toBeDisabled();
  expect(none).toHaveAttribute('title', "The helper can't help with 4.3.1 yet.");
});

test('refusal message shown in the panel, and the words stay', async () => {
  setViewport(1280);
  renderWork({
    'tutor.status': status(offer()),
    'tutor.ask': new ApiError('unavailable', "You've used your helper time for today.", 503),
  });
  fireEvent.click(await screen.findByRole('button', { name: 'Get a hint for 4.3.1' }));
  const panel = screen.getByRole('region', { name: 'Hints for 4.3.1' });
  const box = within(panel).getByLabelText('What have you tried?');
  fireEvent.change(box, { target: { value: 'I tried 3/4' } });
  fireEvent.click(within(panel).getByRole('button', { name: 'Ask for a hint' }));
  expect(await within(panel).findByText("You've used your helper time for today.")).toBeInTheDocument();
  expect(box).toHaveValue('I tried 3/4');
});

test('quiz shows the off line', async () => {
  setViewport(1280);
  const { container } = renderWork({ 'tutor.status': status(offer({ on: false, why: 'test' })) });
  expect(await screen.findByText('The helper is off for quizzes and tests.')).toBeInTheDocument();
  expect(screen.getByText('AI helper')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: /Get a hint/ })).not.toBeInTheDocument();
  expect(screen.queryByRole('columnheader', { name: 'Hint' })).not.toBeInTheDocument();
  expect(container.querySelector('textarea')).toBeNull();
  expect(await axeViolations(container)).toEqual([]);
});
