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

test('"Plan a project (AI)" shows only while the project planner is on', async () => {
  const off = api(['week_plan'], true);
  const first = renderAt(
    <PlanWithAi monday="2026-01-05" today={today} tz={TZ} students={fixtures.students as never} />,
  );
  await screen.findByRole('button', { name: /Draft a plan/ });
  expect(screen.queryByRole('button', { name: 'Plan a project (AI)' })).toBeNull();
  expect(off.some((c) => c.command === 'ai.run')).toBe(false);
  first.unmount();

  api(['project_plan'], true);
  renderAt(<PlanWithAi monday="2026-01-05" today={today} tz={TZ} students={fixtures.students as never} />);
  await screen.findByRole('button', { name: 'Plan a project (AI)' });
  expect(screen.getByText('Plan with AI')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: /Draft a plan/ })).toBeNull();
});

test('the project form needs an idea and sends the idea, students and range', async () => {
  const calls = api(['project_plan'], true, {
    'ai.run.poll': {
      seq: 1,
      done: true,
      result: { draftIds: ['p1', 'p2'], summary: 'Build a birdhouse', status: 'pending' },
      error: null,
    },
  });
  renderAt(<PlanWithAi monday="2026-01-05" today={today} tz={TZ} students={fixtures.students as never} />);
  fireEvent.click(await screen.findByRole('button', { name: 'Plan a project (AI)' }));
  const dialog = await screen.findByRole('dialog', { name: 'Plan a project' });
  const go = within(dialog).getByRole('button', { name: 'Draft the project plan (AI)' });
  expect(go).toBeDisabled();
  expect(within(dialog).getByLabelText('Eli')).toBeChecked();
  expect(within(dialog).getByLabelText('June')).toBeChecked();
  expect(within(dialog).getByLabelText('From')).toHaveValue(target);
  expect(within(dialog).getByLabelText('To')).toHaveValue(addDays(target, 27));
  expect(await axeViolations(dialog)).toEqual([]);

  fireEvent.change(within(dialog).getByLabelText('The project idea'), {
    target: { value: '  Build a birdhouse and measure it  ' },
  });
  expect(go).toBeEnabled();
  // No student, or an end before the start: nothing can run.
  fireEvent.click(within(dialog).getByLabelText('Eli'));
  fireEvent.click(within(dialog).getByLabelText('June'));
  expect(go).toBeDisabled();
  fireEvent.click(within(dialog).getByLabelText('June'));
  fireEvent.change(within(dialog).getByLabelText('To'), { target: { value: addDays(target, -1) } });
  expect(go).toBeDisabled();
  expect(within(dialog).getByText('End on or after the first day, at most 90 days later')).toBeInTheDocument();
  fireEvent.change(within(dialog).getByLabelText('To'), { target: { value: addDays(target, 11) } });
  expect(go).toBeEnabled();
  expect(calls.some((c) => c.command === 'ai.run')).toBe(false);

  fireEvent.click(go);
  await within(dialog).findByText(/Draft ready/);
  expect(calls.find((c) => c.command === 'ai.run')?.payload).toEqual({
    feature: 'project_plan',
    input: { idea: 'Build a birdhouse and measure it', studentIds: ['june'], from: target, to: addDays(target, 11) },
  });
});

