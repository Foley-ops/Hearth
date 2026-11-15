import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { AiAction } from '../../components/ai/AiAction';
import { axeViolations } from '../../test/axe';
import { fixtures, renderAt, signedInGuardian } from '../../test/render';
import { emptySummary, flag } from './fixtures';
import { TextbookCharts } from './TextbookCharts';
import type { Summary, TextbookCharts as Book } from './types';

const eli = fixtures.students.find((s) => s.id === 'eli')!;

function book(id: string, title: string, minutes: (number | null)[]): Book {
  const labels = minutes.map((_, i) => `4.${i + 1}`);
  return {
    textbookId: id,
    title,
    b1: {
      textbookId: id,
      title,
      sections: labels.map((label, i) => ({
        nodeId: `n${i}`,
        label,
        done: true,
        activeMinutes: minutes[i],
        calendarDays: 2,
      })),
      median: 41,
      p25: 38,
      p75: 44,
      sample: 5,
    },
    b2: {
      textbookId: id,
      unitKind: 'section',
      total: 20,
      weeks: ['2026-10-19', '2026-10-26', '2026-11-02', '2026-11-09'],
      planned: [3, 6, 9, 12],
      done: [3, 5, 7, 7],
      plannedNow: 9,
      doneNow: 7,
      behindBy: 2,
      behindWeeks: 0.7,
      projection: { likely: '2026-12-21', early: '2026-12-10', late: null, pace: 2 },
      finished: false,
    },
    b3: labels.map((label, i) => ({
      nodeId: `n${i}`,
      label,
      firstTryPct: i === 0 ? null : 80,
      band: i === 0 ? 'none' : 'solid',
      problems: i ? 5 : 0,
    })),
  };
}

function summary(): Summary {
  const s = emptySummary();
  s.textbooks = [book('tb1', 'Prealgebra', [40, 42, 38, 41, 96]), book('tb2', 'Beast Academy 5A', [20, 22, 21])];
  s.flags.shown = [
    flag({
      subject: 'tb1',
      numbers: { section: '4.5', minutes: 96, median: 41 },
      title: 'Section 4.5 took about 2.3 times as long as usual',
    }),
  ];
  return s;
}

