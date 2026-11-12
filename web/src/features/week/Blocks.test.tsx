import { render, screen } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { fixtures } from '../../test/render';
import { BlocksLayer, place } from './Blocks';
import { categories, weekConflicts, weekOccurrences } from './fixtures';
import { WeekGrid, type GridGeometry } from './WeekGrid';

const g: GridGeometry = {
  days: ['2026-11-09', '2026-11-10', '2026-11-11', '2026-11-12', '2026-11-13'],
  students: fixtures.students,
  dayStartMin: 480,
  dayEndMin: 900,
};
const TZ = 'America/Chicago';

test('placement by lane and time; together spans the day', () => {
  const ps = place(g, weekOccurrences, TZ);
  const read = ps.find((p) => p.occ.blockId === 'read')!;
  expect([read.col, read.span, read.top, read.height]).toEqual([6, 2, 0, 34]);
  const math = ps.find((p) => p.occ.blockId === 'math')!;
  expect([math.col, math.span, math.top, math.height]).toEqual([6, 1, 34, 68]);
  const phonics = ps.find((p) => p.occ.blockId === 'phonics')!;
  expect(phonics.col).toBe(7);
});

test('renders titles, time ranges, status pills, overlap chips and external blocks', async () => {
  const { container } = render(
    <WeekGrid geometry={g} today="2026-11-12">
      <BlocksLayer g={g} tz={TZ} occurrences={weekOccurrences} categories={categories} conflicts={weekConflicts} />
    </WeekGrid>,
  );
  expect(screen.getByText('Math (independent)')).toBeInTheDocument();
  expect(screen.getAllByText('8:30–9:30')).toHaveLength(2);
  // 30-minute blocks show no time line.
  expect(screen.queryByText('8:00–8:30')).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Math (independent): Now. Change status' })).toHaveTextContent('Now');
  expect(screen.getByRole('button', { name: 'Read-aloud & history: Done. Change status' })).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Phonics & reading: Plan. Change status' })).toBeInTheDocument();
  expect(screen.getAllByText('Overlap')).toHaveLength(2);
  const dentist = container.querySelector('[data-block^="ext:dentist"]')!;
  expect(dentist).toHaveClass('external');
  expect(dentist.querySelector('button')).toBeNull();
  expect(screen.getByText('Today')).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});
