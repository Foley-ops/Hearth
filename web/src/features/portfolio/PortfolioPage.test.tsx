import { fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { fixtures, renderAt, renderRoutes, signedInGuardian } from '../../test/render';
import { PortfolioPage, StarButton } from './PortfolioPage';

afterEach(() => vi.restoreAllMocks());

const routes = [{ path: '/portfolio/:studentId', element: <PortfolioPage /> }];

test('starred samples by term, nudges, remove, and Build PDF', async () => {
  const calls = signedInGuardian({
    'student.list': fixtures.students,
    'term.list': [{ id: 'fall', name: 'Fall term', startDate: '2026-08-17', endDate: '2026-12-18' }],
    'portfolio.list': [
      {
        id: 'p1',
        onDate: '2026-11-09',
        sourceType: 'attachment',
        sourceId: 'f1',
        caption: 'Long division, work shown',
        subjectName: 'Mathematics',
        mime: 'image/jpeg',
        termId: 'fall',
      },
    ],
    'portfolio.nudges': [{ studentId: 'eli', subjectName: 'Writing', count: 1, suggest: 2 }],
    'portfolio.unstar': { ok: true },
    'portfolio.buildPdf': { fileName: 'eli-portfolio.pdf', mime: 'application/pdf', dataBase64: 'JVBERg==' },
  });
  const created = vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:x');
  vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {});
  const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
  const { container } = renderRoutes(routes, '/portfolio/eli');
  expect(await screen.findByRole('heading', { name: 'Eli’s portfolio' })).toBeInTheDocument();
  expect(await screen.findByRole('img', { name: 'Long division, work shown' })).toHaveAttribute(
    'src',
    '/api/attachment/f1',
  );
  expect(screen.getByText('Writing: 1 saved this month. Add 2 or so.')).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);

  fireEvent.change(screen.getByLabelText('Term'), { target: { value: 'fall' } });
  await waitFor(() =>
    expect(
      calls.some((c) => c.command === 'portfolio.list' && (c.payload as { termId?: string }).termId === 'fall'),
    ).toBe(true),
  );
  fireEvent.click(screen.getByLabelText('Include grades'));
  fireEvent.click(screen.getByRole('button', { name: 'Build PDF' }));
  await waitFor(() => expect(click).toHaveBeenCalled());
  expect(calls.find((c) => c.command === 'portfolio.buildPdf')?.payload).toEqual({
    studentId: 'eli',
    includeGrades: true,
    termId: 'fall',
  });
  expect(created).toHaveBeenCalled();

  fireEvent.click(screen.getByRole('button', { name: 'Remove Long division, work shown from the portfolio' }));
  await waitFor(() => expect(calls.find((c) => c.command === 'portfolio.unstar')?.payload).toEqual({ id: 'p1' }));
});

test('star a submission from review', async () => {
  const calls = signedInGuardian({ 'portfolio.star': { id: 'p9' } });
  renderAt(<StarButton studentId="eli" sourceType="submission" sourceId="s1" />);
  fireEvent.click(screen.getByRole('button', { name: 'Star to portfolio' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'portfolio.star')?.payload).toEqual({
      studentId: 'eli',
      sourceType: 'submission',
      sourceId: 's1',
    }),
  );
  expect(await screen.findByRole('button', { name: 'In portfolio' })).toHaveAttribute('aria-pressed', 'true');
});

test('progress charts can be added to the portfolio PDF', async () => {
  const calls = signedInGuardian({
    'term.list': [],
    'portfolio.list': [],
    'portfolio.nudges': [],
    'portfolio.buildPdf': { fileName: 'eli.pdf', mime: 'application/pdf', dataBase64: 'JVBERg==' },
  });
  const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => undefined);
  vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: vi.fn(() => 'blob:x'), revokeObjectURL: vi.fn() }));
  renderRoutes([{ path: '/portfolio/:studentId', element: <PortfolioPage /> }], '/portfolio/eli');
  fireEvent.click(await screen.findByText('Add progress charts'));
  fireEvent.click(screen.getByLabelText('Days to finish each book'));
  fireEvent.click(screen.getByLabelText('Grades over time'));
  fireEvent.click(screen.getByRole('button', { name: 'Build PDF' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'portfolio.buildPdf')?.payload).toMatchObject({
      studentId: 'eli',
      progress: ['A1', 'C1'],
    }),
  );
  click.mockRestore();
});

