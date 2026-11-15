import { fireEvent, render, screen, within } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { BarChart, BurnUp, DotTimeline, Heatmap, LineChart } from './charts';

/** Every chart is an image with a name and always carries its numbers as a table. */
async function check(container: HTMLElement, name: string) {
  expect(screen.getByRole('img', { name })).toBeInTheDocument();
  const table = screen.getByRole('table', { name });
  expect(await axeViolations(container)).toEqual([]);
  return table;
}

test('LineChart: lines, a band, and the numbers', async () => {
  const { container } = render(
    <LineChart
      title="Chapters per week"
      x={['Oct 5', 'Oct 12', 'Oct 19']}
      series={[{ name: 'Eli', values: [3, null, 5], tone: 'blue', dots: true }]}
      band={{ low: 2, high: 4, name: 'Usual range' }}
      unit="chapters"
    />,
  );
  const table = await check(container, 'Chapters per week');
  expect(within(table).getAllByRole('row')).toHaveLength(4);
  expect(within(table).getByRole('columnheader', { name: 'Eli (chapters)' })).toBeInTheDocument();
  expect(within(table).getByText('—')).toBeInTheDocument(); // the missing week
  expect(container.querySelector('path.line')?.getAttribute('d')).toBeTruthy();
  expect(container.querySelector('rect.band')).not.toBeNull();
  expect(screen.getByText('Usual range')).toBeInTheDocument();
});

test('BarChart: stacked bars, an overlay line, dots on their own scale, and a flagged bar', async () => {
  const { container } = render(
    <BarChart
      title="Time per section"
      categories={['4.1', '4.2', '4.3']}
      series={[{ name: 'Active minutes', values: [40, 96, 38], tone: 'blue' }]}
      overlay={{ name: 'Rolling median', values: [40, 68, 40], tone: 'muted' }}
      dots={{ name: 'Calendar days', values: [1, 3, 1], tone: 'amber' }}
      band={{ low: 35, high: 45, name: 'Middle half' }}
      flagged={[1]}
    />,
  );
  const table = await check(container, 'Time per section');
  expect(within(table).getByRole('rowheader', { name: '4.2 (flagged)' })).toBeInTheDocument();
  expect(container.querySelectorAll('rect.bar')).toHaveLength(3);
  expect(container.querySelectorAll('rect.bar.tone-danger')).toHaveLength(1);
  expect(container.querySelectorAll('circle.dot')).toHaveLength(3);
  // Stacked: two series in one bar per category.
  const { container: stacked } = render(
    <BarChart
      title="Reading minutes"
      categories={['W45', 'W46']}
      stacked
      series={[
        { name: 'On their own', values: [20, 30], tone: 'blue' },
        { name: 'Read together', values: [10, 0], tone: 'teal' },
      ]}
    />,
  );
  expect(stacked.querySelectorAll('rect.bar')).toHaveLength(3); // the zero is not drawn
  expect(await axeViolations(stacked)).toEqual([]);
});

test('DotTimeline: shapes per kind, a trend line and the normal band', async () => {
  const { container } = render(
    <DotTimeline
      title="Math grades"
      tone="plum"
      points={[
        { on: '2026-09-01', value: 85, shape: 'circle', group: 'Practice', label: 'Lesson 1' },
        { on: '2026-09-03', value: 70, shape: 'square', group: 'Test', label: 'Quiz 1' },
        { on: '2026-09-05', value: 60, shape: 'diamond', group: 'Project', label: 'Poster', flagged: true },
      ]}
      trend={{ name: 'Trend', values: [85, 80.5, 74.4] }}
      band={{ low: 75, high: 95, name: 'Usual range' }}
      unit="%"
    />,
  );
  const table = await check(container, 'Math grades');
  expect(within(table).getByRole('rowheader', { name: /Poster \(flagged\)/ })).toBeInTheDocument();
  expect(container.querySelector('rect.dot')).not.toBeNull(); // square
  expect(container.querySelector('path.dot.tone-danger')).not.toBeNull(); // the flagged diamond
  expect(container.querySelector('.hchart-legend')).toHaveTextContent(/Practice.*Test.*Project/);
  // The legend draws each kind's own shape: circle, square, diamond.
  const keys = [...container.querySelectorAll('.hchart-legend .legend')].slice(0, 3);
  expect(keys.map((k) => k.querySelector('svg > *')?.tagName)).toEqual(['circle', 'rect', 'path']);
});

test('Heatmap: cells in bands, gray without data', async () => {
  const { container } = render(
    <Heatmap
      title="Mastery map"
      cells={[
        { label: '4.1', value: 95, band: 'strong' },
        { label: '4.2', value: 55, band: 'shaky' },
        { label: '4.3', value: null, band: 'none' },
      ]}
    />,
  );
  const table = await check(container, 'Mastery map');
  expect(within(table).getByText('95%')).toBeInTheDocument();
  expect(within(table).getByText('No data yet')).toBeInTheDocument();
  expect(container.querySelectorAll('rect.cell.band-none')).toHaveLength(1);
});

test('BurnUp: planned and done with the projected finish', async () => {
  const { container } = render(
    <BurnUp
      title="Plan vs actual"
      tone="blue"
      weeks={['Oct 5', 'Oct 12', 'Oct 19']}
      planned={[2, 4, 6]}
      done={[2, 3, 4]}
      total={10}
      projection={{ likely: 'Dec 3', early: 'Nov 24', late: 'Dec 10' }}
      note="2 behind plan."
    />,
  );
  const table = await check(container, 'Plan vs actual');
  // An end dot on the done line, and the projection and the note read as two sentences.
  expect(container.querySelector('g.tone-blue circle.dot')).not.toBeNull();
  expect(container.querySelector('.hchart-note')?.textContent).toMatch(/Dec 10\)\. 2 behind plan\.$/);
  const last = within(table).getAllByRole('row')[3];
  expect(within(last).getByRole('rowheader')).toHaveTextContent('Oct 19');
  expect(
    within(last)
      .getAllByRole('cell')
      .map((c) => c.textContent),
  ).toEqual(['6', '4', '10']);
  expect(screen.getByText(/Likely finish Dec 3 \(between Nov 24 and Dec 10\)/)).toBeInTheDocument();
  // The table carries the projection too, so it holds everything the chart draws.
  const rows = within(table).getAllByRole('row');
  expect(rows.slice(4).map((r) => r.textContent)).toEqual([
    'Likely finishDec 3——',
    'Earliest finishNov 24——',
    'Latest finishDec 10——',
  ]);
});

test('every chart downloads its numbers as CSV', async () => {
  const { toCsv } = await import('./charts');
  expect(
    toCsv(
      ['', 'Days'],
      [
        ['Peter Pan', 8],
        ['Heidi, Part 1', null],
        ['Say "hi"', 3],
      ],
    ),
  ).toBe(',Days\nPeter Pan,8\n"Heidi, Part 1",\n"Say ""hi""",3\n');
  const create = vi.fn(() => 'blob:x');
  vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: create, revokeObjectURL: vi.fn() }));
  const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => undefined);
  render(<LineChart title="Chapters per week" x={['Oct 5']} series={[{ name: 'Eli', values: [3], tone: 'blue' }]} />);
  fireEvent.click(screen.getByRole('button', { name: 'Download CSV: Chapters per week' }));
  expect(click).toHaveBeenCalled();
  const blob = (create.mock.calls[0] as unknown as [Blob])[0];
  expect(await blob.text()).toBe('Item,Eli\nOct 5,3\n');
  vi.restoreAllMocks();
});
