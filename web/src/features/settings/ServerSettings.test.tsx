import { fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderAt, signedInGuardian } from '../../test/render';
import { ServerSettings } from './ServerSettings';

const w = window as unknown as Record<string, unknown>;
afterEach(() => delete w.__TAURI_INTERNALS__);

test('desktop: turn household mode on and see the address for tablets', async () => {
  w.__TAURI_INTERNALS__ = {};
  let enabled = false;
  const calls = signedInGuardian({
    'server.status': () => ({ enabled, port: 8737, urls: enabled ? ['http://192.168.1.20:8737'] : [] }),
    'server.enableHousehold': () => {
      enabled = true;
      return { enabled, port: 8737, urls: ['http://192.168.1.20:8737'] };
    },
  });
  const { container } = renderAt(<ServerSettings />);
  expect(await screen.findByText('Off: only this computer can open Hearth.')).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.click(screen.getByRole('button', { name: 'Turn on' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'server.enableHousehold')?.payload).toEqual({ port: 8737 }),
  );
  expect(await screen.findByText('http://192.168.1.20:8737')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Turn off' })).toBeInTheDocument();
});

test('in a browser it explains where the switch lives', () => {
  signedInGuardian({});
  renderAt(<ServerSettings />);
  expect(screen.getByText(/through its household server/)).toBeInTheDocument();
});
