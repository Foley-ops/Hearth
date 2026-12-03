import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { mockApi, renderRoutes, setViewport, studentStatus } from '../../test/render';
import { AboutMe, savedText } from './AboutMe';
import { StudentShell } from './StudentShell';

afterEach(() => vi.unstubAllGlobals());

const routes = [
  {
    path: '/student',
    element: <StudentShell />,
    children: [
      { path: 'me', element: <AboutMe /> },
      { path: 'today', element: <p>today body</p> },
    ],
  },
];

const goal = (colleges: string, afterSchool: string) => ({
  studentId: 'eli',
  colleges,
  afterSchool,
  updatedAt: new Date().toISOString(),
});

function mock(initial: ReturnType<typeof goal> | null, who: 'eli' | 'june' = 'eli') {
  let stored = initial;
  return mockApi({
    'auth.status': studentStatus(who),
    'progress.studentView': { enabled: false },
    'helper.status': { helpers: [], off: null },
    'goals.mine': () => ({ goal: stored }),
    'goals.setMine': (p: { colleges: string; afterSchool: string }) => {
      stored = { ...goal(p.colleges, p.afterSchool), studentId: who };
      return { goal: stored };
    },
  });
}

test('accepts any path and requires nothing', async () => {
  setViewport(1280);
  const calls = mock(null);
  const { container } = renderRoutes(routes, '/student/me');
  expect(await screen.findByRole('heading', { level: 1, name: 'About me' })).toBeInTheDocument();
  const card = await screen.findByRole('region', { name: 'My goals' });
  // The copy of UI_SPEC_ADDENDUM_2 §6 (the mockup's typographic apostrophes).
  expect(within(card).getByText('There’s no wrong answer, and you can change it any time.')).toBeInTheDocument();
  expect(within(card).getByText('Your parent can read this. Nobody else sees it.')).toBeInTheDocument();
  const colleges = within(card).getByLabelText('Colleges I’m hoping for') as HTMLTextAreaElement;
  const after = within(card).getByLabelText('After school, I’d like to…') as HTMLTextAreaElement;
  expect(colleges.placeholder).toBe('Any you’re thinking about. It’s fine to leave this empty.');
  expect(after.placeholder).toBe(
    'Anything: college, a trade, the military, a job, an apprenticeship, travel, something else.',
  );
  expect(after.placeholder).toContain('a trade');
  expect(after.placeholder).toContain('the military');
  // Nothing is required, and there is no list of colleges or suggestions to pick from.
  for (const field of [colleges, after]) {
    expect(field.required).toBe(false);
    expect(field).not.toHaveAttribute('aria-required');
    expect(field).not.toHaveAttribute('list');
    expect(field.value).toBe('');
  }
  for (const role of ['combobox', 'listbox', 'option', 'list', 'listitem']) {
    expect(within(card).queryAllByRole(role)).toEqual([]);
  }
  expect(container.querySelector('datalist, select')).toBeNull();
  expect(await axeViolations(container)).toEqual([]);

  // Save with both fields empty: it saves, and says so.
  expect(within(card).getByRole('status')).toHaveTextContent('');
  fireEvent.click(within(card).getByRole('button', { name: 'Save' }));
  await waitFor(() => expect(within(card).getByRole('status')).toHaveTextContent('Saved just now'));
  expect(calls.filter((c) => c.command === 'goals.setMine').map((c) => c.payload)).toEqual([
    { colleges: '', afterSchool: '' },
  ]);

  // Any path at all, in the child's own words, saved as typed; editing clears "Saved".
  fireEvent.change(after, { target: { value: 'Fix cars like Grandpa, or something else\nlater' } });
  expect(within(card).getByRole('status')).toHaveTextContent('');
  fireEvent.click(within(card).getByRole('button', { name: 'Save' }));
  await waitFor(() => expect(within(card).getByRole('status')).toHaveTextContent('Saved just now'));
  expect(calls.filter((c) => c.command === 'goals.setMine').at(-1)?.payload).toEqual({
    colleges: '',
    afterSchool: 'Fix cars like Grandpa, or something else\nlater',
  });
  // No autosave while typing, no AI, nothing about colleges, grades or credits fetched.
  expect(calls.filter((c) => c.command === 'goals.setMine')).toHaveLength(2);
  const asked = calls.map((c) => c.command);
  for (const cmd of asked) {
    expect(cmd).not.toMatch(/^(ai\.|college\.|transcript\.|course\.|grade|tutor\.|draft\.)/);
  }
});

