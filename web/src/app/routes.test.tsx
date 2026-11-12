import { render, screen } from '@testing-library/react';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { expect, test } from 'vitest';
import { wrap, signedInGuardian } from '../test/render';
import { routes } from './routes';

const cases: [string, string][] = [
  ['/setup', 'Set up Hearth'],
  ['/today', 'Today'],
  ['/week', 'Week planner'],
  ['/lessons', 'Lessons'],
  ['/gradebook', 'Gradebook'],
  ['/books', 'Books'],
  ['/books/textbooks/t1/builder', 'Assignment builder'],
  ['/books/textbooks/t1/structure', 'Structure'],
  ['/compliance', 'Compliance'],
  ['/library', 'Library'],
  ['/review/s1', 'Review'],
  ['/portfolio/s1', 'Portfolio'],
  ['/settings/students', 'Settings'],
  ['/settings/terms', 'Settings'],
  ['/community', 'Community'],
  ['/plugins', 'Plugins'],
  ['/student/today', 'Today'],
  ['/student/work', 'My work'],
  ['/student/work/a1', 'Assignment'],
  ['/student/books', 'Books'],
  ['/student/grades', 'My grades'],
  ['/student/portfolio', 'Portfolio'],
];

test.each(cases)('%s renders its title', async (path, title) => {
  signedInGuardian();
  const router = createMemoryRouter(routes, { initialEntries: [path] });
  render(wrap(<RouterProvider router={router} />));
  expect(await screen.findByRole('heading', { level: 1, name: title })).toBeInTheDocument();
});
