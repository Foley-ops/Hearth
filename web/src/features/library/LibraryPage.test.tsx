import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderRoutes, signedInGuardian } from '../../test/render';
import { LibraryPage, type ResourceView } from './LibraryPage';

const res = (
  id: string,
  name: string,
  cost: string,
  subjects: string[],
  tags: string[],
  linkStatus: ResourceView['linkStatus'] = 'ok',
): ResourceView => ({
  id,
  name,
  url: `https://example.org/${id}`,
  description: `${name} description.`,
  cost,
  subjects,
  tags,
  courses: [],
  linkStatus,
  linkCheckedAt: '2026-11-09T15:00:00Z',
});

const resources = [
  res('khan', 'Khan Academy', 'Free', ['Math', 'Reading'], ['K–12', 'Online']),
  res('gutenberg', 'Project Gutenberg', 'Free', ['Books', 'Reading'], ['Public domain']),
  res('map', 'MAP Growth via Homeschool Boss', '$60 / season', ['Placement'], ['Adaptive test'], 'broken'),
];

const routes = [{ path: '/library', element: <LibraryPage /> }];

test('materials: subject chips and search filter the cards; dead links are not shown as live', async () => {
  const calls = signedInGuardian({
    'library.resources': resources,
    'course.list': [{ id: 'm5', title: 'Math 5' }],
    'library.addToCourse': { ok: true },
  });
  const { container } = renderRoutes(routes, '/library');
  expect(await screen.findByRole('heading', { name: 'Khan Academy' })).toBeInTheDocument();
  expect(screen.getByRole('tab', { name: 'Materials' })).toHaveAttribute('aria-selected', 'true');
  expect(screen.getAllByRole('article')).toHaveLength(3);
  expect(await axeViolations(container)).toEqual([]);

  fireEvent.click(screen.getByRole('button', { name: 'Books' }));
  expect(screen.getAllByRole('article').map((a) => within(a).getByRole('heading').textContent)).toEqual([
    'Project Gutenberg',
  ]);
  fireEvent.click(screen.getByRole('button', { name: 'Placement' }));
  const map = screen.getByRole('article');
  expect(within(map).getByText('$60 / season')).toBeInTheDocument();
  expect(within(map).getByText(/Link not working/)).toBeInTheDocument();
  expect(within(map).queryByRole('link', { name: /Open/ })).not.toBeInTheDocument();

  fireEvent.click(screen.getByRole('button', { name: 'All' }));
  fireEvent.change(screen.getByLabelText('Search the library'), { target: { value: 'public domain' } });
  expect(screen.getAllByRole('article')).toHaveLength(1);

  fireEvent.change(screen.getByLabelText('Search the library'), { target: { value: '' } });
  const khan = screen.getAllByRole('article')[0];
  expect(within(khan).getByRole('link', { name: 'Open: Khan Academy' })).toHaveAttribute(
    'href',
    'https://example.org/khan',
  );
  fireEvent.click(within(khan).getByRole('button', { name: 'Add to a course: Khan Academy' }));
  const dialog = await screen.findByRole('dialog', { name: 'Add Khan Academy to a course' });
  await within(dialog).findByRole('option', { name: 'Math 5' });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'library.addToCourse')?.payload).toEqual({
      resourceId: 'khan',
      courseId: 'm5',
    }),
  );
});
