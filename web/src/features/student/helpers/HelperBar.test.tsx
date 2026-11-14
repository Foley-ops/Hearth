import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, test, vi } from 'vitest';
import { axeViolations } from '../../../test/axe';
import { renderRoutes, setViewport, signedInGuardian } from '../../../test/render';
import { StudentAssessment } from '../StudentAssessment';
import { StudentShell } from '../StudentShell';
import { STEP, VIEWPORTS, deviceVoice, entry, helperStatus, renderPortal } from './fixtures';

afterEach(() => vi.unstubAllGlobals());

// `a11y.get`: the student's own reading options (S355), not an AI call.
const PORTAL_COMMANDS = ['auth.status', 'progress.studentView', 'helper.status', 'a11y.get'];

function delivery(subject: string, readAloud: boolean) {
  return {
    attempt: {
      id: 'x1',
      assessmentId: 'm1',
      title: 'Math check',
      studentId: 'eli',
      status: 'in_progress',
      currentSection: 's1',
      path: [],
      demo: false,
      notice: null,
      startedAt: '2026-11-14T15:00:00Z',
      finishedAt: null,
      subject,
      readAloud,
    },
    section: { id: 's1', title: 'Fractions', number: 1, items: [] },
  };
}

describe.each(VIEWPORTS)('the helper bar on the %s layout', (layout, width, coarse) => {
  test('with every helper off: no helper row, and nothing but helper.status is asked', async () => {
    const { calls, container } = renderPortal(width, coarse, { 'helper.status': helperStatus([]) }, '/student/today', [
      { path: 'today', element: <p>Nothing due today</p> },
    ]);
    expect(await screen.findByText('Nothing due today')).toBeInTheDocument();
    expect(container.querySelector(`[data-layout="${layout}"]`)).not.toBeNull();
    await waitFor(() => expect(calls.some((c) => c.command === 'helper.status')).toBe(true));
    expect(screen.queryByRole('toolbar', { name: 'Reading and AI helpers' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Hear it' })).toBeNull();
    expect(screen.queryByText('AI helper')).toBeNull();
    expect([...new Set(calls.map((c) => c.command))].sort()).toEqual([...PORTAL_COMMANDS].sort());
    expect(await axeViolations(container)).toEqual([]);
  });

  test('Read-aloud on: Hear it reads the page with the on-device voice; Word help is under "AI helper"', async () => {
    const spoken = deviceVoice();
    const { container } = renderPortal(width, coarse, { 'helper.status': helperStatus([entry('word_help')]) });
    const bar = await screen.findByRole('toolbar', { name: 'Reading and AI helpers' });
    expect(container.querySelector(`[data-layout="${layout}"]`)).not.toBeNull();
    // Its own row, under the portal bar, so nothing overflows at 820 px.
    expect(bar.closest('header')).toBeNull();
    const hear = within(bar).getByRole('button', { name: 'Hear it' });
    const word = within(bar).getByRole('button', { name: 'Word help' });
    expect(within(bar).getByText('AI helper')).toBeInTheDocument();
    for (const b of [hear, word]) expect(b).toHaveClass('helper-btn');
    expect(word).toHaveAttribute('aria-pressed', 'false');
    await screen.findByText(STEP);
    fireEvent.click(hear);
    expect(spoken[0]).toContain('Section 4.3.');
    expect(spoken[0]).toContain(STEP);
    expect(spoken[0]).toContain('My work so far');
    expect(spoken[0]).not.toContain('Word help');
    expect(within(bar).getByRole('button', { name: 'Stop reading' })).toBeInTheDocument();
    expect(await axeViolations(container)).toEqual([]);
  });

  test('on an assessment only Hear it shows, and not on a reading check', async () => {
    deviceVoice();
    const status = helperStatus([entry('word_help', { on: false, why: 'assessment' })], { assessment: true });
    const math = renderPortal(
      width,
      coarse,
      { 'helper.status': status, 'assessment.current': delivery('math', true) },
      '/student/assessments/x1',
      [{ path: 'assessments/:attemptId', element: <StudentAssessment /> }],
    );
    expect(await screen.findByRole('heading', { name: 'Math check' })).toBeInTheDocument();
    const bar = await screen.findByRole('toolbar', { name: 'Reading and AI helpers' });
    expect(within(bar).getByRole('button', { name: 'Hear it' })).toBeInTheDocument();
    expect(within(bar).queryByRole('button', { name: 'Word help' })).toBeNull();
    expect(await axeViolations(math.container)).toEqual([]);
    math.unmount();

    renderPortal(
      width,
      coarse,
      { 'helper.status': status, 'assessment.current': delivery('reading', false) },
      '/student/assessments/x1',
      [{ path: 'assessments/:attemptId', element: <StudentAssessment /> }],
    );
    expect(await screen.findByRole('heading', { name: 'Math check' })).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Hear it' })).toBeNull());
  });
});

test('Hear it says so on a device that can’t read aloud', async () => {
  vi.stubGlobal('speechSynthesis', undefined);
  renderPortal(1280, false, { 'helper.status': helperStatus([entry('word_help')]) });
  fireEvent.click(await screen.findByRole('button', { name: 'Hear it' }));
  expect(await screen.findByText('This device can’t read aloud.')).toBeInTheDocument();
});

test('adults never ask for the student helpers', async () => {
  setViewport(1280);
  const calls = signedInGuardian({ 'helper.status': helperStatus([entry('word_help')]) });
  renderRoutes(
    [
      { path: '/student', element: <StudentShell />, children: [{ path: 'today', element: <p>Today</p> }] },
      { path: '/today', element: <p>Guardian today</p> },
    ],
    '/student/today',
  );
  expect(await screen.findByText('Guardian today')).toBeInTheDocument();
  expect(calls.some((c) => c.command === 'helper.status')).toBe(false);
});
