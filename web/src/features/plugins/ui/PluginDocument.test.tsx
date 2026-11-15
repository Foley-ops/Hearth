import { fireEvent, screen, within } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { axeViolations } from '../../../test/axe';
import { renderAt } from '../../../test/render';
import { checkDocument, PluginDocument, type Block } from './PluginDocument';

const doc = (blocks: unknown[]) => ({ ui: '1', title: 'Reading minutes by week', blocks });

async function show(blocks: Block[]) {
  const onAction = vi.fn();
  const r = renderAt(<PluginDocument doc={doc(blocks)} onAction={onAction} />);
  expect(await screen.findByRole('heading', { name: 'Reading minutes by week' })).toBeInTheDocument();
  expect(await axeViolations(r.container)).toEqual([]);
  return { ...r, onAction };
}

test('text is plain text, never markup', async () => {
  await show([{ type: 'text', text: '<b>Minutes</b> come from logged sessions.' }]);
  expect(screen.getByText('<b>Minutes</b> come from logged sessions.')).toBeInTheDocument();
  expect(document.querySelector('b')).toBeNull();
});

test('stat', async () => {
  await show([{ type: 'stat', label: 'This week', value: '185 min', note: 'up from 150' }]);
  expect(screen.getByText('185 min')).toBeInTheDocument();
  expect(screen.getByText('up from 150')).toBeInTheDocument();
});

test('table with headers and empty cells', async () => {
  await show([
    {
      type: 'table',
      caption: 'By week',
      columns: ['Week', 'Minutes'],
      rows: [
        ['W40', 120],
        ['W41', null],
      ],
    },
  ]);
  const table = screen.getByRole('table', { name: 'By week' });
  expect(
    within(table)
      .getAllByRole('columnheader')
      .map((c) => c.textContent),
  ).toEqual(['Week', 'Minutes']);
  expect(within(table).getByText('—')).toBeInTheDocument();
});

test.each(['bar', 'line', 'dot'] as const)(
  '%s chart has a label, a legend and its numbers as a table',
  async (kind) => {
    const { container } = await show([
      {
        type: 'chart',
        kind,
        title: 'Minutes',
        x: ['W40', 'W41', 'W42'],
        series: [
          { name: 'Eli', values: [120, 150, 185] },
          { name: 'June', values: [90, null, 110] },
        ],
      },
    ]);
    expect(screen.getByRole('img', { name: 'Minutes' })).toBeInTheDocument();
    expect(container.querySelector(kind === 'bar' ? 'rect[height]' : 'circle')).not.toBeNull();
    if (kind === 'line') expect(container.querySelector('polyline')).not.toBeNull();
    const data = screen.getByRole('table', { name: 'Minutes' });
    expect(within(data).getByRole('rowheader', { name: 'W42' })).toBeInTheDocument();
    expect(within(data).getByText('185')).toBeInTheDocument();
  },
);

test('ordered and unordered lists', async () => {
  await show([
    { type: 'list', items: ['Charlotte'] },
    { type: 'list', ordered: true, items: ['First', 'Second'] },
  ]);
  expect(screen.getAllByRole('list')).toHaveLength(2);
  expect(document.querySelector('ol')?.textContent).toBe('FirstSecond');
});

test('form fields come from the schema and submit to the action', async () => {
  const { onAction } = await show([
    {
      type: 'form',
      action: 'set_goal',
      submit_label: 'Save goal',
      schema: {
        type: 'object',
        required: ['minutes'],
        properties: {
          minutes: { type: 'integer', title: 'Minutes a week', minimum: 0 },
          note: { type: 'string', title: 'Note' },
          who: { type: 'string', title: 'Reader', enum: ['Eli', 'June'] },
          aloud: { type: 'boolean', title: 'Read aloud counts' },
        },
      },
    },
  ]);
  fireEvent.change(screen.getByLabelText('Minutes a week'), { target: { value: '200' } });
  fireEvent.change(screen.getByLabelText('Note'), { target: { value: 'fall goal' } });
  fireEvent.change(screen.getByLabelText('Reader'), { target: { value: 'June' } });
  fireEvent.click(screen.getByLabelText('Read aloud counts'));
  fireEvent.click(screen.getByRole('button', { name: 'Save goal' }));
  expect(onAction).toHaveBeenCalledWith('set_goal', { minutes: 200, note: 'fall goal', who: 'June', aloud: true });
});