test('counts to 1,000', async () => {
  setViewport(1280);
  mock(goal('Somewhere with a good robotics team.', ''));
  renderRoutes(routes, '/student/me');
  const card = await screen.findByRole('region', { name: 'My goals' });
  const colleges = (await within(card).findByLabelText('Colleges I’m hoping for')) as HTMLTextAreaElement;
  const after = within(card).getByLabelText('After school, I’d like to…') as HTMLTextAreaElement;
  // The stored text and its count; the counters describe their fields.
  expect(colleges.value).toBe('Somewhere with a good robotics team.');
  expect(colleges).toHaveAccessibleDescription('36 / 1,000');
  expect(after).toHaveAccessibleDescription('0 / 1,000');
  // Counted in characters, as the server counts them: an emoji is one character and is never cut in half.
  fireEvent.change(colleges, { target: { value: '🎓'.repeat(999) + 'ab' } });
  expect(colleges.value).toBe('🎓'.repeat(999) + 'a');
  expect(colleges).toHaveAccessibleDescription('1,000 / 1,000');
  fireEvent.change(colleges, { target: { value: 'x'.repeat(999) + '🎓🎓' } });
  expect(colleges.value).toBe('x'.repeat(999) + '🎓');
  fireEvent.change(colleges, { target: { value: '🎓🎓🎓' } });
  expect(colleges).toHaveAccessibleDescription('3 / 1,000');
  fireEvent.change(after, { target: { value: 'a'.repeat(999) } });
  expect(after).toHaveAccessibleDescription('999 / 1,000');
  fireEvent.change(after, { target: { value: 'b'.repeat(1000) } });
  expect(after).toHaveAccessibleDescription('1,000 / 1,000');
  // More than 1,000 (a paste) is cut to 1,000.
  fireEvent.change(after, { target: { value: 'c'.repeat(1200) } });
  expect(after.value).toBe('c'.repeat(1000));
  expect(after).toHaveAccessibleDescription('1,000 / 1,000');
});

test('"Saved" reads just now, minutes ago, then the date', () => {
  const at = Date.parse('2026-11-28T15:00:00Z');
  expect(savedText('2026-11-28T15:00:00Z', at + 20_000)).toBe('Saved just now');
  expect(savedText('2026-11-28T15:00:00Z', at + 60_000)).toBe('Saved 1 minute ago');
  expect(savedText('2026-11-28T15:00:00Z', at + 2 * 60_000)).toBe('Saved 2 minutes ago');
  expect(savedText('2026-11-28T15:00:00Z', at + 3 * 86_400_000)).toBe('Saved Nov 28');
});

test('About me is the last portal tab on desktop and tablet, not on the phone', async () => {
  setViewport(1280);
  mock(null);
  const desktop = renderRoutes(routes, '/student/today');
  await screen.findByText('today body');
  const nav = screen.getByRole('navigation', { name: 'Student portal' });
  const links = within(nav).getAllByRole('link');
  expect(links.at(-1)).toHaveTextContent('About me');
  expect(links.at(-1)).toHaveAttribute('href', '/student/me');
  desktop.unmount();

  setViewport(390, true);
  const phone = renderRoutes(routes, '/student/today');
  await screen.findByText('today body');
  expect(screen.queryByRole('link', { name: 'About me' })).toBeNull();
  phone.unmount();
});

test('the younger layout: the page brings a way back to the day', async () => {
  setViewport(1280);
  mock(null, 'june');
  const { container } = renderRoutes(routes, '/student/me');
  expect(await screen.findByRole('heading', { level: 1, name: 'About me' })).toBeInTheDocument();
  expect(container.querySelector('[data-layout="young"] .about-me')).not.toBeNull();
  expect(screen.getByRole('link', { name: 'Back to my day' })).toHaveAttribute('href', '/student/today');
  expect(((await screen.findByLabelText('Colleges I’m hoping for')) as HTMLTextAreaElement).value).toBe('');
});