const item = (id: string, sourceType: 'submission' | 'attachment' | 'note', caption: string | null) => ({
  id,
  onDate: '2026-11-09',
  sourceType,
  sourceId: `src-${id}`,
  caption,
  subjectName: 'Mathematics',
  mime: sourceType === 'attachment' ? 'image/jpeg' : null,
  termId: 'fall',
});

function portfolio(features: { key: string; label: string }[], items: ReturnType<typeof item>[]) {
  return signedInGuardian({
    'student.list': fixtures.students,
    'term.list': [{ id: 'fall', name: 'Fall term', startDate: '2026-08-17', endDate: '2026-12-18' }],
    'portfolio.list': items,
    'portfolio.nudges': [],
    'ai.features': { features, inbox: true },
    'ai.run': { runId: 'run1' },
    'ai.run.poll': {
      seq: 1,
      done: true,
      result: { draftIds: ['d1'], summary: 'Section 4.3', status: 'pending' },
      error: null,
    },
  });
}

const narrativeOn = [{ key: 'portfolio_narrative', label: 'Portfolio narrative' }];

test('captions and term narrative (AI): hidden when off', async () => {
  portfolio([], [item('p1', 'submission', null)]);
  renderRoutes(routes, '/portfolio/eli');
  expect(await screen.findByRole('heading', { name: 'Eli’s portfolio' })).toBeInTheDocument();
  await screen.findByRole('button', { name: 'Build PDF' });
  expect(screen.queryByRole('button', { name: 'Caption samples (AI)' })).toBeNull();
  expect(screen.queryByRole('button', { name: 'Term narrative (AI)' })).toBeNull();
});

test('captions (AI): only when some turned-in work has no caption; asks for this student and term', async () => {
  const calls = portfolio(narrativeOn, [item('p1', 'submission', null), item('p2', 'note', 'A note')]);
  const { container } = renderRoutes(routes, '/portfolio/eli');
  await screen.findByRole('option', { name: 'Fall term' });
  fireEvent.change(screen.getByLabelText('Term'), { target: { value: 'fall' } });
  await waitFor(() =>
    expect(calls.some((c) => c.command === 'portfolio.list' && 'termId' in (c.payload as object))).toBe(true),
  );
  fireEvent.click(await screen.findByRole('button', { name: 'Caption samples (AI)' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'portfolio_narrative', input: { studentId: 'eli', mode: 'captions', termId: 'fall' } },
    }),
  );
  expect(await screen.findByText(/Draft ready: Section 4.3/)).toBeInTheDocument();
  expect(calls.some((c) => c.command === 'portfolio.star')).toBe(false);
  expect(await axeViolations(container)).toEqual([]);
});

test('captions (AI) is hidden when every sample has a caption; the term narrative still asks', async () => {
  const calls = portfolio(narrativeOn, [
    item('p1', 'submission', 'Long division'),
    item('p2', 'attachment', null),
    item('p3', 'note', 'A note'),
  ]);
  renderRoutes(routes, '/portfolio/eli');
  // The samples are on the page before the button's absence is checked.
  expect(await screen.findByText('Long division')).toBeInTheDocument();
  fireEvent.click(await screen.findByRole('button', { name: 'Term narrative (AI)' }));
  expect(screen.queryByRole('button', { name: 'Caption samples (AI)' })).toBeNull();
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'portfolio_narrative', input: { studentId: 'eli', mode: 'narrative' } },
    }),
  );
});
