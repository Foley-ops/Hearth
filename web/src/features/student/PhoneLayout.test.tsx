import { fireEvent, screen } from '@testing-library/react';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { mockApi, renderRoutes, studentStatus } from '../../test/render';
import { occ } from '../week/fixtures';
import { MyWork } from './MyWork';
import { StudentShell } from './StudentShell';
import { StudentToday } from './StudentToday';

const routes = [
  {
    path: '/student',
    element: <StudentShell />,
    children: [
      { path: 'today', element: <StudentToday /> },
      { path: 'work', element: <MyWork /> },
    ],
  },
];

beforeEach(() => {
  // KidPortal mockup viewport (390×844).
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: 390 });
  Object.defineProperty(window, 'innerHeight', { configurable: true, value: 844 });
  vi.stubGlobal('matchMedia', (q: string) => ({
    matches: q.includes('coarse'),
    addEventListener() {},
    removeEventListener() {},
  }));
});
afterEach(() => vi.unstubAllGlobals());

test('phone: header, Today / My work / Reading tabs at the bottom, same data', async () => {
  mockApi({
    'auth.status': studentStatus('eli'),
    'schedule.listRange': [
      occ({ blockId: 'r', start: '2026-11-12T14:00:00Z', title: 'Read-aloud', together: true, status: 'done' }),
      occ({ blockId: 'm', start: '2026-11-12T14:30:00Z', title: 'Math', studentIds: ['eli'] }),
    ],
    'assignment.list': [],
  });
  const { container } = renderRoutes(routes, '/student/today');
  expect(await screen.findByText('Hi, Eli')).toBeInTheDocument();
  expect(container.querySelector('[data-layout="phone"]')).not.toBeNull();
  expect(screen.getByRole('button', { name: 'Switch' })).toBeInTheDocument();
  expect(await screen.findByText('1 of 2 done')).toBeInTheDocument();
  expect(screen.getByRole('heading', { name: 'Today' })).toBeInTheDocument();
  const nav = screen.getByRole('navigation', { name: 'Student sections' });
  expect([...nav.querySelectorAll('a')].map((a) => a.textContent)).toEqual(['Today', 'My work', 'Reading']);
  expect(screen.queryByRole('link', { name: 'My grades' })).not.toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);

  fireEvent.click(screen.getByRole('link', { name: 'My work' }));
  expect(await screen.findByRole('heading', { name: 'My work' })).toBeInTheDocument();
  expect(screen.getByRole('link', { name: 'My work' })).toHaveAttribute('aria-current', 'page');
});
