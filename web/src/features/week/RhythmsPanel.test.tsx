import { fireEvent, screen, waitFor } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { mockApi, renderAt } from '../../test/render';
import { applyDates, RhythmsPanel } from './RhythmsPanel';
import type { Rhythm } from './types';

const block = (start: string, dur: number) => ({
  id: start,
  title: 'x',
  categoryId: 'c',
  startTime: start,
  durationMin: dur,
  lanesJson: '["together"]',
});
const standard: Rhythm = {
  id: 'r1',
  name: 'Standard weekday',
  blocks: [block('08:00', 60), block('14:00', 60)],
  span: ['08:00', '15:00'],
};
const coop: Rhythm = { id: 'r2', name: 'Co-op Wednesday', blocks: [block('08:30', 180)], span: ['08:30', '11:30'] };
const terms = [
  {
    id: 't',
    name: 'Fall term',
    startDate: '2026-08-17',
    endDate: '2026-12-18',
    schoolDays: 'MO,TU,WE,TH,FR',
    breaks: [{ id: 'b', termId: 't', name: 'Thanksgiving week', startDate: '2026-11-23', endDate: '2026-11-27' }],
  },
];

test('apply dates follow the name and skip breaks', () => {
  expect(applyDates(standard, '2026-11-09', terms)).toEqual([
    '2026-11-09',
    '2026-11-10',
    '2026-11-11',
    '2026-11-12',
    '2026-11-13',
  ]);
  expect(applyDates(coop, '2026-11-09', terms)).toEqual(['2026-11-11']);
  expect(applyDates(standard, '2026-11-23', terms)).toEqual([]);
});

test('lists rhythms with block count and span; Apply stamps the visible week', async () => {
  const calls = mockApi({ 'rhythm.list': [standard, coop], 'term.list': terms, 'rhythm.apply': { created: 10 } });
  const { container } = renderAt(<RhythmsPanel monday="2026-11-09" />);
  expect(await screen.findByText('Standard weekday')).toBeInTheDocument();
  expect(screen.getByText('2 blocks · 8:00–3:00')).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Apply Co-op Wednesday' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'rhythm.apply')).toBe(true));
  expect(calls.find((c) => c.command === 'rhythm.apply')?.payload).toEqual({ rhythmId: 'r2', dates: ['2026-11-11'] });
  expect(await screen.findByText('Applied Co-op Wednesday: 10 blocks added.')).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});
