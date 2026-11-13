import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { AiAction } from '../../components/ai/AiAction';
import { axeViolations } from '../../test/axe';
import { fixtures, renderAt, signedInGuardian } from '../../test/render';
import { chartId, FlagCards } from './FlagCards';
import { flag } from './fixtures';

const eli = fixtures.students.find((s) => s.id === 'eli')!;

test('a flag card states the finding, its numbers and rule; dismiss and snooze', async () => {
  const calls = signedInGuardian({ 'progress.dismissFlag': {}, 'progress.snoozeFlag': {} });
  const { container } = renderAt(<FlagCards flags={{ shown: [flag()], waiting: [] }} student={eli} />);
  const card = screen.getByRole('article', { name: 'Section 4.2 took about 2.3 times as long as usual' });
  expect(within(card).getByText('Textbooks')).toBeInTheDocument();
  expect(within(card).getByText(/takes 41 minutes/)).toBeInTheDocument();
  expect(within(card).getByText(/^Rule: section time > 2 × median/)).toBeInTheDocument();
  expect(within(card).queryByRole('button', { name: 'Explain (AI)' })).toBeNull(); // no AI set up
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.click(within(card).getByRole('button', { name: /^Snooze 2 weeks/ }));
  await waitFor(() => expect(calls.find((c) => c.command === 'progress.snoozeFlag')?.payload).toEqual({ id: 'f1' }));
  fireEvent.click(within(card).getByRole('button', { name: /^Dismiss/ }));
  await waitFor(() => expect(calls.find((c) => c.command === 'progress.dismissFlag')?.payload).toEqual({ id: 'f1' }));
});

test('"Show chart" scrolls to the chart the flag belongs to', () => {
  signedInGuardian({});
  const target = document.createElement('div');
  target.id = chartId('B1', 'tb1');
  const scroll = vi.fn();
  target.scrollIntoView = scroll;
  document.body.appendChild(target);
  renderAt(<FlagCards flags={{ shown: [flag()], waiting: [] }} student={eli} />);
  fireEvent.click(screen.getByRole('button', { name: 'Show chart' }));
  expect(scroll).toHaveBeenCalled();
  target.remove();
});

test('"Explain (AI)" shows only while the flag explainer is on', async () => {
  const calls = signedInGuardian({
    'ai.features': { features: [{ key: 'weekly_digest', label: 'Weekly digest' }], inbox: true },
  });
  const { unmount } = renderAt(
    <>
      <FlagCards flags={{ shown: [flag()], waiting: [] }} student={eli} />
      <AiAction feature="weekly_digest" input={{}} label="Digest (AI)" />
    </>,
  );
  // The features list has loaded (another feature's button shows), so the absence is real.
  await screen.findByRole('button', { name: 'Digest (AI)' });
  expect(screen.queryByRole('button', { name: 'Explain (AI)' })).toBeNull();
  expect(calls.some((c) => c.command === 'ai.run')).toBe(false);
  unmount();
});

test('"Explain (AI)" asks for a draft about that flag', async () => {
  const calls = signedInGuardian({
    'ai.features': { features: [{ key: 'flag_explainer', label: 'Flag explainer' }], inbox: true },
    'ai.run': { runId: 'r1' },
    'ai.run.poll': {
      seq: 1,
      done: true,
      result: {
        draftIds: ['d1'],
        summary: 'About: Section 4.2 took about 2.3 times as long as usual',
        status: 'pending',
      },
      error: null,
    },
  });
  const { container } = renderAt(<FlagCards flags={{ shown: [flag()], waiting: [] }} student={eli} />);
  const card = screen.getByRole('article', { name: 'Section 4.2 took about 2.3 times as long as usual' });
  fireEvent.click(await within(card).findByRole('button', { name: 'Explain (AI)' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'ai.run')?.payload).toEqual({
      feature: 'flag_explainer',
      input: { flagId: 'f1' },
    }),
  );
  expect(await within(card).findByRole('link', { name: 'Open the drafts inbox' })).toHaveAttribute(
    'href',
    '/settings/ai?tab=inbox',
  );
  expect(calls.some((c) => c.command.startsWith('progress.'))).toBe(false); // the flag is untouched
  expect(await axeViolations(container)).toEqual([]);
});

