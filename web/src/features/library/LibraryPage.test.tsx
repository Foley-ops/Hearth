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

test('link check off (the default): the header says so; an unchecked link can still be opened', async () => {
  signedInGuardian({
    'library.resources': [
      res('ol', 'Open Library', 'Free', ['Books'], ['Online'], 'unchecked'),
      res('map', 'MAP Growth via Homeschool Boss', '$60 / season', ['Placement'], [], 'unreachable'),
    ],
    'library.linkCheck': { on: false },
  });
  renderRoutes(routes, '/library');
  expect(await screen.findByText('Curated packs · link checking is off')).toBeInTheDocument();
  const [ol, map] = screen.getAllByRole('article');
  expect(within(ol).getByText('Link not checked yet')).toBeInTheDocument();
  expect(within(ol).getByRole('link', { name: 'Open: Open Library' })).toHaveAttribute(
    'href',
    'https://example.org/ol',
  );
  expect(within(map).getByText(/Link not working/)).toBeInTheDocument();
  expect(within(map).queryByRole('link', { name: /Open/ })).not.toBeInTheDocument();
});

test('link check not known yet (loading or failed): the header claims neither', async () => {
  signedInGuardian({ 'library.resources': resources });
  renderRoutes(routes, '/library');
  expect(await screen.findByRole('heading', { name: 'Khan Academy' })).toBeInTheDocument();
  expect(screen.queryByText(/every link checked weekly/)).toBeNull();
  expect(screen.queryByText(/link checking is off/)).toBeNull();
});

test('link check on: the header says every link is checked weekly', async () => {
  signedInGuardian({ 'library.resources': resources, 'library.linkCheck': { on: true } });
  renderRoutes(routes, '/library');
  expect(await screen.findByText('Curated packs · every link checked weekly')).toBeInTheDocument();
});

test('find materials (AI): hidden when off; needs a topic; a click sends topic, grade and budget', async () => {
  const off = signedInGuardian({
    'library.resources': resources,
    'ai.features': { features: [], inbox: true },
  });
  const view = renderRoutes(routes, '/library');
  expect(await screen.findByRole('heading', { name: 'Khan Academy' })).toBeInTheDocument();
  await waitFor(() => expect(off.some((c) => c.command === 'ai.features')).toBe(true));
  expect(screen.queryByRole('heading', { name: 'Find materials with AI' })).toBeNull();
  expect(screen.queryByLabelText('Topic')).toBeNull();
  expect(screen.queryByRole('button', { name: 'Find materials (AI)' })).toBeNull();
  expect(screen.getAllByRole('article')).toHaveLength(3);
  view.unmount();

  const calls = signedInGuardian({
    'library.resources': resources,
    'ai.features': { features: [{ key: 'resource_finder', label: 'Resource finder' }], inbox: true },
    'ai.run': { runId: 'run1' },
    'ai.run.poll': {
      seq: 1,
      done: true,
      result: { draftIds: ['d1'], summary: 'Materials for fractions', status: 'pending' },
      error: null,
    },
  });
  const { container } = renderRoutes(routes, '/library');
  const find = await screen.findByRole('button', { name: 'Find materials (AI)' });
  expect(find).toBeDisabled();
  expect(screen.getByLabelText('Topic')).toHaveAccessibleDescription(/Don't include health or learning details/);
  fireEvent.change(screen.getByLabelText('Topic'), { target: { value: ' f ' } });
  expect(find).toBeDisabled();
  fireEvent.change(screen.getByLabelText('Topic'), { target: { value: ' fractions ' } });
  fireEvent.change(screen.getByLabelText('Grade'), { target: { value: '5' } });
  fireEvent.change(screen.getByLabelText('Budget'), { target: { value: 'free' } });
  expect(find).toBeEnabled();
  fireEvent.click(find);
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'resource_finder', input: { topic: 'fractions', grade: '5', budget: 'free' } },
    }),
  );
  expect(await screen.findByText(/Draft ready: Materials for fractions/)).toBeInTheDocument();
  expect(screen.getAllByRole('article')).toHaveLength(3);
  expect(await axeViolations(container)).toEqual([]);
});

test('find materials (AI): a topic naming a learning difference warns, and still finds', async () => {
  const calls = signedInGuardian({
    'library.resources': resources,
    'ai.features': { features: [{ key: 'resource_finder', label: 'Resource finder' }], inbox: true },
    'ai.sensitiveCheck': (p: { text: string }) => ({
      classes: /dyslexia/i.test(p.text) ? ['D3'] : [],
      categories: [],
    }),
    'ai.run': { runId: 'run1' },
    'ai.run.poll': {
      seq: 1,
      done: true,
      result: { draftIds: ['d1'], summary: 'Materials for reading', status: 'pending' },
      error: null,
    },
  });
  renderRoutes(routes, '/library');
  const topic = await screen.findByLabelText('Topic');
  fireEvent.change(topic, { target: { value: '5th grade fractions' } });
  await waitFor(() =>
    expect(calls).toContainEqual({ command: 'ai.sensitiveCheck', payload: { text: '5th grade fractions' } }),
  );
  expect(screen.queryByText(/This may include/)).toBeNull();
  fireEvent.change(topic, { target: { value: 'reading help, he has dyslexia' } });
  expect(await screen.findByText(/This may include health or learning details \(D3\)/)).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Find materials (AI)' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: {
        feature: 'resource_finder',
        input: { topic: 'reading help, he has dyslexia', grade: '', budget: 'any' },
      },
    }),
  );
  // Clearing the words clears the warning.
  fireEvent.change(topic, { target: { value: '' } });
  await waitFor(() => expect(screen.queryByText(/This may include/)).toBeNull());
});

test('find materials (AI): an old warning never shows under new words while their check is pending', async () => {
  let release: (v: unknown) => void = () => undefined;
  signedInGuardian({
    'library.resources': resources,
    'ai.features': { features: [{ key: 'resource_finder', label: 'Resource finder' }], inbox: true },
    'ai.sensitiveCheck': (p: { text: string }) =>
      /dyslexia/i.test(p.text)
        ? { classes: ['D3'], categories: [] }
        : new Promise((resolve) => {
            release = resolve;
          }),
  });
  renderRoutes(routes, '/library');
  const topic = await screen.findByLabelText('Topic');
  fireEvent.change(topic, { target: { value: 'reading help, he has dyslexia' } });
  expect(await screen.findByText(/This may include health or learning details \(D3\)/)).toBeInTheDocument();
  // Typing on past a whole word keeps the warning (no flicker) until the next check answers.
  fireEvent.change(topic, { target: { value: 'reading help, he has dyslexia and' } });
  expect(screen.getByText(/This may include health or learning details \(D3\)/)).toBeInTheDocument();
  // Cleared, then innocent words: no warning at once, before their check has answered.
  fireEvent.change(topic, { target: { value: '' } });
  fireEvent.change(topic, { target: { value: 'fractions' } });
  expect(screen.queryByText(/This may include/)).toBeNull();
  // Rewritten without the term (no clear in between): no warning either.
  fireEvent.change(topic, { target: { value: 'reading help, he has dyslexia' } });
  expect(await screen.findByText(/This may include health or learning details \(D3\)/)).toBeInTheDocument();
  fireEvent.change(topic, { target: { value: 'reading help, he has' } });
  expect(screen.queryByText(/This may include/)).toBeNull();
  release({ classes: [], categories: [] });
  await waitFor(() => expect(screen.queryByText(/This may include/)).toBeNull());
});