test('"Build a unit study (AI)" shows only while the unit study builder is on', async () => {
  const off = api(['project_plan'], true);
  const first = renderAt(
    <PlanWithAi monday="2026-01-05" today={today} tz={TZ} students={fixtures.students as never} />,
  );
  await screen.findByRole('button', { name: 'Plan a project (AI)' });
  expect(screen.queryByRole('button', { name: 'Build a unit study (AI)' })).toBeNull();
  expect(off.some((c) => c.command === 'book.list')).toBe(false);
  first.unmount();

  api(['unit_study'], true);
  renderAt(<PlanWithAi monday="2026-01-05" today={today} tz={TZ} students={fixtures.students as never} />);
  await screen.findByRole('button', { name: 'Build a unit study (AI)' });
  expect(screen.getByText('Plan with AI')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Plan a project (AI)' })).toBeNull();
});

test('the unit study form takes a theme or a book, the students and a length', async () => {
  const calls = api(['unit_study'], true, {
    'book.list': [{ id: 'b1', title: 'Treasure Island', authors: 'Robert Louis Stevenson' }],
    'ai.run.poll': {
      seq: 1,
      done: true,
      result: { draftIds: ['u1', 'u2'], summary: 'The sea: a two-week unit', status: 'pending' },
      error: null,
    },
  });
  renderAt(<PlanWithAi monday="2026-01-05" today={today} tz={TZ} students={fixtures.students as never} />);
  fireEvent.click(await screen.findByRole('button', { name: 'Build a unit study (AI)' }));
  const dialog = await screen.findByRole('dialog', { name: 'Build a unit study' });
  const go = within(dialog).getByRole('button', { name: 'Draft the unit study (AI)' });
  expect(go).toBeDisabled();
  expect(within(dialog).getByLabelText('Length')).toHaveValue('2');
  expect(within(dialog).getByLabelText('Eli')).toBeChecked();
  await within(dialog).findByRole('option', { name: 'Treasure Island · Robert Louis Stevenson' });
  expect(calls.find((c) => c.command === 'book.list')?.payload).toEqual({ kind: 'reading' });
  expect(await axeViolations(dialog)).toEqual([]);

  fireEvent.change(within(dialog).getByLabelText('Theme'), { target: { value: ' The sea ' } });
  expect(go).toBeEnabled();
  fireEvent.click(within(dialog).getByLabelText('June'));
  fireEvent.click(go);
  await within(dialog).findByText(/Draft ready/);
  expect(calls.find((c) => c.command === 'ai.run')?.payload).toEqual({
    feature: 'unit_study',
    input: { theme: 'The sea', studentIds: ['eli'], weeks: 2 },
  });
});

test('picking a book sends the book instead of the theme', async () => {
  const calls = api(['unit_study'], true, {
    'book.list': [{ id: 'b1', title: 'Treasure Island', authors: null }],
  });
  renderAt(<PlanWithAi monday="2026-01-05" today={today} tz={TZ} students={fixtures.students as never} />);
  fireEvent.click(await screen.findByRole('button', { name: 'Build a unit study (AI)' }));
  const dialog = await screen.findByRole('dialog', { name: 'Build a unit study' });
  await within(dialog).findByRole('option', { name: 'Treasure Island' });
  fireEvent.change(within(dialog).getByLabelText('Theme'), { target: { value: 'Pirates' } });
  fireEvent.change(within(dialog).getByLabelText('Or a book'), { target: { value: 'b1' } });
  expect(within(dialog).getByLabelText('Theme')).toBeDisabled();
  fireEvent.change(within(dialog).getByLabelText('Length'), { target: { value: '3' } });
  // No student: nothing can run.
  fireEvent.click(within(dialog).getByLabelText('Eli'));
  fireEvent.click(within(dialog).getByLabelText('June'));
  const go = within(dialog).getByRole('button', { name: 'Draft the unit study (AI)' });
  expect(go).toBeDisabled();
  fireEvent.click(within(dialog).getByLabelText('June'));
  fireEvent.click(go);
  await within(dialog).findByText(/Draft ready/);
  expect(calls.find((c) => c.command === 'ai.run')?.payload).toEqual({
    feature: 'unit_study',
    input: { bookId: 'b1', studentIds: ['june'], weeks: 3 },
  });
});

test('"Plan an outing (AI)" shows only while the outing planner is on', async () => {
  const off = api(['unit_study'], true);
  const first = renderAt(
    <PlanWithAi monday="2026-01-05" today={today} tz={TZ} students={fixtures.students as never} />,
  );
  await screen.findByRole('button', { name: 'Build a unit study (AI)' });
  expect(screen.queryByRole('button', { name: 'Plan an outing (AI)' })).toBeNull();
  expect(off.some((c) => c.command === 'ai.run')).toBe(false);
  first.unmount();

  api(['outing_plan'], true);
  renderAt(<PlanWithAi monday="2026-01-05" today={today} tz={TZ} students={fixtures.students as never} />);
  await screen.findByRole('button', { name: 'Plan an outing (AI)' });
  expect(screen.getByText('Plan with AI')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Build a unit study (AI)' })).toBeNull();
  expect(screen.queryByRole('button', { name: /Draft a plan/ })).toBeNull();
});

test('the outing form needs a place and sends the place, the day and the students', async () => {
  const calls = api(['outing_plan'], true, {
    'ai.run.poll': {
      seq: 1,
      done: true,
      result: { draftIds: ['o1', 'o2', 'o3'], summary: 'Natural history museum visit', status: 'pending' },
      error: null,
    },
  });
  renderAt(<PlanWithAi monday="2026-01-05" today={today} tz={TZ} students={fixtures.students as never} />);
  fireEvent.click(await screen.findByRole('button', { name: 'Plan an outing (AI)' }));
  const dialog = await screen.findByRole('dialog', { name: 'Plan an outing' });
  const go = within(dialog).getByRole('button', { name: 'Draft the outing plan (AI)' });
  expect(go).toBeDisabled();
  expect(within(dialog).getByLabelText('Day of the outing')).toHaveValue(target);
  expect(within(dialog).getByLabelText('Eli')).toBeChecked();
  expect(within(dialog).getByLabelText('June')).toBeChecked();
  expect(await axeViolations(dialog)).toEqual([]);

  fireEvent.change(within(dialog).getByLabelText('Where are you going?'), {
    target: { value: '  Natural history museum ' },
  });
  expect(go).toBeEnabled();
  // A day more than a year ahead, or no student: nothing can run.
  fireEvent.change(within(dialog).getByLabelText('Day of the outing'), { target: { value: addDays(today, 366) } });
  expect(go).toBeDisabled();
  expect(within(dialog).getByText('Pick a day from 30 days ago to a year ahead')).toBeInTheDocument();
  fireEvent.change(within(dialog).getByLabelText('Day of the outing'), { target: { value: addDays(today, -3) } });
  expect(go).toBeEnabled();
  fireEvent.click(within(dialog).getByLabelText('Eli'));
  fireEvent.click(within(dialog).getByLabelText('June'));
  expect(go).toBeDisabled();
  fireEvent.click(within(dialog).getByLabelText('Eli'));
  expect(calls.some((c) => c.command === 'ai.run')).toBe(false);

  fireEvent.click(go);
  await within(dialog).findByText(/Draft ready/);
  expect(calls.find((c) => c.command === 'ai.run')?.payload).toEqual({
    feature: 'outing_plan',
    input: { place: 'Natural history museum', on: addDays(today, -3), studentIds: ['eli'] },
  });
});

test('"Suggest a day rhythm (AI)" shows only while the rhythm helper is on', async () => {
  const off = api(['outing_plan'], true);
  const first = renderAt(
    <PlanWithAi monday="2026-01-05" today={today} tz={TZ} students={fixtures.students as never} />,
  );
  await screen.findByRole('button', { name: 'Plan an outing (AI)' });
  expect(screen.queryByRole('button', { name: 'Suggest a day rhythm (AI)' })).toBeNull();
  expect(off.some((c) => c.command === 'ai.run')).toBe(false);
  first.unmount();

  api(['rhythm_helper'], true);
  renderAt(<PlanWithAi monday="2026-01-05" today={today} tz={TZ} students={fixtures.students as never} />);
  await screen.findByRole('button', { name: 'Suggest a day rhythm (AI)' });
  expect(screen.getByText('Plan with AI')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Plan an outing (AI)' })).toBeNull();
  expect(screen.queryByRole('button', { name: 'Plan a project (AI)' })).toBeNull();
  expect(screen.queryByRole('button', { name: /Draft a plan/ })).toBeNull();
});

test('the rhythm form sends the day, the times, the co-op and quiet windows, the students and the notes', async () => {
  const calls = api(['rhythm_helper'], true, {
    'ai.run.poll': {
      seq: 1,
      done: true,
      result: { draftIds: ['r1'], summary: 'Read-aloud before co-op, quiet work after lunch.', status: 'pending' },
      error: null,
    },
  });
  renderAt(<PlanWithAi monday="2026-01-05" today={today} tz={TZ} students={fixtures.students as never} />);
  fireEvent.click(await screen.findByRole('button', { name: 'Suggest a day rhythm (AI)' }));
  const dialog = await screen.findByRole('dialog', { name: 'Suggest a day rhythm' });
  const go = within(dialog).getByRole('button', { name: 'Draft the day rhythm (AI)' });
  await waitFor(() => expect(within(dialog).getByLabelText('Day starts')).toHaveValue('08:00'));
  expect(within(dialog).getByLabelText('Day ends')).toHaveValue('15:00');
  expect(within(dialog).getByLabelText('Which day is it for?')).toHaveValue('');
  expect(within(dialog).getByLabelText('Eli')).toBeChecked();
  expect(within(dialog).getByLabelText('June')).toBeChecked();
  expect(within(dialog).getByLabelText(/Anything else about the day/)).toHaveAccessibleDescription(
    /Don't include health or learning details/,
  );
  await waitFor(() => expect(go).toBeEnabled());
  expect(await axeViolations(dialog)).toEqual([]);

  // A co-op needs its day.
  fireEvent.click(within(dialog).getByLabelText('We go to co-op this day'));
  expect(within(dialog).getByText('Pick the day the co-op meets')).toBeInTheDocument();
  expect(go).toBeDisabled();
  fireEvent.change(within(dialog).getByLabelText('Which day is it for?'), { target: { value: 'WE' } });
  expect(within(dialog).queryByText('Pick the day the co-op meets')).toBeNull();
  expect(within(dialog).getByLabelText('Co-op from')).toHaveValue('09:00');
  expect(within(dialog).getByLabelText('Co-op until')).toHaveValue('12:00');
  expect(go).toBeEnabled();

  fireEvent.click(within(dialog).getByLabelText('Nap or quiet time'));
  fireEvent.change(within(dialog).getByLabelText('Quiet from'), { target: { value: '13:00' } });
  fireEvent.change(within(dialog).getByLabelText('Quiet until'), { target: { value: '14:30' } });
  fireEvent.click(within(dialog).getByLabelText('June'));
  fireEvent.change(within(dialog).getByLabelText(/Anything else about the day/), {
    target: { value: '  The baby naps after lunch ' },
  });
  expect(go).toBeEnabled();
  expect(calls.some((c) => c.command === 'ai.run')).toBe(false);

  fireEvent.click(go);
  await within(dialog).findByText(/Draft ready/);
  expect(calls.find((c) => c.command === 'ai.run')?.payload).toEqual({
    feature: 'rhythm_helper',
    input: {
      studentIds: ['eli'],
      dayStart: '08:00',
      dayEnd: '15:00',
      weekday: 'WE',
      coop: { start: '09:00', end: '12:00' },
      nap: { start: '13:00', end: '14:30' },
      constraints: 'The baby naps after lunch',
    },
  });
});

test('a day ending before it starts, outside the school day, or a window outside the day cannot run', async () => {
  const calls = api(['rhythm_helper'], true);
  renderAt(<PlanWithAi monday="2026-01-05" today={today} tz={TZ} students={fixtures.students as never} />);
  fireEvent.click(await screen.findByRole('button', { name: 'Suggest a day rhythm (AI)' }));
  const dialog = await screen.findByRole('dialog', { name: 'Suggest a day rhythm' });
  const go = within(dialog).getByRole('button', { name: 'Draft the day rhythm (AI)' });
  await waitFor(() => expect(go).toBeEnabled());
  const error = 'Keep the day inside 8:00–15:00, at least an hour long';

  fireEvent.change(within(dialog).getByLabelText('Day ends'), { target: { value: '07:30' } });
  expect(within(dialog).getByText(error)).toBeInTheDocument();
  expect(go).toBeDisabled();
  fireEvent.change(within(dialog).getByLabelText('Day ends'), { target: { value: '16:00' } });
  expect(go).toBeDisabled();
  fireEvent.change(within(dialog).getByLabelText('Day ends'), { target: { value: '12:00' } });
  expect(within(dialog).queryByText(error)).toBeNull();
  expect(go).toBeEnabled();

  // A start before the school day is shown on the start, as the server names it.
  fireEvent.change(within(dialog).getByLabelText('Day starts'), { target: { value: '07:00' } });
  expect(within(dialog).getByLabelText('Day starts')).toHaveAccessibleDescription(error);
  expect(within(dialog).getByLabelText('Day ends')).not.toHaveAccessibleDescription(error);
  expect(go).toBeDisabled();
  fireEvent.change(within(dialog).getByLabelText('Day starts'), { target: { value: '08:00' } });
  expect(go).toBeEnabled();

  // A quiet time after the day ends.
  fireEvent.click(within(dialog).getByLabelText('Nap or quiet time'));
  expect(within(dialog).getByText('Fit it inside the day, ending after it starts')).toBeInTheDocument();
  expect(go).toBeDisabled();
  fireEvent.change(within(dialog).getByLabelText('Quiet from'), { target: { value: '10:30' } });
  fireEvent.change(within(dialog).getByLabelText('Quiet until'), { target: { value: '11:00' } });
  expect(go).toBeEnabled();
  expect(calls.some((c) => c.command === 'ai.run')).toBe(false);
});

test('an accepted plan can be undone: its new blocks are deleted and moved ones go back', async () => {
  const undo = [
    { command: 'schedule.moveOccurrence', data: { blockId: 'b2', newStart: '2026-01-06T15:00:00Z', scope: 'this' } },
    { command: 'schedule.deleteBlock', data: { id: 'b1' } },
  ];
  const calls = api(['week_plan'], true, {
    'draft.accept': { draft: { ...draft, status: 'accepted' }, result: { results: [{}, {}], undo } },
    'schedule.moveOccurrence': { id: 'b2' },
    'schedule.deleteBlock': { ok: true },
  });
  renderAt(<PlanWithAi monday="2026-01-05" today={today} tz={TZ} students={fixtures.students as never} />);
  fireEvent.click(await screen.findByRole('button', { name: 'Accept the plan' }));
  await screen.findByText('Plan added to the week');
  fireEvent.click(screen.getByRole('button', { name: 'Undo' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'schedule.deleteBlock')).toBe(true));
  expect(
    calls.filter((c) => c.command.startsWith('schedule.') && c.command !== 'schedule.listRange').slice(-2),
  ).toEqual([
    expect.objectContaining({ command: 'schedule.moveOccurrence', payload: undo[0].data }),
    expect.objectContaining({ command: 'schedule.deleteBlock', payload: undo[1].data }),
  ]);
});
