import { fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderRoutes, signedInGuardian } from '../../test/render';
import { TranscriptPage, type TranscriptEntry } from './TranscriptPage';

afterEach(() => vi.restoreAllMocks());

const e = (id: string, schoolYear: string, title: string, finalGrade: string, credits: number): TranscriptEntry => ({
  id,
  studentId: 'eli',
  courseId: null,
  schoolYear,
  gradeLabel: 'Grade 5',
  title,
  finalGrade,
  credits,
  notes: '',
});

test('years, edits, fill and Build PDF', async () => {
  const calls = signedInGuardian({
    'transcript.list': {
      currentYear: '2026–27',
      entries: [e('a', '2025–26', 'Life Science', 'B+', 0.5), e('b', '2026–27', 'Prealgebra', '92%', 0)],
    },
    'transcript.upsert': e('b', '2026–27', 'Prealgebra', 'A', 1),
    'transcript.fill': [],
    'transcript.pdf': { fileName: 'eli-transcript.pdf', mime: 'application/pdf', dataBase64: 'JVBERg==' },
  });
  vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:x');
  vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {});
  vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
  const { container } = renderRoutes(
    [{ path: '/transcript/:studentId', element: <TranscriptPage /> }],
    '/transcript/eli',
  );
  expect(await screen.findByRole('heading', { name: 'Eli’s transcript' })).toBeInTheDocument();
  expect(screen.getByRole('heading', { name: '2025–26 · Grade 5' })).toBeInTheDocument();
  expect(screen.getByText('Credits this year: 0.5')).toBeInTheDocument();
  const grade = screen.getByLabelText('Final grade for Prealgebra');
  fireEvent.change(grade, { target: { value: 'A' } });
  fireEvent.blur(grade);
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'transcript.upsert',
      payload: expect.objectContaining({ id: 'b', finalGrade: 'A', credits: 0 }),
    }),
  );
  fireEvent.click(screen.getByRole('button', { name: 'Add this year’s courses (2026–27)' }));
  await waitFor(() => expect(calls).toContainEqual({ command: 'transcript.fill', payload: { studentId: 'eli' } }));
  fireEvent.click(screen.getByRole('button', { name: 'Build transcript PDF' }));
  await waitFor(() => expect(calls).toContainEqual({ command: 'transcript.pdf', payload: { studentId: 'eli' } }));
  expect(await axeViolations(container)).toEqual([]);
});

test('course descriptions (AI): hidden when off; when on, it asks for this student and school year', async () => {
  for (const [why, features] of [
    ['off', []],
    ['on', [{ key: 'course_descriptions', label: 'Course descriptions' }]],
  ] as const) {
    const calls = signedInGuardian({
      'transcript.list': { currentYear: '2026–27', entries: [e('b', '2026–27', 'Prealgebra', '92%', 1)] },
      'ai.features': { features, inbox: true },
      'ai.run': { runId: 'run1' },
      'ai.run.poll': {
        seq: 1,
        done: true,
        result: { draftIds: ['d1'], summary: 'Course descriptions: Eli · 2026–27', status: 'pending' },
        error: null,
      },
    });
    const view = renderRoutes([{ path: '/transcript/:studentId', element: <TranscriptPage /> }], '/transcript/eli');
    expect(await screen.findByRole('heading', { name: 'Eli’s transcript' })).toBeInTheDocument();
    await waitFor(() => expect(calls.some((c) => c.command === 'ai.features')).toBe(true));
    if (why === 'off') {
      expect(screen.queryByRole('button', { name: 'Course descriptions (AI)' })).toBeNull();
    } else {
      fireEvent.click(await screen.findByRole('button', { name: 'Course descriptions (AI)' }));
      await waitFor(() =>
        expect(calls).toContainEqual({
          command: 'ai.run',
          payload: { feature: 'course_descriptions', input: { studentId: 'eli', schoolYear: '2026–27' } },
        }),
      );
      expect(await screen.findByText(/Draft ready: Course descriptions: Eli · 2026–27/)).toBeInTheDocument();
      expect(calls.some((c) => c.command === 'transcript.upsert')).toBe(false);
      expect(await axeViolations(view.container)).toEqual([]);
    }
    view.unmount();
  }
});
