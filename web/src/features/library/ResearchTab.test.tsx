import { fireEvent, screen, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderRoutes, signedInGuardian } from '../../test/render';
import { LibraryPage } from './LibraryPage';
import type { Study } from './ResearchTab';

const study = (id: string, title: string, evidenceLabel: Study['evidenceLabel'], category: string): Study => ({
  id,
  title,
  authors: 'A & B',
  venue: 'Journal',
  year: 2020,
  evidenceLabel,
  design: 'Systematic review',
  categories: [category],
  summary: `${title} summary.`,
  url: null,
  doi: null,
});

const data = {
  categories: ['Overviews & reviews', 'Academic outcomes', 'Demographics & trends'],
  studies: [
    study('a', 'Updated survey', 'Peer-reviewed journal', 'Overviews & reviews'),
    study('b', 'Original survey', 'Peer-reviewed journal', 'Overviews & reviews'),
    study('c', 'Homeschooling in the United States: 2003', 'Government report', 'Demographics & trends'),
    study('d', 'Homeschooling growing', 'Advocacy organization', 'Demographics & trends'),
  ],
};

test('categories with counts; Peer-reviewed only hides the rest; empty categories say so', async () => {
  signedInGuardian({ 'library.studies': data, 'library.resources': [] });
  const { container } = renderRoutes([{ path: '/library', element: <LibraryPage /> }], '/library?tab=research');
  expect(await screen.findByRole('heading', { name: 'Updated survey' })).toBeInTheDocument();
  const cats = screen.getByRole('complementary', { name: 'Research categories' });
  expect(within(cats).getByRole('button', { name: 'Demographics & trends 2' })).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);

  fireEvent.click(within(cats).getByRole('button', { name: /Demographics & trends/ }));
  expect(screen.getByText('Advocacy organization')).toBeInTheDocument();
  expect(screen.getAllByRole('article')).toHaveLength(2);

  fireEvent.click(screen.getByRole('button', { name: 'Peer-reviewed only' }));
  expect(screen.getByRole('button', { name: 'Peer-reviewed only' })).toHaveAttribute('aria-pressed', 'true');
  expect(screen.queryByRole('article')).not.toBeInTheDocument();
  expect(within(cats).getByRole('button', { name: 'Demographics & trends 0' })).toBeInTheDocument();
  expect(screen.getByText(/No studies loaded in this category yet/)).toBeInTheDocument();

  fireEvent.click(within(cats).getByRole('button', { name: /Overviews/ }));
  expect(screen.getAllByRole('article')).toHaveLength(2);
  expect(screen.queryByText('Government report')).not.toBeInTheDocument();
});
