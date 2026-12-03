import { fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { fixtures, renderRoutes, signedInGuardian } from '../../test/render';
import type { AttemptView } from '../student/StudentAssessment';
import { AssessmentsPage } from './AssessmentsPage';
import { AssessmentReportPage } from './Checks';

afterEach(() => vi.restoreAllMocks());

const attempt: AttemptView = {
  id: 'at1',
  assessmentId: 'a1',
  title: 'Sample Math Check',
  studentId: 'eli',
  status: 'awaiting_scoring',
  currentSection: 's2',
  path: [{ section: 's1', passed: true, correct: 4, of: 5, earned: 4, possible: 5 }],
  demo: true,
  notice: null,
  startedAt: '2026-11-12T15:00:00Z',
  finishedAt: null,
};

const report = {
  attempt,
  subject: 'math',
  authors: ['Hearth'],
  placement: null,
  placementSection: null,
  skills: [
    { skillId: 'count', name: 'Count to 20', earned: 4, possible: 5, status: 'secure' },
    { skillId: 'explain', name: 'Explain your thinking', earned: 0, possible: 0, status: 'not_reached' },
  ],
  sectionTitles: [
    ['s1', 'Counting'],
    ['s2', 'Adding'],
  ],
  pending: [
    {
      itemId: 's2-q3',
      sectionId: 's2',
      kind: 'short_text',
      prompt: 'How did you work out 9 + 6?',
      points: 2,
      rubric: [{ points: 2, description: 'Explains a strategy' }],
      passage: null,
      targetWcpm: null,
      response: { text: 'I made ten' },
    },
  ],
};

test('give a check to a student and see their attempts', async () => {
  const calls = signedInGuardian({
    'result.list': [],
    'assessment.list': [
      {
        id: 'a1',
        packId: 'org.x',
        version: '1.0.0',
        title: 'Sample Math Check',
        subject: 'math',
        status: 'demo',
        notice: null,
        gradeBand: ['K', '2'],
        sections: 3,
        items: 10,
        authors: ['Hearth'],
      },
    ],
    'assessment.attempts': [attempt],
    'assessment.assign': attempt,
  });
  const { container } = renderRoutes([{ path: '/assessments', element: <AssessmentsPage /> }], '/assessments');
  fireEvent.click(await screen.findByRole('button', { name: 'Give to Eli: Sample Math Check' }));
  await waitFor(() =>
    expect(calls).toContainEqual({ command: 'assessment.assign', payload: { assessmentId: 'a1', studentId: 'eli' } }),
  );
  expect(screen.getByRole('link', { name: /Sample Math Check · / })).toHaveAttribute(
    'href',
    '/assessments/attempts/at1',
  );
  expect(screen.getAllByText('Demo only, not for placement').length).toBeGreaterThan(0);
  expect(fixtures.students[0].id).toBe('eli');
  expect(await axeViolations(container)).toEqual([]);
});

test('the report shows skills, the path and scores parent items', async () => {
  const calls = signedInGuardian({
    'assessment.report': report,
    'assessment.score': { ...attempt, status: 'complete' },
  });
  const { container } = renderRoutes(
    [{ path: '/assessments/attempts/:attemptId', element: <AssessmentReportPage /> }],
    '/assessments/attempts/at1',
  );
  expect(await screen.findByText('Count to 20')).toBeInTheDocument();
  expect(screen.getByText('Secure')).toBeInTheDocument();
  expect(screen.getByText('Not reached')).toBeInTheDocument();
  expect(screen.getByText('Counting: passed (4 of 5)')).toBeInTheDocument();
  expect(screen.getByText('I made ten')).toBeInTheDocument();
  fireEvent.change(screen.getByLabelText('Points (out of 2)'), { target: { value: '2' } });
  fireEvent.click(screen.getByRole('button', { name: 'Save score: How did you work out 9 + 6?' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'assessment.score',
      payload: { attemptId: 'at1', itemId: 's2-q3', points: 2 },
    }),
  );
  expect(await axeViolations(container)).toEqual([]);
});

const explainOn = {
  'ai.features': { features: [{ key: 'placement_explainer', label: 'Placement explainer' }], inbox: true },
  'ai.run': { runId: 'r1' },
  'ai.run.poll': {
    seq: 1,
    done: true,
    result: { draftIds: ['d1'], summary: 'About the placement: Sample Math Check', status: 'pending' },
    error: null,
  },
};
const reportRoutes = [{ path: '/assessments/attempts/:attemptId', element: <AssessmentReportPage /> }];
const finished = {
  ...report,
  attempt: { ...attempt, status: 'complete' as const },
  placement: 'Counting is solid',
  pending: [],
};

test('"Explain this placement (AI)" shows on a finished check while the feature is on', async () => {
  // Not finished yet: no button, even with the feature on.
  signedInGuardian({ 'assessment.report': report, ...explainOn });
  const first = renderRoutes(reportRoutes, '/assessments/attempts/at1');
  expect(await screen.findByText('Count to 20')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Explain this placement (AI)' })).toBeNull();
  first.unmount();

  // Finished, feature off: nothing changes on the page.
  signedInGuardian({ 'assessment.report': finished, 'ai.features': { features: [], inbox: true } });
  const off = renderRoutes(reportRoutes, '/assessments/attempts/at1');
  expect(await screen.findByText('Counting is solid')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Explain this placement (AI)' })).toBeNull();
  off.unmount();

  const calls = signedInGuardian({ 'assessment.report': finished, ...explainOn });
  const { container } = renderRoutes(reportRoutes, '/assessments/attempts/at1');
  fireEvent.click(await screen.findByRole('button', { name: 'Explain this placement (AI)' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'placement_explainer', input: { attemptId: 'at1' } },
    }),
  );
  expect(await screen.findByRole('link', { name: 'Open the drafts inbox' })).toBeInTheDocument();
  expect(calls.some((c) => c.command === 'assessment.score')).toBe(false); // the check is untouched
  expect(await axeViolations(container)).toEqual([]);
});

test('a turned-in upload opens from the score form, in the browser and in the desktop app (S387)', async () => {
  const withUpload = {
    ...report,
    pending: [{ ...report.pending[0], response: { attachmentId: 'UP1' } }],
  };
  signedInGuardian({ 'assessment.report': withUpload });
  const web = renderRoutes(reportRoutes, '/assessments/attempts/at1');
  expect(await screen.findByRole('link', { name: 'Open the upload' })).toHaveAttribute('href', '/api/attachment/UP1');
  web.unmount();

  // The desktop app: Tauri's own address form for its file protocol (Windows shown).
  const w = window as unknown as Record<string, unknown>;
  w.__TAURI_INTERNALS__ = {
    convertFileSrc: (path: string, protocol: string) => `http://${protocol}.localhost/${encodeURIComponent(path)}`,
  };
  try {
    signedInGuardian({ 'assessment.report': withUpload });
    renderRoutes(reportRoutes, '/assessments/attempts/at1');
    expect(await screen.findByRole('link', { name: 'Open the upload' })).toHaveAttribute(
      'href',
      'http://hearth-file.localhost/UP1',
    );
  } finally {
    delete w.__TAURI_INTERNALS__;
  }
});