test('"What could help? (AI)" shows only while the struggle playbook is on, after "Explain (AI)"', async () => {
  signedInGuardian({
    'ai.features': { features: [{ key: 'flag_explainer', label: 'Flag explainer' }], inbox: true },
  });
  const { unmount } = renderAt(<FlagCards flags={{ shown: [flag()], waiting: [] }} student={eli} />);
  await screen.findByRole('button', { name: 'Explain (AI)' });
  expect(screen.queryByRole('button', { name: 'What could help? (AI)' })).toBeNull();
  unmount();

  signedInGuardian({
    'ai.features': {
      features: [
        { key: 'flag_explainer', label: 'Flag explainer' },
        { key: 'struggle_playbook', label: 'Struggle playbook' },
      ],
      inbox: true,
    },
  });
  renderAt(<FlagCards flags={{ shown: [flag()], waiting: [] }} student={eli} />);
  const card = screen.getByRole('article', { name: 'Section 4.2 took about 2.3 times as long as usual' });
  await within(card).findByRole('button', { name: 'What could help? (AI)' });
  const names = within(card)
    .getAllByRole('button')
    .map((b) => b.textContent);
  expect(names.indexOf('Explain (AI)')).toBeLessThan(names.indexOf('What could help? (AI)'));
});

test('"What could help? (AI)" asks for drafts about that flag; nothing changes until accepted', async () => {
  const calls = signedInGuardian({
    'ai.features': { features: [{ key: 'struggle_playbook', label: 'Struggle playbook' }], inbox: true },
    'ai.run': { runId: 'r2' },
    'ai.run.poll': {
      seq: 1,
      done: true,
      result: {
        draftIds: ['d1', 'd2', 'd3'],
        summary: 'Next steps: Section 4.2 took about 2.3 times as long as usual',
        status: 'pending',
      },
      error: null,
    },
  });
  const { container } = renderAt(<FlagCards flags={{ shown: [flag()], waiting: [] }} student={eli} />);
  const card = screen.getByRole('article', { name: 'Section 4.2 took about 2.3 times as long as usual' });
  fireEvent.click(await within(card).findByRole('button', { name: 'What could help? (AI)' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'ai.run')?.payload).toEqual({
      feature: 'struggle_playbook',
      input: { flagId: 'f1' },
    }),
  );
  expect(await within(card).findByRole('link', { name: 'Open the drafts inbox' })).toHaveAttribute(
    'href',
    '/settings/ai?tab=inbox',
  );
  // Only the run: no assignment, schedule or flag command until a draft is accepted.
  expect(calls.map((c) => c.command).filter((c) => !c.startsWith('ai.'))).toEqual([]);
  expect(await axeViolations(container)).toEqual([]);
});

