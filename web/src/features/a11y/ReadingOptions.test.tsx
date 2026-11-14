import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { mockApi, renderRoutes, setViewport, studentStatus } from '../../test/render';
import { StudentShell } from '../student/StudentShell';
import { YoungToday } from '../student/YoungToday';
import { applyDisplay } from './A11yProvider';
import { setter, studentInfo } from './fixtures';

afterEach(() => {
  vi.unstubAllGlobals();
  applyDisplay('standard');
});

function portal(width: number, coarse: boolean, who: 'eli' | 'june' = 'eli', prefs = {}) {
  setViewport(width, coarse);
  const info = studentInfo(prefs);
  const calls = mockApi({
    'auth.status': studentStatus(who),
    'progress.studentView': { enabled: false },
    'helper.status': { helpers: [], assessment: false },
    'speech.available': { read: false, listen: false },
    'a11y.get': () => info,
    'a11y.set': setter(info),
    'today.student': { date: '2026-11-14', occurrences: [], assignments: [], reading: [] },
    'schedule.student': [],
    'assignment.list': [],
    'reading.list': [],
  });
  const view = renderRoutes(
    [
      {
        path: '/student',
        element: <StudentShell />,
        children: [{ path: 'today', element: who === 'june' ? <YoungToday /> : <p>Nothing due today</p> }],
      },
    ],
    '/student/today',
  );
  return { calls, info, ...view };
}

describe.each([
  ['desktop', 1280, false],
  ['tablet', 820, true],
] as const)('reading options on the %s layout', (layout, width, coarse) => {
  test('the student turns on easier text and the Hear it button herself; no translation', async () => {
    const { calls, container } = portal(width, coarse);
    expect(await screen.findByText('Nothing due today')).toBeInTheDocument();
    expect(container.querySelector(`[data-layout="${layout}"]`)).not.toBeNull();
    expect(screen.queryByRole('button', { name: 'Hear it' })).toBeNull();
    const aa = screen.getByRole('button', { name: 'Reading options' });
    expect(aa).toHaveAttribute('aria-expanded', 'false');
    fireEvent.click(aa);
    const pop = screen.getByRole('group', { name: 'Reading options' });
    expect(
      within(pop)
        .getAllByRole('checkbox')
        .map((c) => c.closest('label')?.textContent),
    ).toEqual(['Easier-to-read text', 'Show the Hear it button']);
    expect(within(pop).queryByText(/Translate/)).toBeNull();
    expect(await axeViolations(container)).toEqual([]);
    fireEvent.click(within(pop).getByRole('checkbox', { name: 'Easier-to-read text' }));
    await waitFor(() => expect(document.documentElement.dataset.display).toBe('easier'));
    fireEvent.click(within(pop).getByRole('checkbox', { name: 'Show the Hear it button' }));
    expect(await screen.findByRole('button', { name: 'Hear it' })).toBeInTheDocument();
    expect(calls.filter((c) => c.command === 'a11y.set').map((c) => c.payload)).toEqual([
      { display: 'easier' },
      { showReadAloud: true },
    ]);
    expect(calls.some((c) => c.command === 'a11y.translate')).toBe(false);
    expect(await axeViolations(container)).toEqual([]);
    fireEvent.keyDown(document, { key: 'Escape' });
    expect(screen.queryByRole('group', { name: 'Reading options' })).toBeNull();
  });
});

test('the younger layout has Aa beside Hear it', async () => {
  const { container } = portal(820, true, 'june', { showReadAloud: true });
  await waitFor(() => expect(container.querySelector('[data-layout="young"]')).not.toBeNull());
  const aa = await screen.findByRole('button', { name: 'Reading options' });
  expect(aa.closest('header')).not.toBeNull();
  fireEvent.click(aa);
  expect(screen.getByRole('checkbox', { name: 'Easier-to-read text' })).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});
