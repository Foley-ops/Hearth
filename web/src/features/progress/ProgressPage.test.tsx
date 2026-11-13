import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderAt, signedInGuardian } from '../../test/render';
import { ProgressPage } from './ProgressPage';
import type { Summary } from './types';

/** An empty summary (fixtures for the charts come with each card's tests). */
export function emptySummary(studentId = 'eli', range: Summary['scope']['range'] = 'term'): Summary {
  return {
    scope: { studentId, range, from: '2026-08-17', to: '2026-11-12', term: 'Fall term' },
    flags: { shown: [], waiting: [] },
    a1: { books: [], median: null },
    a2: { unit: 'chapters', weeks: [] },
    a3: [],
    textbooks: [],
    courses: [],
    d1: [],
    d2: [],
    e1: [],
    tutorUsed: false,
  };
}

test('shell: header, student toggle, range picker, sections in order', async () => {
  const calls = signedInGuardian({
    'progress.summary': (p: { studentId: string; range: Summary['scope']['range'] }) =>
      emptySummary(p.studentId, p.range),
  });
  const { container } = renderAt(<ProgressPage />, '/progress');
  expect(await screen.findByRole('heading', { level: 1, name: 'Progress' })).toBeInTheDocument();
  expect(await screen.findByText('Fall term · weeks 1–13')).toBeInTheDocument();
  expect(screen.getByText('Charts are computed on this computer from your own records.')).toBeInTheDocument();
  const headings = screen.getAllByRole('heading', { level: 2 }).map((h) => h.textContent);
  expect(headings).toEqual(['Worth a look', 'Reading', 'Textbooks', 'Grades', 'Habits']);
  expect(calls.find((c) => c.command === 'progress.summary')?.payload).toEqual({ studentId: 'eli', range: 'term' });
  expect(await axeViolations(container)).toEqual([]);

  fireEvent.click(screen.getByRole('button', { name: /June/ }));
  await waitFor(() =>
    expect(calls.filter((c) => c.command === 'progress.summary').at(-1)?.payload).toEqual({
      studentId: 'june',
      range: 'term',
    }),
  );
  expect(screen.getByRole('button', { name: /June/ })).toHaveAttribute('aria-pressed', 'true');

  const ranges = screen.getByRole('group', { name: 'Range' });
  fireEvent.click(within(ranges).getByRole('button', { name: '4 weeks' }));
  await waitFor(() =>
    expect(calls.filter((c) => c.command === 'progress.summary').at(-1)?.payload).toEqual({
      studentId: 'june',
      range: 'weeks4',
    }),
  );
  expect(within(ranges).getByRole('button', { name: '4 weeks' })).toHaveAttribute('aria-pressed', 'true');
});

test('the nav has Progress between Gradebook and Books', async () => {
  const { NAV } = await import('../../app/GuardianShell');
  const keys = NAV.map((n) => n.key);
  expect(keys.indexOf('nav.progress')).toBe(keys.indexOf('nav.gradebook') + 1);
  expect(keys.indexOf('nav.books')).toBe(keys.indexOf('nav.progress') + 1);
});
