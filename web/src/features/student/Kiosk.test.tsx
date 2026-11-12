import { screen } from '@testing-library/react';
import { afterEach, expect, test } from 'vitest';
import { mockApi, renderRoutes, studentStatus } from '../../test/render';
import { isKiosk } from './Kiosk';
import { StudentShell } from './StudentShell';

const w = window as { __HEARTH_KIOSK__?: boolean };
afterEach(() => delete w.__HEARTH_KIOSK__);

const routes = [{ path: '/student', element: <StudentShell />, children: [{ path: 'today', element: <p>today</p> }] }];

test('a desktop student window has no sign-out button', async () => {
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1280 });
  mockApi({ 'auth.status': studentStatus('eli') });
  const first = renderRoutes(routes, '/student/today');
  expect(await screen.findByRole('button', { name: 'Sign out' })).toBeInTheDocument();
  first.unmount();

  w.__HEARTH_KIOSK__ = true;
  expect(isKiosk()).toBe(true);
  renderRoutes(routes, '/student/today');
  expect(await screen.findByText('today')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Sign out' })).not.toBeInTheDocument();
});