test('"Catch-up plan (AI)" shows only on behind-plan cards while the catch-up plan is on', async () => {
  const behind = flag({
    id: 'f2',
    rule: 'behind_plan',
    metric: 'B2',
    subject: 'tb7',
    title: '7 sections behind plan in Sample Math 6',
  });
  signedInGuardian({
    'ai.features': { features: [{ key: 'flag_explainer', label: 'Flag explainer' }], inbox: true },
  });
  const { unmount } = renderAt(<FlagCards flags={{ shown: [behind], waiting: [] }} student={eli} />);
  await screen.findByRole('button', { name: 'Explain (AI)' });
  expect(screen.queryByRole('button', { name: 'Catch-up plan (AI)' })).toBeNull(); // feature off
  unmount();

  signedInGuardian({
    'ai.features': {
      features: [
        { key: 'flag_explainer', label: 'Flag explainer' },
        { key: 'catch_up_plan', label: 'Catch-up plan' },
      ],
      inbox: true,
    },
  });
  renderAt(<FlagCards flags={{ shown: [flag(), behind], waiting: [] }} student={eli} />);
  const card = screen.getByRole('article', { name: '7 sections behind plan in Sample Math 6' });
  await within(card).findByRole('button', { name: 'Catch-up plan (AI)' });
  const names = within(card)
    .getAllByRole('button')
    .map((b) => b.textContent);
  expect(names.indexOf('Explain (AI)')).toBeLessThan(names.indexOf('Catch-up plan (AI)'));
  // Another rule's card has no catch-up button.
  const other = screen.getByRole('article', { name: 'Section 4.2 took about 2.3 times as long as usual' });
  await within(other).findByRole('button', { name: 'Explain (AI)' });
  expect(within(other).queryByRole('button', { name: 'Catch-up plan (AI)' })).toBeNull();
});

test('"Catch-up plan (AI)" asks for drafts about the flag\'s textbook; nothing changes until accepted', async () => {
  const calls = signedInGuardian({
    'ai.features': { features: [{ key: 'catch_up_plan', label: 'Catch-up plan' }], inbox: true },
    'ai.run': { runId: 'r3' },
    'ai.run.poll': {
      seq: 1,
      done: true,
      result: { draftIds: ['d1', 'd2'], summary: 'Catch-up plan: Sample Math 6', status: 'pending' },
      error: null,
    },
  });
  const behind = flag({ rule: 'behind_plan', metric: 'B2', subject: 'tb7', title: '7 sections behind plan' });
  const { container } = renderAt(<FlagCards flags={{ shown: [behind], waiting: [] }} student={eli} />);
  const card = screen.getByRole('article', { name: '7 sections behind plan' });
  fireEvent.click(await within(card).findByRole('button', { name: 'Catch-up plan (AI)' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'ai.run')?.payload).toEqual({
      feature: 'catch_up_plan',
      input: { textbookId: 'tb7' },
    }),
  );
  expect(await within(card).findByRole('link', { name: 'Open the drafts inbox' })).toHaveAttribute(
    'href',
    '/settings/ai?tab=inbox',
  );
  // Only the run: no assignment or flag command until a draft is accepted.
  expect(calls.map((c) => c.command).filter((c) => !c.startsWith('ai.'))).toEqual([]);
  expect(await axeViolations(container)).toEqual([]);
});

test('a long-book flag can be answered with "harder or longer book"', async () => {
  const calls = signedInGuardian({ 'reading.setHarder': {} });
  const f = flag({ rule: 'long_book', metric: 'A1', subject: 'entry9', title: 'Hatchet took 40 days' });
  renderAt(<FlagCards flags={{ shown: [f], waiting: [] }} student={eli} />);
  fireEvent.click(screen.getByRole('button', { name: "It's a harder or longer book" }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'reading.setHarder')?.payload).toEqual({ id: 'entry9', harder: true }),
  );
});

test('at most three shown, the rest waiting; an all-clear when there are none', async () => {
  signedInGuardian({});
  const shown = [flag({ id: 'a' }), flag({ id: 'b', title: 'Two' }), flag({ id: 'c', title: 'Three' })];
  const { unmount } = renderAt(
    <FlagCards flags={{ shown, waiting: [flag({ id: 'd', title: 'Four' })] }} student={eli} />,
  );
  expect(screen.getAllByRole('article')).toHaveLength(4); // the waiting one is in the closed list
  expect(screen.getByText('1 more to look at')).toBeInTheDocument();
  unmount();
  const { container } = renderAt(<FlagCards flags={{ shown: [], waiting: [] }} student={eli} />);
  expect(screen.getByText('Nothing unusual for Eli. Everything is within their usual range.')).toHaveAttribute(
    'role',
    'status',
  );
  expect(await axeViolations(container)).toEqual([]);
});
