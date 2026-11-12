import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { fixtures, renderAt, signedInGuardian } from '../../test/render';
import { CalendarSettings } from './CalendarSettings';

test('feeds, "Not configured" OAuth providers, and a CalDAV calendar mapped to a student', async () => {
  let connected = false;
  const links: unknown[] = [];
  const calls = signedInGuardian({
    'student.list': fixtures.students,
    'calendar.icsUrl': (p: { scope: string; studentId?: string }) => ({ path: `/ics/${p.studentId ?? 'home'}tok.ics` }),
    'calendar.rotateIcsToken': { path: '/ics/new.ics' },
    'calendar.providers': () => [
      { provider: 'google', configured: false, connected: false },
      { provider: 'microsoft', configured: false, connected: false },
      { provider: 'caldav', configured: true, connected },
    ],
    'calendar.links': () => links,
    'calendar.connect': () => {
      connected = true;
      return { connected: true, calendars: [] };
    },
    'calendar.remoteCalendars': [{ id: 'https://dav.example/cal/family/', name: 'Family' }],
    'calendar.addLink': (p: Record<string, unknown>) => {
      links.push({ id: 'l1', ...p, lastSyncedAt: null });
      return { id: 'l1' };
    },
    'calendar.sync': [],
  });
  const { container } = renderAt(<CalendarSettings />);
  expect(await screen.findByText(`${window.location.origin}/ics/hometok.ics`)).toBeInTheDocument();
  expect(await screen.findByText(`${window.location.origin}/ics/elitok.ics`)).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Rotate link June' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'calendar.rotateIcsToken')?.payload).toEqual({
      scope: 'student',
      studentId: 'june',
    }),
  );
  const google = screen.getByRole('region', { name: 'Google Calendar' });
  expect(within(google).getByText(/Not configured/)).toBeInTheDocument();
  expect(within(google).queryByRole('button', { name: 'Connect' })).not.toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);

  const form = screen.getByRole('form', { name: 'Connect a CalDAV calendar' });
  fireEvent.change(within(form).getByLabelText('CalDAV address'), { target: { value: 'https://dav.example/' } });
  fireEvent.change(within(form).getByLabelText('User name'), { target: { value: 'me@example.com' } });
  fireEvent.change(within(form).getByLabelText(/App password/), { target: { value: 'abcd-efgh' } });
  fireEvent.click(within(form).getByRole('button', { name: 'Connect' }));
  const add = await screen.findByRole('form', { name: 'Sync a calendar' });
  await within(add).findByRole('option', { name: 'Family' });
  fireEvent.change(within(add).getByLabelText('Shows in'), { target: { value: 'june' } });
  fireEvent.click(within(add).getByLabelText(/Also send Hearth/));
  fireEvent.click(within(add).getByRole('button', { name: 'Sync it' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'calendar.addLink')?.payload).toEqual({
      provider: 'caldav',
      calendarId: 'https://dav.example/cal/family/',
      calendarName: 'Family',
      studentId: 'june',
      push: true,
    }),
  );
  expect(await screen.findByText(/two-way/)).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Sync now' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'calendar.sync')).toBe(true));
});