test('a numeric choice goes back as a number, and no choice as null', async () => {
  const { onAction } = await show([
    {
      type: 'form',
      action: 'set_days',
      schema: {
        type: 'object',
        properties: { days: { type: 'integer', title: 'School days', enum: [4, 5] }, who: { enum: ['Eli', 'June'] } },
      },
    },
  ]);
  fireEvent.change(screen.getByLabelText('School days'), { target: { value: '5' } });
  fireEvent.click(screen.getByRole('button', { name: 'Submit' }));
  expect(onAction).toHaveBeenCalledWith('set_days', { days: 5, who: null });
});

test('fields the form cannot draw are left out instead of breaking the page', async () => {
  const { onAction } = await show([
    {
      type: 'form',
      action: 'set_mode',
      schema: {
        type: 'object',
        properties: {
          mode: { enum: [{ a: 1 }, { a: 2 }] },
          odd: { type: 'string', title: { text: 'x' } },
          list: { type: 'array' },
          name: { type: 'string', title: 'Name' },
        },
      } as never,
    },
  ]);
  expect(screen.getByLabelText('Name')).toBeInTheDocument();
  expect(screen.queryByRole('combobox')).not.toBeInTheDocument();
  expect(screen.getAllByRole('textbox')).toHaveLength(1);
  fireEvent.click(screen.getByRole('button', { name: 'Submit' }));
  expect(onAction).toHaveBeenCalledWith('set_mode', { name: '' });
});

test('button calls its action with its params', async () => {
  const { onAction } = await show([
    { type: 'button', label: 'Export CSV', action: 'export_csv', params: { week: 'W42' } },
  ]);
  fireEvent.click(screen.getByRole('button', { name: 'Export CSV' }));
  expect(onAction).toHaveBeenCalledWith('export_csv', { week: 'W42' });
});

test('links: Hearth routes directly, https sites only after a confirmation', async () => {
  const open = vi.spyOn(window, 'open').mockImplementation(() => null);
  await show([
    { type: 'link', label: 'Reading log', href: '/reading' },
    { type: 'link', label: 'Library', href: 'https://library.example.org/catalog' },
  ]);
  expect(screen.getByRole('link', { name: 'Reading log' })).toHaveAttribute('href', '/reading');
  fireEvent.click(screen.getByRole('button', { name: /Library/ }));
  const dialog = screen.getByRole('dialog', { name: 'Leave Hearth?' });
  expect(open).not.toHaveBeenCalled();
  fireEvent.click(within(dialog).getByRole('button', { name: 'Open library.example.org' }));
  expect(open).toHaveBeenCalledWith('https://library.example.org/catalog', '_blank', 'noopener,noreferrer');
  open.mockRestore();
});

test('divider', async () => {
  await show([{ type: 'text', text: 'a' }, { type: 'divider' }, { type: 'text', text: 'b' }]);
  expect(document.querySelector('hr')).not.toBeNull();
});

test('unknown block types reject the whole view', async () => {
  const { container } = renderAt(
    <PluginDocument
      doc={doc([
        { type: 'text', text: 'fine' },
        { type: 'html', html: '<script>x</script>' },
      ])}
      onAction={vi.fn()}
    />,
  );
  expect(screen.getByRole('alert')).toHaveTextContent('unknown block type "html"');
  expect(screen.queryByText('fine')).toBeNull();
  expect(await axeViolations(container)).toEqual([]);
});

test('checkDocument refuses bad documents', () => {
  expect(checkDocument(null).ok).toBe(false);
  expect(checkDocument({ ui: '2', title: 'x', blocks: [] }).ok).toBe(false);
  expect(checkDocument(doc([{ type: 'link', label: 'x', href: 'javascript:alert(1)' }])).ok).toBe(false);
  expect(checkDocument(doc([{ type: 'link', label: 'x', href: 'http://plain.example' }])).ok).toBe(false);
  // `//host` is another site, not a Hearth route: refused, never a plain in-app link.
  expect(checkDocument(doc([{ type: 'link', label: 'x', href: '//evil.example/x' }])).ok).toBe(false);
  expect(checkDocument(doc([{ type: 'link', label: 'x', href: '/reading?week=W46' }])).ok).toBe(true);
  expect(checkDocument(doc([{ type: 'link', label: 'x', href: '/' }])).ok).toBe(true);
  expect(checkDocument(doc([{ type: 'button', label: 'x', action: 'Bad-Action' }])).ok).toBe(false);
  expect(checkDocument(doc([{ type: 'chart', kind: 'pie', x: [], series: [{ name: 'a', values: [] }] }])).ok).toBe(
    false,
  );
  expect(checkDocument(doc([{ type: 'divider' }])).ok).toBe(true);
});