test('B1: sections in book order with the middle-half band and calendar days; the slow one flagged', async () => {
  const { container } = render(<TextbookCharts s={summary()} student={eli} />);
  const fig = screen.getByRole('figure', { name: 'Section 4.5 took about 2.3 times as long as usual' });
  const table = within(fig).getByRole('table');
  expect(within(table).getByRole('rowheader', { name: '4.5 (flagged)' })).toBeInTheDocument();
  expect(within(table).getByRole('columnheader', { name: 'Active minutes (about) (minutes)' })).toBeInTheDocument();
  expect(within(table).getByRole('columnheader', { name: 'Calendar days' })).toBeInTheDocument();
  expect(within(fig).getByText(/middle half of this student's section times/)).toBeInTheDocument();
  expect(container.querySelectorAll('rect.bar.tone-danger')).toHaveLength(1);
  expect(container.querySelector('#chart-B1-tb1')).not.toBeNull();
  expect(await axeViolations(container)).toEqual([]);
});

test('B2: plan vs actual with the projection, not flagged under the threshold', () => {
  render(<TextbookCharts s={summary()} student={eli} />);
  const fig = screen.getByRole('figure', { name: 'Slightly behind plan' });
  expect(within(fig).getByText(/2 behind the plan through last week \(7 done so far, 9 planned\)/)).toBeInTheDocument();
  expect(within(fig).getByText(/Likely finish Dec 21 \(no earlier than Dec 10\)\./)).toBeInTheDocument();
  expect(fig.querySelector('g.tone-blue circle.dot')).not.toBeNull(); // the end dot on the done line
});

test('B2: the note opens with the gap, ahead, on plan or behind and flagged', () => {
  const s = summary();
  // behindBy = plannedNow − doneNow, as the backend computes it (textbooks.rs burn_up).
  const at = (doneNow: number, plannedNow: number) =>
    Object.assign(s.textbooks[0].b2, { doneNow, plannedNow, behindBy: plannedNow - doneNow });
  at(9, 7);
  const { unmount } = render(<TextbookCharts s={s} student={eli} />);
  const ahead = screen.getByRole('figure', { name: 'On or ahead of plan' });
  expect(
    within(ahead).getByText(/\. 2 ahead of plan\. 9 of 20 sections done; 7 planned by the end of last week\.$/),
  ).toBeInTheDocument();
  unmount();
  at(8, 8);
  const { unmount: unmount2 } = render(<TextbookCharts s={s} student={eli} />);
  expect(
    screen.getByText(/Exactly on plan\. 8 of 20 sections done; 8 planned by the end of last week\.$/),
  ).toBeInTheDocument();
  unmount2();
  at(5, 9);
  s.flags.shown.push(flag({ rule: 'behind_plan', metric: 'B2', subject: 'tb1', title: 'Prealgebra is 4 behind' }));
  render(<TextbookCharts s={s} student={eli} />);
  const behind = screen.getByRole('figure', { name: 'Prealgebra is 4 behind' });
  expect(
    within(behind).getByText(/4 behind plan\. 5 of 20 sections done; 9 planned by the end of last week\.$/),
  ).toBeInTheDocument();
});

test('B3: first-try mastery, gray with no data; the picker switches books', () => {
  render(<TextbookCharts s={summary()} student={eli} />);
  const fig = screen.getByRole('figure', { name: 'Right on the first try, by section (Prealgebra)' });
  expect(within(within(fig).getByRole('table')).getByText('No data yet')).toBeInTheDocument();
  fireEvent.change(screen.getByLabelText('Book'), { target: { value: 'tb2' } });
  expect(screen.getByRole('figure', { name: 'Section times in Beast Academy 5A' })).toBeInTheDocument();
  expect(
    screen.getByRole('figure', { name: 'Right on the first try, by section (Beast Academy 5A)' }),
  ).toBeInTheDocument();
});

test('no textbooks', () => {
  render(<TextbookCharts s={emptySummary()} student={eli} />);
  expect(screen.getByText('No textbooks in use yet.')).toBeInTheDocument();
});

/** The summary with section 4.2 of Prealgebra weak (33% on the first try) over `problems` problems. */
function withGap(problems: number): Summary {
  const s = summary();
  s.textbooks[0].b3[1] = { nodeId: 'n1', label: '4.2', firstTryPct: 33, band: 'weak', problems };
  return s;
}

const masteryOn = {
  'ai.features': { features: [{ key: 'mastery_review', label: 'Mastery gap review' }], inbox: true },
};

test('"Make a review plan (AI)" shows only with a weak or shaky section and the mastery review on', async () => {
  // Feature off (another feature's button shows, so the list has loaded): no button.
  signedInGuardian({ 'ai.features': { features: [{ key: 'weekly_digest', label: 'Weekly digest' }], inbox: true } });
  const off = renderAt(
    <>
      <TextbookCharts s={withGap(6)} student={eli} />
      <AiAction feature="weekly_digest" input={{}} label="Digest (AI)" />
    </>,
  );
  await screen.findByRole('button', { name: 'Digest (AI)' });
  expect(screen.queryByRole('button', { name: 'Make a review plan (AI)' })).toBeNull();
  off.unmount();

  // Feature on, but every section solid, or the weak one on too few problems: no button.
  for (const s of [summary(), withGap(2)]) {
    signedInGuardian(masteryOn);
    const r = renderAt(
      <>
        <TextbookCharts s={s} student={eli} />
        <AiAction feature="mastery_review" input={{}} label="Probe (AI)" />
      </>,
    );
    await screen.findByRole('button', { name: 'Probe (AI)' });
    expect(screen.queryByRole('button', { name: 'Make a review plan (AI)' })).toBeNull();
    r.unmount();
  }

  // Feature on and a gap: the button sits in the B3 card.
  signedInGuardian(masteryOn);
  renderAt(<TextbookCharts s={withGap(6)} student={eli} />);
  const fig = screen.getByRole('figure', { name: 'Right on the first try, by section (Prealgebra)' });
  const card = fig.closest('.chart-card') as HTMLElement;
  expect(await within(card).findByRole('button', { name: 'Make a review plan (AI)' })).toBeInTheDocument();
});

test('"Make a review plan (AI)" asks for drafts about that textbook; nothing changes until accepted', async () => {
  const calls = signedInGuardian({
    ...masteryOn,
    'ai.run': { runId: 'r3' },
    'ai.run.poll': {
      seq: 1,
      done: true,
      result: { draftIds: ['d1', 'd2'], summary: 'Review plan: Prealgebra', status: 'pending' },
      error: null,
    },
  });
  const { container } = renderAt(<TextbookCharts s={withGap(6)} student={eli} />);
  fireEvent.click(await screen.findByRole('button', { name: 'Make a review plan (AI)' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'ai.run')?.payload).toEqual({
      feature: 'mastery_review',
      input: { textbookId: 'tb1' },
    }),
  );
  expect(await screen.findByRole('link', { name: 'Open the drafts inbox' })).toHaveAttribute(
    'href',
    '/settings/ai?tab=inbox',
  );
  // Only the run: no assignment command until a draft is accepted.
  expect(calls.map((c) => c.command).filter((c) => !c.startsWith('ai.'))).toEqual([]);
  expect(await axeViolations(container)).toEqual([]);
});
