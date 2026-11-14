import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { fixtures, renderRoutes, signedInGuardian } from '../../test/render';
import { AssessmentsPage, type ExternalResult } from './AssessmentsPage';

afterEach(() => vi.restoreAllMocks());

const routes = [{ path: '/assessments', element: <AssessmentsPage /> }];

const result = (id: string, takenOn: string, scaleScore: number): ExternalResult => ({
  id,
  studentId: 'eli',
  testName: 'MAP Growth',
  subject: 'Math',
  takenOn,
  scaleScore,
  percentile: 62,
  notes: '',
  attachments: id === 'r1' ? 1 : 0,
});

test('charts results, lists them newest first, records and deletes', async () => {
  const calls = signedInGuardian({
    'student.list': fixtures.students,
    'result.list': [result('r1', '2025-09-15', 205), result('r2', '2026-05-01', 214)],
    'result.create': result('r3', '2026-11-01', 220),
    'result.delete': { ok: true },
  });
  const { container } = renderRoutes(routes, '/assessments?student=eli');
  expect(await screen.findByRole('img', { name: /Scale scores over time, 2 results/ })).toBeInTheDocument();
  expect(container.querySelectorAll('circle')).toHaveLength(2);
  const rows = screen.getAllByRole('row');
  expect(rows[1]).toHaveTextContent('MAP Growth · Math214');
  expect(rows[2]).toHaveTextContent('1 file');
  fireEvent.change(screen.getByLabelText('Test'), { target: { value: 'MAP Growth' } });
  fireEvent.change(screen.getByLabelText('Date taken'), { target: { value: '2026-11-01' } });
  fireEvent.change(screen.getByLabelText('Scale score'), { target: { value: '220' } });
  fireEvent.click(screen.getByRole('button', { name: 'Save result' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'result.create',
      payload: expect.objectContaining({
        studentId: 'eli',
        testName: 'MAP Growth',
        takenOn: '2026-11-01',
        scaleScore: 220,
      }),
    }),
  );
  fireEvent.click(screen.getByRole('button', { name: 'Delete MAP Growth 2025-09-15' }));
  await waitFor(() => expect(calls).toContainEqual({ command: 'result.delete', payload: { id: 'r1' } }));
  expect(await axeViolations(container)).toEqual([]);
});

test('an empty record shows prompts instead of a chart', async () => {
  signedInGuardian({ 'student.list': fixtures.students, 'result.list': [] });
  renderRoutes(routes, '/assessments');
  expect(await screen.findByText('No results recorded yet.')).toBeInTheDocument();
  expect(screen.getByText('No scale scores yet. Record a result to start the chart.')).toBeInTheDocument();
});

test('"Explain (AI)" on a result row asks for a draft about that result', async () => {
  const unscored: ExternalResult = { ...result('r3', '2026-06-01', 0), scaleScore: null, percentile: null };
  const rows = [result('r1', '2025-09-15', 205), result('r2', '2026-05-01', 214), unscored];
  const off = signedInGuardian({
    'student.list': fixtures.students,
    'result.list': rows,
    'ai.features': { features: [], inbox: true },
  });
  const first = renderRoutes(routes, '/assessments?student=eli');
  await screen.findByRole('button', { name: 'Delete MAP Growth 2025-09-15' });
  expect(screen.queryByRole('button', { name: 'Explain (AI)' })).toBeNull();
  expect(off.some((c) => c.command === 'ai.run')).toBe(false);
  first.unmount();

  const calls = signedInGuardian({
    'student.list': fixtures.students,
    'result.list': rows,
    'ai.features': { features: [{ key: 'placement_explainer', label: 'Placement explainer' }], inbox: true },
    'ai.run': { runId: 'r1' },
    'ai.run.poll': {
      seq: 1,
      done: true,
      result: { draftIds: ['d1'], summary: 'About: MAP Growth · Math, May 1, 2026', status: 'pending' },
      error: null,
    },
  });
  const { container } = renderRoutes(routes, '/assessments?student=eli');
  const row = (name: string) =>
    screen.getByRole('button', { name: `Delete MAP Growth ${name}` }).closest('tr') as HTMLElement;
  await screen.findAllByRole('button', { name: 'Explain (AI)' });
  expect(within(row('2025-09-15')).getByRole('button', { name: 'Explain (AI)' })).toBeInTheDocument();
  expect(within(row('2026-06-01')).queryByRole('button', { name: 'Explain (AI)' })).toBeNull();
  fireEvent.click(within(row('2026-05-01')).getByRole('button', { name: 'Explain (AI)' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'placement_explainer', input: { resultId: 'r2' } },
    }),
  );
  expect(calls.some((c) => c.command === 'result.delete' || c.command === 'result.create')).toBe(false);
  expect(await axeViolations(container)).toEqual([]);
});
