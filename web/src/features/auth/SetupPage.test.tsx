import { fireEvent, screen } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { mockApi, renderRoutes } from '../../test/render';
import { SetupPage } from './SetupPage';

const status = {
  setupNeeded: true,
  signedIn: false,
  me: null,
  studentTiles: [],
  householdName: null,
  jurisdictions: [{ id: 'US-TX', name: 'Texas' }],
};

const routes = [
  { path: '/setup', element: <SetupPage /> },
  { path: '/today', element: <h1>Today page</h1> },
];

test('validates, calls auth.setupGuardian and goes to Today', async () => {
  let done = false;
  const calls = mockApi({
    'auth.status': () => (done ? { ...status, setupNeeded: false, signedIn: true } : status),
    'auth.setupGuardian': () => {
      done = true;
      return { role: 'guardian', csrfToken: 'x' };
    },
  });
  const { container } = renderRoutes(routes, '/setup');
  expect(await screen.findByRole('heading', { name: 'Set up Hearth' })).toBeInTheDocument();
  expect(await screen.findByRole('option', { name: 'Texas' })).toBeInTheDocument();
  expect(screen.getByLabelText('State')).toHaveDisplayValue('Texas');
  expect(await axeViolations(container)).toEqual([]);

  fireEvent.click(screen.getByRole('button', { name: 'Create household' }));
  expect(await screen.findByText('Password must be at least 8 characters')).toBeInTheDocument();

  fireEvent.change(screen.getByLabelText('Your name'), { target: { value: 'Nick' } });
  fireEvent.change(screen.getByLabelText('Login'), { target: { value: 'nick' } });
  fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'a long password' } });
  fireEvent.change(screen.getByLabelText('Household name'), {
    target: { value: 'Foley Homeschool' },
  });
  fireEvent.click(screen.getByRole('button', { name: 'Create household' }));
  expect(await screen.findByText('Today page')).toBeInTheDocument();
  const setup = calls.find((c) => c.command === 'auth.setupGuardian');
  expect(setup?.payload).toMatchObject({
    guardianName: 'Nick',
    login: 'nick',
    householdName: 'Foley Homeschool',
    jurisdictionId: 'US-TX',
  });
  expect(typeof setup?.payload.timezone).toBe('string');
});
