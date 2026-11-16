import { QueryClientProvider } from '@tanstack/react-query';
import { render } from '@testing-library/react';
import type { ReactElement } from 'react';
import { createMemoryRouter, RouterProvider, type RouteObject } from 'react-router';
import { ApiError, setTestHandler } from '../api/call';
import { vi } from 'vitest';
import { ToastProvider } from '../components';
import { HearthQueryClient } from '../app/providers';

// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Payload = any;
export type Handlers = Record<string, unknown>;

/** Answer API calls from `handlers` (a value, or a function of the payload). Records every call. */
export function mockApi(handlers: Handlers) {
  const calls: { command: string; payload: Payload }[] = [];
  setTestHandler(async (command, payload) => {
    calls.push({ command, payload });
    if (!(command in handlers)) throw new ApiError('not_found', 'no mock for ' + command, 404);
    const h = handlers[command];
    const v = typeof h === 'function' ? await (h as (p: Payload) => unknown)(payload) : h;
    if (v instanceof ApiError) throw v;
    return v === undefined ? v : structuredClone(v);
  });
  return calls;
}

export function wrap(ui: ReactElement) {
  const qc = new HearthQueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  return (
    <QueryClientProvider client={qc}>
      <ToastProvider>{ui}</ToastProvider>
    </QueryClientProvider>
  );
}

/** Render routes at `path` with a fresh query cache, toasts and router. */
export function renderRoutes(routes: RouteObject[], path: string) {
  const router = createMemoryRouter(routes, { initialEntries: [path] });
  return { router, ...render(wrap(<RouterProvider router={router} />)) };
}

/** Render one element at `path` (wrapped in a single catch-all route). */
export function renderAt(ui: ReactElement, path = '/') {
  return renderRoutes([{ path: '*', element: ui }], path);
}

export const fixtures = {
  me: {
    user: { id: 'u1', displayName: 'Nick', role: 'guardian', studentId: null },
    role: 'guardian',
    household: { id: 'h1', name: 'Demo Homeschool', timezone: 'America/Chicago' },
    student: null,
    csrfToken: 'csrf',
  },
  students: [
    {
      id: 'eli',
      householdId: 'h1',
      displayName: 'Eli',
      birthdate: '2015-09-01',
      gradeLabel: '5th grade',
      color: 'blue',
      simplifiedMode: false,
      canSeeGrades: true,
      canSelfMark: true,
      archived: false,
      age: 11,
      hasPin: true,
    },
    {
      id: 'june',
      householdId: 'h1',
      displayName: 'June',
      birthdate: '2020-03-01',
      gradeLabel: '1st grade',
      color: 'amber',
      simplifiedMode: true,
      canSeeGrades: true,
      canSelfMark: true,
      archived: false,
      age: 6,
      hasPin: true,
    },
  ],
};

export function signedInGuardian(extra: Handlers = {}) {
  return mockApi({
    'auth.status': {
      setupNeeded: false,
      signedIn: true,
      me: fixtures.me,
      studentTiles: [],
      householdName: 'Demo Homeschool',
    },
    'student.list': fixtures.students,
    ...extra,
  });
}

/** `auth.status` for a signed-in student (fixtures Eli or June). */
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

/** Pretend the window is `width` px wide, with a touch (coarse) pointer or not, for the student
 * portal's layout choice (`pickLayout`). Undo with `vi.unstubAllGlobals()`. */
export function setViewport(width: number, coarse = false) {
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: width });
  vi.stubGlobal('matchMedia', (q: string) => ({
    matches: coarse && q.includes('coarse'),
    addEventListener() {},
    removeEventListener() {},
  }));
}
