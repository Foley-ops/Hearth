import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderRoutes, signedInGuardian } from '../../test/render';
import { prealgebra } from '../books/BooksPage.test';
import type { StructureNode } from '../books/types';
import { BuilderPage, type TemplateDef } from './BuilderPage';

const aops: TemplateDef = {
  key: 'aops-section',
  name: 'AoPS section',
  applies_to: ['section'],
  steps: [
    { id: 'try', label: 'Try the section’s opening problems before reading the solutions', default: true },
    { id: 'read', label: 'Read section {{node.number}}', default: true },
    { id: 'exercises', label: 'Exercises', default: true, generates_items: true },
    { id: 'fix', label: 'Fix mistakes after checking', default: true },
  ],
  range: { type: 'problem_numbers', label_pattern: '{{node.number}}.{{n}}' },
  answer_modes: ['answer_photo', 'answer', 'photo', 'typed'],
  default_answer_mode: 'answer_photo',
  default_grading_mode: 'auto',
};

const sec = (id: string, number: string, status: StructureNode['status']): StructureNode => ({
  id,
  textbookId: 'tb1',
  parentId: 'c4',
  kind: 'section',
  position: 1,
  number,
  title: null,
  numbering: null,
  problemCount: null,
  pageFrom: null,
  pageTo: null,
  status,
  children: [],
});

const tree: StructureNode[] = [
  {
    ...sec('c4', '4', 'todo'),
    kind: 'chapter',
    parentId: null,
    title: 'Fractions',
    children: [
      sec('s1', '4.1', 'done'),
      sec('s2', '4.2', 'done'),
      sec('s3', '4.3', 'todo'),
      sec('s4', '4.4', 'todo'),
      sec('s5', '4.5', 'todo'),
    ],
  },
];

test('changing the range updates the preview items; generate schedules the batch', async () => {
  const calls = signedInGuardian({
    'textbook.list': [prealgebra],
    'template.list': [aops],
    'structure.get': tree,
    'assignment.generatePreview': (p: { range: { from: number; to: number } | null; stepsEnabled: string[] }) => {
      const r = p.range ?? { from: 1, to: 9 };
      const items = [];
      for (let n = r.from; n <= r.to; n++) items.push({ label: `4.3.${n}`, answerMode: 'answer_photo' });
      return [
        {
          structureNodeId: 's3',
          title: 'Prealgebra 4.3',
          steps: [
            { id: 'read', label: 'Read section 4.3' },
            ...(p.stepsEnabled.includes('fix') ? [{ id: 'fix', label: 'Fix mistakes after checking' }] : []),
          ],
          items,
          range: r,
          answerMode: 'answer_photo',
          gradingMode: 'auto',
        },
      ];
    },
    'assignment.generateCommit': { assignments: [{}, {}, {}] },
  });
  const { container } = renderRoutes(
    [{ path: '/books/textbooks/:id/builder', element: <BuilderPage /> }],
    '/books/textbooks/tb1/builder',
  );
  const preview = await screen.findByRole('region', { name: 'What Eli sees' });
  expect(await within(preview).findByText('4.3.5')).toBeInTheDocument();
  expect(within(preview).getByText('+ 4 more')).toBeInTheDocument();
  fireEvent.change(screen.getByLabelText('to'), { target: { value: '6' } });
  await waitFor(() => expect(within(preview).getByText('+ 1 more')).toBeInTheDocument());
  fireEvent.change(screen.getByLabelText(/from$/), { target: { value: '5' } });
  await waitFor(() => expect(within(preview).queryByText('4.3.1')).not.toBeInTheDocument());
  expect(within(preview).getByText('4.3.6')).toBeInTheDocument();
  expect(screen.getByText(/Final answers are compared with the key/)).toBeInTheDocument();
  expect(screen.getByText(/One section per school day for the next 3 sections/)).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Generate and schedule' }));
  expect(
    await screen.findByRole('link', { name: '3 assignments added to the week planner · view' }),
  ).toBeInTheDocument();
  expect(calls.find((c) => c.command === 'assignment.generateCommit')?.payload).toMatchObject({
    nodeIds: ['s3', 's4', 's5'],
    range: { from: 5, to: 6 },
    days: ['MO', 'TU', 'WE', 'TH'],
  });
  expect(await axeViolations(container)).toEqual([]);
});
