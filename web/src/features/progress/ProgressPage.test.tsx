import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderAt, signedInGuardian } from '../../test/render';
import { ProgressPage } from './ProgressPage';
import { emptyBalance, emptySummary, schoolYearOf } from './fixtures';
import type { Summary } from './types';

test('shell: header, student toggle, range picker, sections in order', async () => {
  const calls = signedInGuardian({
    'progress.summary': (p: { studentId: string; range: Summary['scope']['range'] }) =>
      emptySummary(p.studentId, p.range),
    'progress.balance': emptyBalance(schoolYearOf(new Date())),
  });
  const { container } = renderAt(<ProgressPage />, '/progress');
  expect(await screen.findByRole('heading', { level: 1, name: 'Progress' })).toBeInTheDocument();
  expect(await screen.findByText('Fall term · weeks 1–13')).toBeInTheDocument();
  expect(screen.getByText('Charts are computed on this computer from your own records.')).toBeInTheDocument();
  const headings = screen.getAllByRole('heading', { level: 2 }).map((h) => h.textContent);
  expect(headings).toEqual(['Worth a look', 'Subject balance', 'Reading', 'Textbooks', 'Grades', 'Habits']);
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
  // The pressed pill is filled with that student's color; the other stays plain.
  expect(screen.getByRole('button', { name: /June/ }).getAttribute('style')).toContain('var(--student-amber-solid)');
  expect(screen.getByRole('button', { name: /Eli/ }).getAttribute('style') ?? '').not.toContain('--student-');
  // Pills are names only, as in the mockup: no avatar disc lost in the pressed pill's fill.
  expect(screen.getByRole('button', { name: /June/ }).textContent).toBe('June');
  expect(screen.getByRole('button', { name: /June/ }).querySelector('.avatar')).toBeNull();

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

test('the reading-report plugin renders on /progress for the student on screen', async () => {
  const calls = signedInGuardian({
    'progress.summary': (p: { studentId: string }) => emptySummary(p.studentId),
    'progress.balance': emptyBalance(schoolYearOf(new Date())),
    'plugin.slots': (p: { slot: string }) =>
      p.slot === 'progress.report'
        ? [
            {
              pluginId: 'org.hearth.example.reading-report',
              pluginName: 'Reading minutes report',
              slot: 'progress.report',
              view: 'ui/report.json',
              title: 'Reading minutes by week',
              actions: [{ id: 'export_csv', label: 'Export reading minutes (CSV)', confirm: null }],
            },
          ]
        : [],
    'plugin.render': (p: { params: { student_id?: string } }) => ({
      ui: '1',
      title: 'Reading minutes by week',
      blocks: [
        {
          type: 'stat',
          label: 'This week',
          value: p.params.student_id === 'eli' ? '55 min' : '0 min',
          note: 'Week of Nov 9',
        },
        {
          type: 'chart',
          kind: 'bar',
          title: 'Minutes per week',
          x: ['Nov 2', 'Nov 9'],
          series: [{ name: 'Eli', values: [20, 55] }],
        },
        {
          type: 'table',
          caption: 'Minutes per week',
          columns: ['Week of', 'Eli'],
          rows: [
            ['Nov 9', 55],
            ['Nov 2', 20],
          ],
        },
        { type: 'button', label: 'Export CSV', action: 'export_csv' },
      ],
    }),
  });
  const { container } = renderAt(<ProgressPage />, '/progress');
  const section = await screen.findByRole('region', { name: 'More reports' });
  expect(await within(section).findByText('55 min')).toBeInTheDocument();
  expect(within(section).getByText('From Reading minutes report')).toBeInTheDocument();
  expect(calls.find((c) => c.command === 'plugin.render')?.payload).toMatchObject({
    pluginId: 'org.hearth.example.reading-report',
    slot: 'progress.report',
    params: { student_id: 'eli' },
  });
  expect(await axeViolations(container)).toEqual([]);
});
