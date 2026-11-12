import { screen, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../test/axe';
import { mockApi, renderRoutes, signedInGuardian } from '../test/render';
import { GuardianShell } from './GuardianShell';
import { Placeholder } from './Placeholder';

const routes = [
  {
    element: <GuardianShell />,
    children: [{ path: '/today', element: <Placeholder title="Today" /> }],
  },
  { path: '/setup', element: <h1>Setup page</h1> },
  { path: '/login', element: <h1>Login page</h1> },
];

const signedOut = {
  setupNeeded: false,
  signedIn: false,
  me: null,
  studentTiles: [],
  householdName: 'X',
};

test('sidebar nav order, labels, students and footer', async () => {
  signedInGuardian();
  const { container } = renderRoutes(routes, '/today');
  const nav = await screen.findByRole('navigation', { name: 'Main' });
  const links = within(nav)
    .getAllByRole('link')
    .map((a) => a.textContent);
  expect(links.slice(0, 9)).toEqual([
    'Today',
    'Week planner',
    'Lessons',
    'Gradebook',
    'Books',
    'Compliance',
    'Library',
    'Community',
    'Plugins',
  ]);
  expect(within(nav).getByRole('link', { name: 'Today' })).toHaveClass('active');
  expect(within(nav).getByText('Demo Homeschool')).toBeInTheDocument();
  expect(await within(nav).findByText('11 · 5th grade')).toBeInTheDocument();
  expect(within(nav).getByText('6 · 1st grade')).toBeInTheDocument();
  expect(within(nav).getByRole('link', { name: 'Open student portal' })).toBeInTheDocument();
  expect(within(nav).getByText(/data stored on/)).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});

test('redirects to setup on first run', async () => {
  mockApi({ 'auth.status': { ...signedOut, setupNeeded: true } });
  renderRoutes(routes, '/today');
  expect(await screen.findByText('Setup page')).toBeInTheDocument();
});

test('redirects to login when signed out', async () => {
  mockApi({ 'auth.status': signedOut });
  renderRoutes(routes, '/today');
  expect(await screen.findByText('Login page')).toBeInTheDocument();
});
