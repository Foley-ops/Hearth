import { fireEvent, screen, waitFor } from '@testing-library/react';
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
