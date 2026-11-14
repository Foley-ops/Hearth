import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { GuardianShell } from '../../app/GuardianShell';
import { axeViolations } from '../../test/axe';
import { renderRoutes, signedInGuardian } from '../../test/render';
import { applyDisplay } from './A11yProvider';
import { adultInfo } from './fixtures';

afterEach(() => {
  vi.unstubAllGlobals();
  applyDisplay('standard');
  window.getSelection()?.removeAllRanges();
});

/** A device with these voices; returns what it was asked to say. */
function voices(list: { localService: boolean }[]): string[] {
  const spoken: string[] = [];
  vi.stubGlobal('speechSynthesis', {
    cancel() {},
    getVoices: () => list.map((v, i) => ({ ...v, lang: 'en-US', default: i === 0, name: `Voice ${i}` })),
    speak: (u: { text: string }) => spoken.push(u.text),
    addEventListener() {},
    removeEventListener() {},
  });
  vi.stubGlobal(
    'SpeechSynthesisUtterance',
    class {
      text: string;
      constructor(text: string) {
        this.text = text;
      }
    },
  );
  return spoken;
}

function Today() {
  return (
    <main className="page">
      <h1>Today</h1>
      <p id="due">Math 5 is due on Friday.</p>
    </main>
  );
}

const routes = [{ element: <GuardianShell />, children: [{ path: '/today', element: <Today /> }] }];

function setup(prefs = { showReadAloud: true }) {
  return signedInGuardian({
    'a11y.get': adultInfo(prefs, { translate: { available: false } }),
    // Every AI feature off: read-aloud is the device's own voice.
    'speech.available': { read: false, listen: false },
    'community.status': { configured: false },
    'backup.list': { last: null, backups: [] },
    'plugin.slots': [],
  });
}

test('Read aloud in the sidebar reads the page with an on-device voice, with every AI feature off', async () => {
  const spoken = voices([{ localService: true }]);
  const calls = setup();
  const { container } = renderRoutes(routes, '/today');
  const nav = await screen.findByRole('navigation', { name: 'Main' });
  const read = await within(nav).findByRole('button', { name: 'Read aloud: this page' });
  expect(read).toHaveTextContent('Read aloud');
  fireEvent.click(read);
  expect(spoken.join(' ')).toContain('Today.');
  expect(spoken.join(' ')).toContain('Math 5 is due on Friday.');
  expect(calls.some((c) => c.command === 'speech.speak')).toBe(false);
  expect(calls.some((c) => c.command === 'ai.run')).toBe(false);
  // While reading it stops.
  const stop = within(nav).getByRole('button', { name: 'Stop reading' });
  fireEvent.click(stop);
  expect(within(nav).getByRole('button', { name: 'Read aloud: this page' })).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
  applyDisplay('easier');
  expect(await axeViolations(container)).toEqual([]);
});

test('a selection is read instead of the page', async () => {
  const spoken = voices([{ localService: true }]);
  setup();
  renderRoutes(routes, '/today');
  const read = await screen.findByRole('button', { name: 'Read aloud: this page' });
  const range = document.createRange();
  range.selectNodeContents(document.getElementById('due')!);
  window.getSelection()!.addRange(range);
  fireEvent.click(read);
  expect(spoken).toEqual(['Math 5 is due on Friday.']);
});

test('a device with only network voices never uses them, and says it cannot read aloud', async () => {
  const spoken = voices([{ localService: false }]);
  setup();
  renderRoutes(routes, '/today');
  fireEvent.click(await screen.findByRole('button', { name: 'Read aloud: this page' }));
  expect(await screen.findByText('This device can’t read aloud.')).toBeInTheDocument();
  expect(spoken).toEqual([]);
});

test('no Read aloud button unless the person asked for one', async () => {
  voices([{ localService: true }]);
  const calls = setup({ showReadAloud: false });
  renderRoutes(routes, '/today');
  await screen.findByRole('navigation', { name: 'Main' });
  await waitFor(() => expect(calls.some((c) => c.command === 'a11y.get')).toBe(true));
  expect(screen.queryByRole('button', { name: 'Read aloud: this page' })).toBeNull();
});
