import { fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { mockApi, renderAt, signedInGuardian } from '../../test/render';
import { A11yProvider, applyDisplay, useA11y } from './A11yProvider';
import { adultInfo, setter } from './fixtures';

afterEach(() => applyDisplay('standard'));

function Probe() {
  const { prefs, set } = useA11y();
  return (
    <main>
      <h1>Display: {prefs.display}</h1>
      <button type="button" onClick={() => void set({ display: prefs.display === 'easier' ? 'standard' : 'easier' })}>
        Switch
      </button>
    </main>
  );
}

test('the display comes from the person’s preferences and switching back clears it', async () => {
  const info = adultInfo({ display: 'easier' });
  const calls = signedInGuardian({ 'a11y.get': () => info, 'a11y.set': setter(info) });
  const { container } = renderAt(
    <A11yProvider>
      <Probe />
    </A11yProvider>,
  );
  expect(await screen.findByRole('heading', { name: 'Display: easier' })).toBeInTheDocument();
  expect(document.documentElement.dataset.display).toBe('easier');
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.click(screen.getByRole('button', { name: 'Switch' }));
  expect(await screen.findByRole('heading', { name: 'Display: standard' })).toBeInTheDocument();
  expect(document.documentElement.dataset.display).toBe('standard');
  expect(calls.find((c) => c.command === 'a11y.set')?.payload).toEqual({ display: 'standard' });
  expect(await axeViolations(container)).toEqual([]);
});

test('signed out: standard, and a11y.get is never asked', async () => {
  applyDisplay('easier');
  const calls = mockApi({
    'auth.status': { setupNeeded: false, signedIn: false, me: null, studentTiles: [], householdName: 'X' },
  });
  renderAt(
    <A11yProvider>
      <Probe />
    </A11yProvider>,
  );
  expect(await screen.findByRole('heading', { name: 'Display: standard' })).toBeInTheDocument();
  await waitFor(() => expect(document.documentElement.dataset.display).toBe('standard'));
  expect(calls.some((c) => c.command === 'a11y.get')).toBe(false);
});
