import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { mockApi, renderAt } from '../../test/render';
import { FindRequirements } from './FindRequirements';

afterEach(() => vi.restoreAllMocks());

const BASE = 'https://duckduckgo.com/?q=';

/** UI_SPEC_ADDENDUM_2 §4 (and COLLEGE_PREP §4.1), word for word, with the mockup's typographic apostrophes. */
const STEPS = [
  'Start on the college’s own admissions site. Look for its page for homeschooled applicants and its first-year course requirements. Note any extra documents it asks homeschoolers for.',
  'Find the college’s Common Data Set for the newest year. Section C5 is a table of high-school units required and recommended in each subject.',
  'Copy the units, any courses they name (like Algebra II), their test policy and the documents they ask for. Keep the page address and today’s date; requirements change, so check again before applying.',
];
const LEADS = [
  'Start on the college’s own admissions site.',
  'Find the college’s Common Data Set',
  'Copy the units, any courses they name',
];
const FOOTER =
  'Search links open in your web browser; Hearth itself fetches nothing. Hearth doesn’t know any college’s requirements and doesn’t check them. Nothing here is admissions advice.';

const typeName = (value: string) => fireEvent.change(screen.getByLabelText('College name'), { target: { value } });

test('the search links carry the college name, URL-encoded, after the configured address', async () => {
  const { container } = renderAt(<FindRequirements searchUrl={BASE} defaultOpen />);
  typeName('Sample State University');
  const web = screen.getByRole('link', { name: 'Search the web' });
  expect(web.getAttribute('href')).toBe(
    BASE + encodeURIComponent('Sample State University homeschool admission requirements'),
  );
  const cds = screen.getByRole('link', { name: 'Find its Common Data Set' });
  expect(cds.getAttribute('href')).toBe(BASE + encodeURIComponent('Sample State University common data set'));
  expect(cds.getAttribute('href')?.endsWith('common%20data%20set')).toBe(true);
  for (const a of [web, cds]) {
    expect(a).toHaveAttribute('target', '_blank');
    expect(a).toHaveAttribute('rel', 'noreferrer');
  }
  // Characters a name may hold are encoded, never passed through into the address.
  typeName('Texas A&M #1');
  expect(screen.getByRole('link', { name: 'Search the web' }).getAttribute('href')).toBe(
    BASE + 'Texas%20A%26M%20%231%20homeschool%20admission%20requirements',
  );
  expect(await axeViolations(container)).toEqual([]);
});

test('no links while the name is empty or searchUrl is ""', () => {
  const { unmount } = renderAt(<FindRequirements searchUrl={BASE} defaultOpen />);
  expect(screen.queryAllByRole('link')).toEqual([]);
  typeName('   ');
  expect(screen.queryAllByRole('link')).toEqual([]);
  typeName('Sample State University');
  expect(screen.getAllByRole('link')).toHaveLength(2);
  unmount();
  renderAt(<FindRequirements searchUrl="" defaultOpen />);
  typeName('Sample State University');
  expect(screen.queryAllByRole('link')).toEqual([]);
  // Copy search text is not a link and stays.
  expect(screen.getByRole('button', { name: 'Copy search text' })).toBeEnabled();
});

test('typing makes no call and no fetch', () => {
  const calls = mockApi({});
  const fetchSpy = vi.spyOn(globalThis, 'fetch');
  renderAt(<FindRequirements searchUrl={BASE} defaultOpen />);
  for (const v of ['S', 'Sample', 'Sample State University']) typeName(v);
  expect(screen.getByRole('link', { name: 'Search the web' })).toBeInTheDocument();
  expect(calls).toEqual([]);
  expect(fetchSpy).not.toHaveBeenCalled();
});

test('the three steps and the footer match UI_SPEC_ADDENDUM_2 §4 word for word', () => {
  renderAt(<FindRequirements searchUrl={BASE} defaultOpen />);
  const section = screen.getByRole('region', { name: 'Find a college’s requirements' });
  const items = within(section).getAllByRole('listitem');
  expect(items.map((li) => li.textContent)).toEqual(STEPS);
  // Each step's lead is bold, as in the spec and the mockup.
  expect(items.map((li) => li.querySelector('strong')?.textContent)).toEqual(LEADS);
  expect(within(section).getByText(FOOTER)).toBeInTheDocument();
});

test('Copy search text copies the name and the search words; Hide collapses the helper', async () => {
  const writeText = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
  renderAt(<FindRequirements searchUrl={BASE} defaultOpen />);
  expect(screen.getByRole('button', { name: 'Copy search text' })).toBeDisabled();
  typeName('Sample State University');
  fireEvent.click(screen.getByRole('button', { name: 'Copy search text' }));
  await waitFor(() =>
    expect(writeText).toHaveBeenCalledWith('Sample State University homeschool admission requirements'),
  );
  const toggle = screen.getByRole('button', { name: 'Hide' });
  expect(toggle).toHaveAttribute('aria-expanded', 'true');
  fireEvent.click(toggle);
  expect(screen.queryByLabelText('College name')).toBeNull();
  expect(screen.getByRole('button', { name: 'Show' })).toHaveAttribute('aria-expanded', 'false');
});

test('starts collapsed when told to (a target exists)', () => {
  renderAt(<FindRequirements searchUrl={BASE} defaultOpen={false} />);
  expect(screen.getByRole('heading', { name: 'Find a college’s requirements' })).toBeInTheDocument();
  expect(screen.queryByLabelText('College name')).toBeNull();
  fireEvent.click(screen.getByRole('button', { name: 'Show' }));
  expect(screen.getByLabelText('College name')).toBeInTheDocument();
});
