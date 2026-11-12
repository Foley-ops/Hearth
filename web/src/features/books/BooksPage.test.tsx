import { fireEvent, screen, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderAt, signedInGuardian } from '../../test/render';
import { BooksPage } from './BooksPage';
import type { StructureNode, Textbook } from './types';

export const prealgebra: Textbook = {
  id: 'tb1',
  bookId: 'b1',
  studentId: 'eli',
  courseId: 'm5',
  series: null,
  seriesPosition: null,
  status: 'in_use',
  startedOn: '2026-08-17',
  finishedOn: null,
  paceUnitsPerWeek: 4,
  book: {
    id: 'b1',
    isbn: '9781934124215',
    title: 'Prealgebra',
    authors: 'Rusczyk, Patrick & Boppana',
    publisher: 'Art of Problem Solving',
    pages: 608,
    kind: 'textbook',
  },
  companions: ['Prealgebra Solutions Manual (owned)'],
  courseTitle: 'Math 5',
};

const node = (
  id: string,
  kind: StructureNode['kind'],
  number: string,
  status: StructureNode['status'],
  children: StructureNode[] = [],
  title: string | null = null,
): StructureNode => ({
  id,
  textbookId: 'tb1',
  parentId: null,
  kind,
  position: 1,
  number,
  title,
  numbering: null,
  problemCount: null,
  pageFrom: null,
  pageTo: null,
  status,
  children,
});

export const tree: StructureNode[] = [
  node('c1', 'chapter', '1', 'todo', [node('s11', 'section', '1.1', 'done'), node('s12', 'section', '1.2', 'done')]),
  node(
    'c2',
    'chapter',
    '2',
    'todo',
    [node('s21', 'section', '2.1', 'done'), node('s22', 'section', '2.2', 'todo')],
    'Exponents',
  ),
  node('c3', 'chapter', '3', 'todo', [node('s31', 'section', '3.1', 'todo')]),
];

test('moving the pace slider changes the projected date', async () => {
  signedInGuardian({
    'textbook.list': [
      prealgebra,
      {
        ...prealgebra,
        id: 'tb2',
        status: 'queued',
        startedOn: null,
        courseId: null,
        courseTitle: null,
        book: { ...prealgebra.book, id: 'b2', title: 'Introduction to Algebra' },
      },
    ],
    'course.list': [
      { id: 'm5', title: 'Math 5' },
      { id: 'la5', title: 'Language Arts 5' },
    ],
    'structure.get': tree,
    'textbook.projection': (p: { pace: number }) => ({
      done: 3,
      total: 5,
      unitKind: 'section',
      pace: p.pace,
      currentChapter: '2',
      projectedFinish: p.pace >= 5 ? '2026-11-17' : '2026-11-19',
    }),
    'textbook.update': {},
    'answerKey.list': [{ problemLabel: '1.1.1', answer: '7', requireLowestTerms: false }],
  });
  const { container } = renderAt(<BooksPage />, '/books');
  const card = await screen.findByRole('article', { name: 'Prealgebra' });
  expect(within(card).getByText('Eli · Math 5')).toBeInTheDocument();
  expect(within(card).getByText('In use since Aug 17')).toBeInTheDocument();
  expect(await within(card).findByText(/answer key entered by you, kept private/)).toBeInTheDocument();
  expect(await within(card).findByText('Chapter 2 · Exponents')).toBeInTheDocument();
  expect(within(card).getByText('3 of 5 sections done')).toBeInTheDocument();
  expect(await within(card).findByText('Nov 19, 2026')).toBeInTheDocument();
  fireEvent.change(within(card).getByLabelText('Pace'), { target: { value: '5' } });
  expect(within(card).getByText('5 sections / week')).toBeInTheDocument();
  expect(await within(card).findByText('Nov 17, 2026')).toBeInTheDocument();
  expect(within(card).getByText('Up next on the shelf: Introduction to Algebra')).toBeInTheDocument();
  expect(screen.getByText('Language Arts 5 has no textbook yet')).toBeInTheDocument();
  expect(screen.getByText(/It never stores the book’s text/)).toBeInTheDocument();
  expect(screen.getByRole('tab', { name: 'Textbooks' })).toHaveAttribute('aria-selected', 'true');
  expect(await axeViolations(container)).toEqual([]);
});
