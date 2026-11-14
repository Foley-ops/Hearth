import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderRoutes, signedInGuardian } from '../../test/render';
import { SettingsPage } from '../settings/SettingsPage';
import { A11yProvider, applyDisplay, type A11yInfo } from './A11yProvider';
import { adultInfo, setter } from './fixtures';

afterEach(() => applyDisplay('standard'));

function view(info: A11yInfo) {
  const calls = signedInGuardian({ 'a11y.get': () => info, 'a11y.set': setter(info) });
  const r = renderRoutes(
    [
      {
        path: '/settings/*',
        element: (
          <A11yProvider>
            <SettingsPage />
          </A11yProvider>
        ),
      },
    ],
    '/settings/accessibility',
  );
  return { calls, ...r };
}

test('Settings → Accessibility: every control calls a11y.set, and languages show in their own names', async () => {
  const info = adultInfo();
  const { calls, container } = view(info);
  expect(await screen.findByRole('heading', { name: 'Accessibility' })).toBeInTheDocument();
  expect(screen.getByRole('link', { name: 'Accessibility' })).toHaveAttribute('href', '/settings/accessibility');
  const display = screen.getByRole('group', { name: 'Display' });
  fireEvent.click(within(display).getByRole('button', { name: 'Easier to read' }));
  await waitFor(() => expect(document.documentElement.dataset.display).toBe('easier'));
  expect(within(display).getByRole('button', { name: 'Easier to read' })).toHaveAttribute('aria-pressed', 'true');
  fireEvent.click(screen.getByRole('checkbox', { name: 'Show a Read aloud button' }));
  fireEvent.click(screen.getByRole('checkbox', { name: 'Voice typing' }));
  const select = screen.getByRole('combobox', { name: 'Translate pages into' });
  expect(
    within(select)
      .getAllByRole('option')
      .map((o) => o.textContent),
  ).toEqual(["Don't translate", 'Español', 'Tiếng Việt', 'العربية']);
  fireEvent.change(select, { target: { value: 'vi' } });
  await waitFor(() => expect(calls.filter((c) => c.command === 'a11y.set')).toHaveLength(4));
  expect(calls.filter((c) => c.command === 'a11y.set').map((c) => c.payload)).toEqual([
    { display: 'easier' },
    { showReadAloud: true },
    { voiceTyping: true },
    { translateTo: 'vi' },
  ]);
  expect(screen.getByText(/Student work and notes are never sent/)).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.change(select, { target: { value: '' } });
  await waitFor(() =>
    expect(calls.filter((c) => c.command === 'a11y.set').at(-1)?.payload).toEqual({ translateTo: null }),
  );
});

test('voice typing is disabled, with the reason, when the feature is off or speech isn’t set up', async () => {
  const off = adultInfo({}, { voiceTyping: { featureOn: false, speechReady: true, available: false, on: false } });
  const first = view(off);
  const box = await screen.findByRole('checkbox', { name: 'Voice typing' });
  expect(box).toBeDisabled();
  expect(screen.getByText('Turn on Voice typing in Settings → AI → Features.')).toBeInTheDocument();
  expect(await axeViolations(first.container)).toEqual([]);
  first.unmount();
  view(adultInfo({}, { voiceTyping: { featureOn: true, speechReady: false, available: false, on: false } }));
  expect(await screen.findByText('Speech isn’t set up on this computer.'.replace('’', "'"))).toBeInTheDocument();
  expect(screen.getByRole('checkbox', { name: 'Voice typing' })).toBeDisabled();
});
