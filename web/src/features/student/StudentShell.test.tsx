import { screen } from '@testing-library/react';
import { afterEach, describe, expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { fixtures, mockApi, renderRoutes } from '../../test/render';
import { pickLayout, StudentShell } from './StudentShell';

export function studentStatus(id: 'eli' | 'june', overrides: Record<string, unknown> = {}) {
  const s = fixtures.students.find((x) => x.id === id)!;
  return {
    setupNeeded: false,
    signedIn: true,
    studentTiles: [],
    householdName: 'Demo Homeschool',
    me: {
      ...fixtures.me,
      role: 'student',
      user: { id: 'u-' + id, displayName: s.displayName, role: 'student', studentId: id },
      student: { ...s, ...overrides },
    },
  };
}

function setViewport(width: number, coarse = false) {
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: width });
  vi.stubGlobal('matchMedia', (q: string) => ({
    matches: coarse && q.includes('coarse'),
    addEventListener() {},
    removeEventListener() {},
  }));
}

afterEach(() => vi.unstubAllGlobals());

describe('pickLayout', () => {
  test.each([
    [1280, false, false, 'desktop'],
    [1280, true, false, 'tablet'],
    [1024, false, false, 'tablet'],
    [600, false, false, 'tablet'],
    [599, false, false, 'phone'],
    [390, true, false, 'phone'],
    [1280, false, true, 'young'],
    [390, false, true, 'young'],
  ])('%i px, coarse %s, simplified %s → %s', (w, c, s, want) => {
    expect(pickLayout(w as number, c as boolean, s as boolean)).toBe(want);
  });
});

const routes = [
  { path: '/student', element: <StudentShell />, children: [{ path: 'today', element: <p>today body</p> }] },
];

test('desktop layout: portal tabs, never guardian navigation', async () => {
  setViewport(1280);
  mockApi({ 'auth.status': studentStatus('eli') });
  const { container } = renderRoutes(routes, '/student/today');
  expect(await screen.findByText('today body')).toBeInTheDocument();
  expect(container.querySelector('[data-layout="desktop"]')).not.toBeNull();
  for (const label of ['Today', 'Assignments', 'Books', 'My grades', 'Portfolio']) {
    expect(screen.getByRole('link', { name: label })).toBeInTheDocument();
  }
  expect(screen.queryByRole('link', { name: 'Gradebook' })).not.toBeInTheDocument();
  expect(screen.queryByRole('link', { name: 'Compliance' })).not.toBeInTheDocument();
  expect(screen.getByText('Student portal · Demo Homeschool')).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});

test('tablet, phone and younger-student layouts', async () => {
  setViewport(900);
  mockApi({ 'auth.status': studentStatus('eli') });
  const tablet = renderRoutes(routes, '/student/today');
  expect(await screen.findByText('today body')).toBeInTheDocument();
  expect(tablet.container.querySelector('[data-layout="tablet"]')).not.toBeNull();
  tablet.unmount();

  setViewport(390, true);
  const phone = renderRoutes(routes, '/student/today');
  expect(await screen.findByText('Hi, Eli')).toBeInTheDocument();
  expect(phone.container.querySelector('[data-layout="phone"]')).not.toBeNull();
  expect(screen.getByRole('link', { name: 'My work' })).toBeInTheDocument();
  phone.unmount();

  setViewport(1280);
  mockApi({ 'auth.status': studentStatus('june') });
  const young = renderRoutes(routes, '/student/today');
  expect(await screen.findByText('today body')).toBeInTheDocument();
  expect(young.container.querySelector('[data-layout="young"]')).not.toBeNull();
});
