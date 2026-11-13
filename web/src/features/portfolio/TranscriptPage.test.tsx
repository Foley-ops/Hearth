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
