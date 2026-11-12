import { fireEvent, screen } from '@testing-library/react';
import { expect, test } from 'vitest';
import { ApiError } from '../../api/call';
import { axeViolations } from '../../test/axe';
import { mockApi, renderRoutes } from '../../test/render';
import { LoginPage } from './LoginPage';

const status = {
  setupNeeded: false,
  signedIn: false,
  me: null,
  householdName: 'Demo Homeschool',
  studentTiles: [
    { id: 'eli', displayName: 'Eli', color: 'blue' },
    { id: 'june', displayName: 'June', color: 'amber' },
  ],
};

const routes = [
  { path: '/login', element: <LoginPage /> },
  { path: '/today', element: <h1>Guardian today</h1> },
  { path: '/student/today', element: <h1>Student today</h1> },
];

test('guardian signs in', async () => {
  const calls = mockApi({ 'auth.status': status, 'auth.login': { role: 'guardian' } });
  const { container } = renderRoutes(routes, '/login');
  fireEvent.change(await screen.findByLabelText('Login'), { target: { value: 'nick' } });
  fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'a long password' } });
  fireEvent.click(screen.getByRole('button', { name: 'Sign in' }));
  expect(await screen.findByText('Guardian today')).toBeInTheDocument();
  expect(calls.find((c) => c.command === 'auth.login')?.payload).toEqual({
    login: 'nick',
    password: 'a long password',
  });
  expect(await axeViolations(container)).toEqual([]);
});

test('student picks a tile and enters a PIN on the keypad', async () => {
  const calls = mockApi({ 'auth.status': status, 'auth.loginStudentPin': { role: 'student' } });
  renderRoutes(routes, '/login');
  fireEvent.click(await screen.findByRole('button', { name: 'June' }));
  for (const k of ['2', '2', '2', '2']) fireEvent.click(screen.getByRole('button', { name: k }));
  fireEvent.click(screen.getByRole('button', { name: 'Go' }));
  expect(await screen.findByText('Student today')).toBeInTheDocument();
  expect(calls.find((c) => c.command === 'auth.loginStudentPin')?.payload).toEqual({
    studentId: 'june',
    pin: '2222',
  });
});

test('lockout message is shown', async () => {
  mockApi({
    'auth.status': status,
    'auth.loginStudentPin': new ApiError(
      'forbidden',
      'Too many tries. Ask a grown-up, or wait 5 minutes.',
      403,
    ),
  });
  renderRoutes(routes, '/login');
  fireEvent.click(await screen.findByRole('button', { name: 'Eli' }));
  for (const k of ['1', '2', '3', '4']) fireEvent.click(screen.getByRole('button', { name: k }));
  fireEvent.click(screen.getByRole('button', { name: 'Go' }));
  expect(await screen.findByRole('alert')).toHaveTextContent('Too many tries');
});
