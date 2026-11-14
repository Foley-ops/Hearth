import { fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { ApiError } from '../../api/call';
import { axeViolations } from '../../test/axe';
import { renderRoutes, signedInGuardian, studentStatus, mockApi } from '../../test/render';
import { StudentShell } from '../student/StudentShell';
import { A11yProvider, applyDisplay } from './A11yProvider';
import { adultInfo, studentInfo } from './fixtures';
import { TranslateControl } from './TranslateControl';

afterEach(() => {
  vi.unstubAllGlobals();
  applyDisplay('standard');
});

const SPANISH: Record<string, string> = {
  Today: 'Hoy',
  '3 of 6 done': '3 de 6 hechas',
  'Math 5 · due Nov 14': 'Matemáticas 5 · para el 14 de nov',
};

/** The model's answer through the server: known strings translated, the rest kept. */
function translate(p: { language: string; segments: string[] }) {
  return {
    segments: p.segments.map((s, i) =>
      SPANISH[s]
        ? { i, text: p.language === 'ar' ? `ع ${SPANISH[s]}` : SPANISH[s], kept: false }
        : { i, text: s, kept: true },
    ),
  };
}

function Page() {
  return (
    <main className="page">
      <h1>Today</h1>
      <p>Math 5 · due Nov 14</p>
      <p>3 of 6 done</p>
      <div data-student-work>
        <p>My dog Rex runs fast</p>
      </div>
    </main>
  );
}

function view(path = '/today') {
  return renderRoutes(
    [
      {
        path: '*',
        element: (
          <A11yProvider>
            <nav aria-label="Main">
              <TranslateControl />
            </nav>
            <Page />
          </A11yProvider>
        ),
      },
    ],
    path,
  );
}

test('hidden when translation is off or no language is chosen', async () => {
  const calls = signedInGuardian({ 'a11y.get': adultInfo({ translateTo: 'es' }, { translate: { available: false } }) });
  const { unmount } = view();
  await waitFor(() => expect(calls.some((c) => c.command === 'a11y.get')).toBe(true));
  expect(screen.queryByRole('button', { name: 'Translate' })).toBeNull();
  unmount();
  signedInGuardian({ 'a11y.get': adultInfo({ translateTo: null }) });
  view();
  await screen.findByRole('heading', { name: 'Today' });
  await new Promise((r) => setTimeout(r, 20));
  expect(screen.queryByRole('button', { name: 'Translate' })).toBeNull();
});

test('community pages are never translated, and say why', async () => {
  const calls = signedInGuardian({ 'a11y.get': adultInfo({ translateTo: 'es' }), 'a11y.translate': translate });
  view('/community');
  expect(
    await screen.findByText("Community pages aren't translated: they hold other families' messages."),
  ).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Translate' })).toBeNull();
  expect(calls.some((c) => c.command === 'a11y.translate')).toBe(false);
});

test('translates the page in place with a banner, never student work, and Show original puts it back', async () => {
  const calls = signedInGuardian({ 'a11y.get': adultInfo({ translateTo: 'es' }), 'a11y.translate': translate });
  const { container } = view();
  fireEvent.click(await screen.findByRole('button', { name: 'Translate' }));
  expect(await screen.findByText('Translated by AI into Español. It may have mistakes.')).toBeInTheDocument();
  const main = container.querySelector('main')!;
  expect(main).toHaveAttribute('lang', 'es');
  expect(main).toHaveAttribute('dir', 'ltr');
  expect(screen.getByRole('heading', { name: 'Hoy' })).toBeInTheDocument();
  expect(screen.getByText('3 de 6 hechas')).toBeInTheDocument();
  expect(screen.getByText('My dog Rex runs fast')).toBeInTheDocument();
  const sent = calls.filter((c) => c.command === 'a11y.translate').flatMap((c) => c.payload.segments as string[]);
  expect(sent).not.toContain('My dog Rex runs fast');
  expect(sent).toContain('Today');
  expect(calls.find((c) => c.command === 'a11y.translate')?.payload.language).toBe('es');
  // The banner itself is never translated, and is announced.
  expect(
    screen
      .getByText(/Translated by AI/)
      .closest('[role="status"][class="a11y-banner"]')
      ?.closest('[data-no-translate]'),
  ).not.toBeNull();
  expect(await axeViolations(container)).toEqual([]);
  applyDisplay('easier');
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.click(screen.getByRole('button', { name: 'Show original' }));
  expect(await screen.findByRole('heading', { name: 'Today' })).toBeInTheDocument();
  expect(main).not.toHaveAttribute('lang');
  expect(screen.queryByText(/Translated by AI/)).toBeNull();
  expect(screen.getByRole('button', { name: 'Translate' })).toBeInTheDocument();
});

test('a right-to-left language sets dir="rtl" on the page', async () => {
  signedInGuardian({ 'a11y.get': adultInfo({ translateTo: 'ar' }), 'a11y.translate': translate });
  const { container } = view();
  fireEvent.click(await screen.findByRole('button', { name: 'Translate' }));
  expect(await screen.findByText('Translated by AI into العربية. It may have mistakes.')).toBeInTheDocument();
  const main = container.querySelector('main')!;
  expect(main).toHaveAttribute('dir', 'rtl');
  expect(main).toHaveAttribute('lang', 'ar');
});

test('a failure says so and leaves the page in English', async () => {
  signedInGuardian({
    'a11y.get': adultInfo({ translateTo: 'es' }),
    'a11y.translate': new ApiError('unavailable', 'Translate is turned off.', 503),
  });
  view();
  fireEvent.click(await screen.findByRole('button', { name: 'Translate' }));
  expect(await screen.findByRole('alert')).toHaveTextContent("Couldn't translate this page: Translate is turned off.");
  expect(screen.getByRole('heading', { name: 'Today' })).toBeInTheDocument();
});

test('never in the student portal, whatever a11y.get says', async () => {
  const calls = mockApi({
    'auth.status': studentStatus('eli'),
    'progress.studentView': { enabled: false },
    'helper.status': { helpers: [], assessment: false },
    // Even an answer claiming a language and translation is ignored by the portal.
    'a11y.get': { ...studentInfo({ translateTo: 'es' }), translate: { available: true }, languages: [] },
  });
  renderRoutes(
    [{ path: '/student', element: <StudentShell />, children: [{ path: 'today', element: <p>Nothing due today</p> }] }],
    '/student/today',
  );
  expect(await screen.findByText('Nothing due today')).toBeInTheDocument();
  await waitFor(() => expect(calls.some((c) => c.command === 'a11y.get')).toBe(true));
  expect(screen.queryByRole('button', { name: 'Translate' })).toBeNull();
  expect(screen.queryByText(/Translated by AI/)).toBeNull();
  expect(calls.some((c) => c.command === 'a11y.translate')).toBe(false);
});
