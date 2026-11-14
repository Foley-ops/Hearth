import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, test, vi } from 'vitest';
import { ApiError } from '../../../api/call';
import { axeViolations } from '../../../test/axe';
import { QUIZ, VIEWPORTS, entry, helperStatus, renderPortal } from './fixtures';
import type { QuizAnswerResult } from './useHelpers';

afterEach(() => vi.unstubAllGlobals());

/** The server's checks: question 0's answer is 1/3 and question 3's is 1/2. */
function answer(p: { index: number; response: string }, answered: number): QuizAnswerResult {
  const key = ['1/3', 'denominator', '3/5', '1/2'][p.index];
  const why = ['Two sixths and one third are the same amount.', '', '', 'One of two equal parts is one half.'][p.index];
  const correct = p.response === key;
  return {
    index: p.index,
    correct,
    answer: key,
    why,
    score: { right: correct ? 1 : 0, answered, total: 4 },
    done: false,
  };
}

const ON = helperStatus([entry('practice_quiz', { minutesLeft: 20, left: 10 })], { quizReady: true });

describe.each(VIEWPORTS)('the practice quiz on the %s layout', (layout, width, coarse) => {
  test('questions first, then each answer and why once checked, and the server’s score', async () => {
    let answered = 0;
    const { calls, container } = renderPortal(width, coarse, {
      'helper.status': ON,
      'helper.quiz.start': QUIZ,
      'helper.quiz.answer': (p: { index: number; response: string }) => answer(p, ++answered),
      'helper.flag': { ok: true },
    });
    const open = await screen.findByRole('button', { name: 'Practice quiz' });
    expect(open).toHaveClass('helper-btn');
    fireEvent.click(open);
    const panel = await screen.findByRole('region', { name: QUIZ.title });
    expect(calls.find((c) => c.command === 'helper.quiz.start')?.payload).toEqual({ assignmentId: 'a1' });
    expect(within(panel).getByText('AI helper')).toBeInTheDocument();
    expect(within(panel).getByText("A short self-check. It isn't graded.")).toBeInTheDocument();
    expect(within(panel).getAllByRole('listitem')).toHaveLength(4);
    // No answer or why is on the page before she checks.
    for (const hidden of ['the same amount', 'equal parts is one half', 'The answer is']) {
      expect(panel.textContent).not.toContain(hidden);
    }
    // Desktop: beside the work; tablet: under it.
    const aside = panel.closest('aside');
    expect(!!aside).toBe(layout === 'desktop');
    // A choice, right.
    const q1 = within(panel).getByRole('group', { name: /two sixths/ });
    const choice = within(q1).getByLabelText('1/3');
    expect(choice.closest('label')).toHaveClass('quiz-choice');
    fireEvent.click(choice);
    fireEvent.click(within(panel).getByRole('button', { name: 'Check question 1' }));
    expect(await within(panel).findByText("That's right!")).toBeInTheDocument();
    expect(within(panel).getByText('Two sixths and one third are the same amount.')).toBeInTheDocument();
    expect(calls.find((c) => c.command === 'helper.quiz.answer')?.payload).toEqual({
      sessionId: 'q1',
      index: 0,
      response: '1/3',
    });
    // A short answer, not quite.
    const box = within(panel).getByLabelText('Your answer to question 4');
    fireEvent.change(box, { target: { value: '2/4' } });
    fireEvent.click(within(panel).getByRole('button', { name: 'Check question 4' }));
    expect(await within(panel).findByText('Not quite. The answer is 1/2.')).toBeInTheDocument();
    expect(box).toBeDisabled();
    expect(within(panel).getByText('0 of 4 right')).toBeInTheDocument();
    fireEvent.click(within(panel).getByRole('button', { name: 'This looks wrong' }));
    await waitFor(() =>
      expect(calls.find((c) => c.command === 'helper.flag')?.payload).toEqual({ sessionId: 'q1', turn: 1 }),
    );
    expect(await within(panel).findByText('Thanks. Your parent will see it.')).toBeInTheDocument();
    expect(await axeViolations(container)).toEqual([]);
  });

  test('a refusal shows the server’s words and can be tried again', async () => {
    let n = 0;
    renderPortal(width, coarse, {
      'helper.status': ON,
      'helper.quiz.start': () =>
        n++ === 0 ? new ApiError('unavailable', "The helper couldn't make a quiz right now.", 503) : QUIZ,
    });
    fireEvent.click(await screen.findByRole('button', { name: 'Practice quiz' }));
    expect(await screen.findByText("The helper couldn't make a quiz right now.")).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Try a new quiz' }));
    expect(await screen.findByRole('region', { name: QUIZ.title })).toBeInTheDocument();
  });

  test('no quiz when it is off, or the work’s part of the book can’t have one', async () => {
    const off = renderPortal(width, coarse, { 'helper.status': helperStatus([]) });
    expect(await screen.findByRole('heading', { name: 'Section 4.3' })).toBeInTheDocument();
    await waitFor(() => expect(off.calls.filter((c) => c.command === 'helper.status').length).toBeGreaterThan(0));
    expect(screen.queryByRole('button', { name: 'Practice quiz' })).toBeNull();
    off.unmount();
    const unready = renderPortal(width, coarse, {
      'helper.status': helperStatus([entry('practice_quiz')], { quizReady: false }),
    });
    expect(await screen.findByRole('heading', { name: 'Section 4.3' })).toBeInTheDocument();
    await waitFor(() => expect(unready.calls.some((c) => c.command === 'helper.status')).toBe(true));
    expect(screen.queryByRole('button', { name: 'Practice quiz' })).toBeNull();
    unready.unmount();
    renderPortal(width, coarse, {
      'helper.status': helperStatus([entry('practice_quiz', { on: false, why: 'offHere' })], { quizReady: true }),
    });
    expect(await screen.findByText('Your parent turned the helper off for this work.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Practice quiz' })).toBeNull();
  });
});
