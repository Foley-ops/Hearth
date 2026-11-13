import { fireEvent, screen, waitFor } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { mockApi, renderAt } from '../../test/render';
import type { DraftView } from '../settings/DraftsInbox';
import { DigestCard } from './DigestCard';

const on = (inbox = true) => ({ features: [{ key: 'weekly_digest', label: 'Weekly digest' }], inbox });

const digest: DraftView = {
  id: 'd1',
  source: 'ai',
  featureKey: 'weekly_digest',
  pluginId: null,
  targetType: 'documents',
  targetId: null,
  status: 'pending',
  providerId: 'p1',
  model: 'llama3.1:8b',
  promptVersion: 'weekly_digest@1',
  createdAt: '2026-11-16T11:02:00Z',
  mcpAppId: null,
  mcpAppName: null,
  payload: {
    op: 'create',
    data: { kind: 'weekly_digest', title: 'Weekly digest · Nov 9–13', body: 'A steady week for Eli and June.' },
    meta: { summary: 'Weekly digest · Nov 9–13' },
  },
};

test('DigestCard: hidden unless the digest is on, and never for a co-teacher', async () => {
  for (const features of [{ features: [], inbox: true }, on(false)]) {
    const calls = mockApi({ 'ai.features': features, 'draft.list': [digest] });
    const { unmount } = renderAt(<DigestCard />);
    await waitFor(() => expect(calls.some((c) => c.command === 'ai.features')).toBe(true));
    expect(screen.queryByRole('heading', { name: "This week's digest" })).toBeNull();
    expect(calls.some((c) => c.command === 'draft.list')).toBe(false);
    unmount();
  }
});

test('DigestCard: shows the pending digest and links to the inbox', async () => {
  const calls = mockApi({
    'ai.features': on(),
    'draft.list': [{ ...digest, id: 'x', featureKey: 'syllabus', payload: { data: { title: 'Syllabus' } } }, digest],
  });
  const { container } = renderAt(<DigestCard />);
  expect(await screen.findByText('Weekly digest · Nov 9–13')).toBeInTheDocument();
  expect(screen.getByText('A steady week for Eli and June.')).toBeInTheDocument();
  expect(screen.queryByText('Syllabus')).toBeNull();
  expect(screen.getByRole('link', { name: 'Read it in the drafts inbox' })).toHaveAttribute(
    'href',
    '/settings/ai?tab=inbox',
  );
  expect(screen.queryByRole('button')).toBeNull();
  expect(calls.find((c) => c.command === 'draft.list')?.payload).toEqual({ status: 'pending' });
  expect(await axeViolations(container)).toEqual([]);
});

test('DigestCard: with no digest waiting, writes one now', async () => {
  const calls = mockApi({
    'ai.features': on(),
    'draft.list': [],
    'ai.run': { runId: 'r1' },
    'ai.run.poll': {
      seq: 1,
      done: true,
      result: { draftIds: ['d1'], summary: 'Weekly digest · Nov 9–13', status: 'pending' },
      error: null,
    },
  });
  renderAt(<DigestCard />);
  fireEvent.click(await screen.findByRole('button', { name: 'Write the digest now (AI)' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'ai.run')?.payload).toEqual({ feature: 'weekly_digest', input: {} }),
  );
});
