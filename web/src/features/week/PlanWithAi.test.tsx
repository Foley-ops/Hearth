import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { fixtures, renderAt, signedInGuardian } from '../../test/render';
import { AiAction } from '../../components/ai/AiAction';
import { addDays, todayIn, weekTitle, zonedToUtc } from '../../lib/time';
import { PlanWithAi, planTarget } from './PlanWithAi';
import { WeekPage } from './WeekPage';

const TZ = 'America/Chicago';
const today = todayIn(TZ);
const target = planTarget('2026-01-05', today);

const draft = {
  id: 'd1',
  source: 'ai',
  featureKey: 'week_plan',
  pluginId: null,
  targetType: 'schedule',
  targetId: null,
  status: 'pending',
  providerId: 'p1',
  model: 'mock-small',
  promptVersion: 'week_plan@1',
  createdAt: '2026-11-13T12:00:00Z',
  mcpAppId: null,
  mcpAppName: null,
  payload: {
    op: 'batch',
    data: {
      changes: [
        { op: 'create', data: {} },
        { op: 'move', data: {} },
      ],
    },
    meta: {
      summary: 'Gives Section 4.3 a Monday morning slot and moves last week’s 4.1 lesson to Tuesday.',
      weekStart: target,
      changes: [
        {
          op: 'create',
          after: { title: 'Section 4.3', start: zonedToUtc(target, 9 * 60, TZ), studentIds: ['eli'], together: false },
        },
        {
          op: 'move',
          before: { title: 'Math 4.1', start: zonedToUtc(addDays(target, -13), 9 * 60, TZ), studentIds: ['eli'] },
          after: { title: 'Math 4.1', start: zonedToUtc(addDays(target, 1), 10 * 60, TZ), studentIds: null },
        },
      ],
    },
  },
};

/** The week planner's own calls (as in WeekPage.test.tsx), plus AI. */
function api(features: string[], inbox: boolean, extra: Record<string, unknown> = {}) {
  return signedInGuardian({
    'household.get': { id: 'h1', name: 'Demo Homeschool', timezone: TZ, dayStart: '08:00', dayEnd: '15:00' },
    'term.list': [],
    'category.list': [],
    'schedule.listRange': [],
    'schedule.conflicts': [],
    'schedule.totals': { done: 0, total: 0, students: [], togetherMin: 0, lifeMin: 0, mealMin: 0, otherMin: 0 },
    'rhythm.list': [],
    'schedule.unscheduled': [],
    'lesson.list': [],
    'assignment.list': [],
    'ai.features': { features: features.map((key) => ({ key, label: key })), inbox },
    'ai.run': { runId: 'r1' },
    'ai.run.poll': {
      seq: 1,
      done: true,
      result: inbox
        ? { draftIds: ['d1'], summary: draft.payload.meta.summary, status: 'pending' }
        : { status: 'pending', count: 1 },
      error: null,
    },
    'draft.list': [draft],
    ...extra,
  });
}

test('the week planner shows "Plan with AI" only while the week plan feature is on', async () => {
  api(['weekly_digest'], true);
  const off = renderAt(
    <>
      <WeekPage />
      <AiAction feature="weekly_digest" input={{}} label="Digest (AI)" />
    </>,
    '/week?week=2026-01-05',
  );
  await screen.findByRole('button', { name: 'Digest (AI)' });
  await screen.findByRole('heading', { name: 'Day rhythms' });
  expect(screen.queryByText('Plan with AI')).toBeNull();
  expect(screen.queryByRole('button', { name: /Draft a plan/ })).toBeNull();
  off.unmount();

  const calls = api(['week_plan'], true);
  const { container } = renderAt(<WeekPage />, '/week?week=2026-01-05');
  const button = await screen.findByRole('button', { name: `Draft a plan: ${weekTitle(target)} (AI)` });
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.click(button);
  await screen.findByText(/Draft ready/);
  expect(calls.find((c) => c.command === 'ai.run')?.payload).toEqual({
    feature: 'week_plan',
    input: { weekStart: target },
  });
});

test('a week still ahead is planned as shown; this week or a past one plans next week', () => {
  expect(planTarget('2026-11-23', '2026-11-13')).toBe('2026-11-23');
  expect(planTarget('2026-11-09', '2026-11-13')).toBe('2026-11-16');
  expect(planTarget('2026-10-05', '2026-11-15')).toBe('2026-11-16');
});

test('a guardian sees the proposed week as a diff and accepts it in one step', async () => {
  const calls = api(['week_plan'], true, {
    'draft.accept': { draft: { ...draft, status: 'accepted' }, result: { results: [{}, {}] } },
  });
  const { container } = renderAt(
    <PlanWithAi monday="2026-01-05" today={today} tz={TZ} students={fixtures.students as never} />,
  );
  const list = await screen.findByRole('list', { name: 'Proposed changes' });
  const lines = within(list)
    .getAllByRole('listitem')
    .map((li) => li.textContent);
  expect(lines).toEqual(['+ Mon 9:00 · Section 4.3 · Eli', 'Tue 9:00 → Tue 10:00 · Math 4.1 · Eli']);
  expect(screen.getByText(draft.payload.meta.summary)).toBeInTheDocument();
  expect(calls.some((c) => c.command === 'draft.accept')).toBe(false);
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.click(screen.getByRole('button', { name: 'Accept the plan' }));
  await screen.findByText('Plan added to the week');
  expect(calls.find((c) => c.command === 'draft.accept')?.payload).toEqual({ id: 'd1' });
});

test('a failed accept shows why and keeps the plan; Discard discards it', async () => {
  const { ApiError } = await import('../../api/call');
  const calls = api(['week_plan'], true, {
    'draft.accept': new ApiError('not_found', 'not found: block', 404),
    'draft.discard': { ...draft, status: 'discarded' },
  });
  renderAt(<PlanWithAi monday="2026-01-05" today={today} tz={TZ} students={fixtures.students as never} />);
  fireEvent.click(await screen.findByRole('button', { name: 'Accept the plan' }));
  await screen.findByText('not found: block');
  fireEvent.click(screen.getByRole('button', { name: 'Discard' }));
  await screen.findByText('Plan discarded');
  expect(calls.find((c) => c.command === 'draft.discard')?.payload).toEqual({ id: 'd1' });
});

test('a co-teacher can draft a plan but never sees the inbox diff', async () => {
  const calls = api(['week_plan'], false);
  renderAt(<PlanWithAi monday="2026-01-05" today={today} tz={TZ} students={fixtures.students as never} />);
  fireEvent.click(await screen.findByRole('button', { name: /Draft a plan/ }));
  await screen.findByText("Sent to the guardian's drafts inbox.");
  await waitFor(() => expect(calls.some((c) => c.command === 'ai.run.poll')).toBe(true));
  expect(screen.queryByRole('list', { name: 'Proposed changes' })).toBeNull();
  expect(calls.some((c) => c.command === 'draft.list')).toBe(false);
});
