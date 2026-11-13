import { fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { mockApi, renderRoutes, signedInGuardian } from '../../test/render';
import { StudentsSettings } from '../settings/StudentsSettings';
import { LoginPage } from './LoginPage';
import { SetupPage } from './SetupPage';

afterEach(() => localStorage.clear());

const hostedOut = {
  setupNeeded: false,
  hosted: true,
  signedIn: false,
  me: null,
  studentTiles: [{ id: 'eli', displayName: 'Eli', color: '#2f6f8f' }],
  householdName: 'Demo Homeschool',
};

test('hosted login: the household code rides along with the PIN, and parents can sign up', async () => {
  window.history.pushState({}, '', '/login?student=1&household=abcdefgh23');
  const calls = mockApi({ 'auth.status': hostedOut, 'auth.loginStudentPin': {} });
  const { container } = renderRoutes(
    [
      { path: '/login', element: <LoginPage /> },
      { path: '/signup', element: <SetupPage signup /> },
      { path: '/student/today', element: <h1>Student today</h1> },
    ],
    '/login?student=1&household=abcdefgh23',
  );
  await waitFor(() => expect(calls).toContainEqual({ command: 'auth.status', payload: { household: 'abcdefgh23' } }));
  expect(await screen.findByRole('link', { name: 'Create a household' })).toHaveAttribute('href', '/signup');
  fireEvent.click(screen.getByRole('button', { name: /Eli/ }));
  for (const d of '1234') fireEvent.click(screen.getByRole('button', { name: d }));
  fireEvent.click(screen.getByRole('button', { name: 'Go' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'auth.loginStudentPin',
      payload: { studentId: 'eli', pin: '1234', household: 'abcdefgh23' },
    }),
  );
  expect(await screen.findByRole('heading', { name: 'Student today' })).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
  window.history.pushState({}, '', '/');
});

test('sign-up page for a hosted Hearth', async () => {
  mockApi({ 'auth.status': { ...hostedOut, studentTiles: [], jurisdictions: [{ id: 'US-TX', name: 'Texas' }] } });
  renderRoutes([{ path: '/signup', element: <SetupPage signup /> }], '/signup');
  expect(await screen.findByRole('heading', { name: 'Create your household' })).toBeInTheDocument();
});

test('guardians see the student sign-in link on a hosted Hearth', async () => {
  signedInGuardian({
    'auth.status': { ...hostedOut, signedIn: true, me: { role: 'guardian' } },
    'household.signinCode': { code: 'abcdefgh23', path: '/login?student=1&household=abcdefgh23' },
  });
  renderRoutes([{ path: '/settings/students', element: <StudentsSettings /> }], '/settings/students');
  expect(await screen.findByText(/\/login\?student=1&household=abcdefgh23$/)).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Make a new link' })).toBeInTheDocument();
});
